use crate::{kind::{ext_of, kind_of}, native};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Höchstens drei Vorschaubilder gleichzeitig, damit die App flüssig bleibt.
static SLOTS: (Mutex<u32>, Condvar) = (Mutex::new(3), Condvar::new());

struct Slot;
impl Slot {
    fn take() -> Slot {
        let mut free = SLOTS.0.lock().unwrap();
        while *free == 0 { free = SLOTS.1.wait(free).unwrap(); }
        *free -= 1;
        Slot
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *SLOTS.0.lock().unwrap() += 1;
        SLOTS.1.notify_one();
    }
}

/// So lange gilt ein Fehlschlag. Danach könnte ein neues Programm oder macOS die Art doch zeigen.
const RETRY: Duration = Duration::from_secs(7 * 24 * 3600);

/// Hier zeigt der Auszug aus [`crate::glimpse`] mehr als ein Bild von macOS, das bei diesen Arten oft nur bis zum Zeitlimit hängt.
fn hopeless(ext: &str) -> bool {
    const PLAIN: &[&str] = &["txt", "md", "markdown", "tex", "log", "csv", "tsv"];
    /// Arten außerhalb der Dateiarten von DocZilla, die macOS zeichnen kann
    const KNOWN: &[&str] = &["usdz", "usd", "obj", "ttf", "otf", "ttc", "sketch", "procreate", "3mf", "cbz", "orf", "rw2", "raf", "afpub"];
    match kind_of(ext) {
        "mail" | "archive" | "code" => true,
        "other" => !KNOWN.contains(&ext),
        _ => PLAIN.contains(&ext),
    }
}

/// macOS zeichnet diese Arten im dunklen Design als schwarze Schrift auf dunklem Grund oder hängt ohne Titelbild bis zum Zeitlimit.
/// Der Auszug zeigt ihren Text immer lesbar.
const EXCERPT: &[&str] = &["rtf", "rtfd", "odt", "epub"];

/// Beschädigte Dateien halten macOS bis zum Zeitlimit auf. Meist verrät sie schon der Anfang der Datei.
fn plausible(path: &Path, ext: &str) -> bool {
    if path.is_dir() { return true; }
    let Ok(file) = std::fs::File::open(path) else { return false };
    let mut head = Vec::new();
    if file.take(1024).read_to_end(&mut head).is_err() || head.is_empty() { return false; }
    let zipped = || std::fs::File::open(path).ok().is_some_and(|file| zip::ZipArchive::new(file).is_ok());
    let old_office = head.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]);
    match ext {
        // Alte Programme speichern unter diesen Endungen auch RTF, HTML oder reinen Text.
        "doc" | "xls" | "ppt" => old_office || !head.contains(&0) || zipped(),
        "ttf" | "otf" | "ttc" => [&b"\0\x01\0\0"[..], b"OTTO", b"true", b"ttcf"].iter().any(|start| head.starts_with(start)),
        "cr2" | "nef" | "arw" | "dng" | "tif" | "tiff" => head.starts_with(b"II") || head.starts_with(b"MM"),
        "pdf" => head.windows(5).any(|part| part == b"%PDF-"),
        "docx" | "pptx" | "xlsx" | "xlsm" | "xlsb" | "odt" | "ods" | "odp" | "pages" | "numbers" | "key" | "3mf" | "sketch" | "procreate" | "usdz" => zipped() || old_office,
        "jpg" | "jpeg" => head.starts_with(&[0xff, 0xd8]),
        "png" => head.starts_with(b"\x89PNG"),
        "gif" => head.starts_with(b"GIF8"),
        "psd" => head.starts_with(b"8BPS"),
        "mkv" | "webm" => head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "mp4" | "m4v" | "mov" | "heic" | "heif" | "avif" => head.get(4..8).is_some_and(|tag| tag.iter().all(|byte| byte.is_ascii_graphic() || *byte == b' ')),
        _ => true,
    }
}

/// macOS liefert Text als schwarze Schrift ohne Hintergrund, im dunklen Design wäre er unsichtbar.
fn on_paper(target: &Path) {
    let Ok(picture) = image::open(target) else { return };
    let mut picture = picture.to_rgba8();
    if picture.pixels().all(|pixel| pixel[3] == 255) { return; }
    for pixel in picture.pixels_mut() {
        let cover = pixel[3] as u32;
        for part in 0..3 { pixel[part] = ((pixel[part] as u32 * cover + 255 * (255 - cover)) / 255) as u8; }
        pixel[3] = 255;
    }
    let _ = picture.save_with_format(target, image::ImageFormat::Png);
}

fn failed_before(marker: &Path) -> bool {
    marker.metadata().and_then(|meta| meta.modified()).is_ok_and(|time| time.elapsed().is_ok_and(|age| age < RETRY))
}

/// Liefert das zwischengespeicherte Vorschaubild oder erzeugt es im Datenordner der App.
pub fn thumbnail(cache: &Path, id: i64, path: &Path, modified: i64, size: u32) -> Option<PathBuf> {
    let target = cache.join(format!("{id}-{modified}-{size}.png"));
    if target.exists() { return Some(target); }
    let ext = ext_of(path.to_str()?);
    // Der Änderungszeitpunkt steckt im Namen: Eine geänderte Datei bekommt von selbst einen neuen Versuch.
    let marker = target.with_extension("leer");
    if hopeless(&ext) || failed_before(&marker) { return None; }
    let _slot = Slot::take();
    if target.exists() { return Some(target); }
    if failed_before(&marker) { return None; }
    std::fs::create_dir_all(cache).ok()?;
    let simple = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff"].contains(&ext.as_str());
    if simple && draw(size, &target, { let path = path.to_path_buf(); move || image::ImageReader::open(path).ok()?.with_guessed_format().ok() }) { return Some(target); }
    let stored = || stored_picture(path, &ext).is_some_and(|data| draw_data(data, size, &target));
    // Mitgelieferte Bilder sind sofort da, aber klein. Im Betrachter zählt zuerst die Schärfe.
    let early = size <= 400 || ext == "epub" || kind_of(&ext) == "audio";
    if early && stored() { return Some(target); }
    // Für Musik hätte macOS nur ein Notensymbol.
    if kind_of(&ext) != "audio" && !EXCERPT.contains(&ext.as_str()) && plausible(path, &ext) && native::quick_look(path, size, &target) {
        if ["pdf", "text", "table", "slides"].contains(&kind_of(&ext)) { on_paper(&target); }
        return Some(target);
    }
    if !early && stored() { return Some(target); }
    if SCANNED.contains(&ext.as_str()) && largest_picture(path).is_some_and(|data| draw_data(data, size, &target)) { return Some(target); }
    // Eine gerade nicht erreichbare Datei ist kein Fehlschlag der Vorschau.
    if path.exists() { let _ = std::fs::write(&marker, []); }
    None
}

/// Verkleinert ein Bild und speichert es als PNG. Beschädigte Bilder dürfen die App nicht mitreißen.
fn draw<R: std::io::BufRead + std::io::Seek>(size: u32, target: &Path, open: impl FnOnce() -> Option<image::ImageReader<R>>) -> bool {
    use image::ImageDecoder;
    let work = std::panic::AssertUnwindSafe(|| {
        let mut decoder = open()?.into_decoder().ok()?;
        let turn = decoder.orientation().ok()?;
        let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
        picture.apply_orientation(turn);
        picture.thumbnail(size, size).to_rgba8().save_with_format(target, image::ImageFormat::Png).ok()
    });
    matches!(std::panic::catch_unwind(work), Ok(Some(())))
}

fn draw_data(data: Vec<u8>, size: u32, target: &Path) -> bool {
    draw(size, target, || image::ImageReader::new(Cursor::new(data)).with_guessed_format().ok())
}

/// Vorschau, Titelbild oder Cover, das die Datei selbst mitbringt.
fn stored_picture(path: &Path, ext: &str) -> Option<Vec<u8>> {
    if kind_of(ext) == "audio" {
        use lofty::prelude::*;
        let path = path.to_path_buf();
        return std::panic::catch_unwind(move || {
            let file = lofty::read_from_path(path).ok()?;
            file.tags().iter().flat_map(|tag| tag.pictures()).next().map(|picture| picture.data().to_vec())
        }).ok().flatten();
    }
    let names: &[&str] = match ext {
        "pages" | "numbers" | "key" => &["preview.jpg", "QuickLook/Thumbnail.jpg", "QuickLook/Preview.jpg"],
        "odt" | "ods" | "odp" => &["Thumbnails/thumbnail.png"],
        "docx" | "pptx" | "xlsx" => &["docProps/thumbnail.jpeg", "docProps/thumbnail.jpg", "docProps/thumbnail.png"],
        "sketch" => &["previews/preview.png"],
        "procreate" => &["QuickLook/Thumbnail.png"],
        "3mf" => &["Metadata/thumbnail.png", "Metadata/plate_1.png"],
        "epub" | "cbz" => &[],
        _ => return None,
    };
    if path.is_dir() { return names.iter().find_map(|name| std::fs::read(path.join(name)).ok()); }
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let all: Vec<String> = archive.file_names().filter_map(|name| name.ok().map(|name| name.to_string())).collect();
    let picture = |name: &&String| [".jpg", ".jpeg", ".png", ".webp"].iter().any(|end| name.to_lowercase().ends_with(end));
    let chosen = match ext {
        "epub" => all.iter().filter(picture).find(|name| name.to_lowercase().contains("cover")),
        "cbz" => all.iter().filter(picture).min(),
        _ => names.iter().find_map(|name| all.iter().find(|have| have == name)),
    }?;
    let mut data = Vec::new();
    archive.by_name(chosen).ok()?.take(40_000_000).read_to_end(&mut data).ok()?;
    Some(data)
}

/// Kamera- und Affinity-Dateien enthalten ein fertiges JPEG oder PNG, falls macOS sie nicht kennt.
const SCANNED: &[&str] = &["raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf", "afphoto", "afdesign", "afpub"];

fn largest_picture(path: &Path) -> Option<Vec<u8>> {
    if path.metadata().ok()?.len() > 150_000_000 { return None; }
    let data = std::fs::read(path).ok()?;
    let start = (0..data.len().saturating_sub(8))
        .filter(|at| data[*at..].starts_with(&[0xff, 0xd8, 0xff]) || data[*at..].starts_with(b"\x89PNG\r\n\x1a\n")).take(40)
        .filter_map(|at| {
            let (wide, high) = image::ImageReader::new(Cursor::new(&data[at..])).with_guessed_format().ok()?.into_dimensions().ok()?;
            (wide >= 64 && high >= 64).then_some((wide as u64 * high as u64, at))
        }).max()?.1;
    Some(data[start..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beschaedigtes_geht_nicht_an_macos() {
        let temp = tempfile::tempdir().unwrap();
        let check = |name: &str, data: &[u8]| { let path = temp.path().join(name); std::fs::write(&path, data).unwrap(); plausible(&path, &ext_of(name)) };
        assert!(check("a.pdf", b"%PDF-1.7\n") && check("a.mov", b"\0\0\0\x14ftypqt  ") && check("a.rtf", b"{\\rtf1}"));
        assert!(!check("b.pdf", b"kaputt") && !check("b.docx", b"PKkaputt") && !check("b.rtf", b"") && !check("b.jpg", b"text"));
        assert!(check("a.doc", b"{\\rtf1}") && check("a.xls", &[0xd0, 0xcf, 0x11, 0xe0, 0]) && check("a.ttf", b"\0\x01\0\0x") && check("a.cr2", b"II*\0"));
        assert!(!check("b.doc", b"\0\x01") && !check("b.ttf", b"kaputt") && !check("b.cr2", b"\0\x01"));
    }

    #[test]
    fn durchsichtige_seiten_werden_weiss() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("a.png");
        image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba([0, 0, 0, if x == 0 { 0 } else { 255 }])).save(&path).unwrap();
        on_paper(&path);
        let made = image::open(&path).unwrap().to_rgba8();
        assert_eq!((made.get_pixel(0, 0).0, made.get_pixel(1, 0).0), ([255; 4], [0, 0, 0, 255]));
    }
}
