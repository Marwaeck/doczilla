use crate::{kind::{ext_of, kind_of}, native};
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

/// Dafür hat macOS kein Vorschaubild, die Oberfläche zeigt gleich das Symbol.
fn hopeless(ext: &str) -> bool {
    ext.is_empty() || ["mail", "archive", "code"].contains(&kind_of(ext))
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
    let marker = target.with_extension("ohne");
    if hopeless(&ext) || failed_before(&marker) { return None; }
    let _slot = Slot::take();
    if target.exists() { return Some(target); }
    if failed_before(&marker) { return None; }
    std::fs::create_dir_all(cache).ok()?;
    let simple = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff"].contains(&ext.as_str());
    if simple {
        let owned = path.to_path_buf();
        let out = target.clone();
        // Beschädigte Bilder dürfen die App nicht mitreißen.
        let made = std::panic::catch_unwind(move || {
            use image::ImageDecoder;
            let mut decoder = image::ImageReader::open(owned).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
            let turn = decoder.orientation().ok()?;
            let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
            picture.apply_orientation(turn);
            picture.thumbnail(size, size).to_rgba8().save_with_format(&out, image::ImageFormat::Png).ok()
        });
        if matches!(made, Ok(Some(()))) { return Some(target); }
    }
    if native::quick_look(path, size, &target) { return Some(target); }
    // Eine gerade nicht erreichbare Datei ist kein Fehlschlag der Vorschau.
    if path.exists() { let _ = std::fs::write(&marker, []); }
    None
}
