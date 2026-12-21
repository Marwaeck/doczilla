use crate::{kind::ext_of, native};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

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

/// Liefert das zwischengespeicherte Vorschaubild oder erzeugt es im Datenordner der App.
pub fn thumbnail(cache: &Path, id: i64, path: &Path, modified: i64, size: u32) -> Option<PathBuf> {
    let target = cache.join(format!("{id}-{modified}-{size}.png"));
    if target.exists() { return Some(target); }
    let _slot = Slot::take();
    if target.exists() { return Some(target); }
    std::fs::create_dir_all(cache).ok()?;
    let ext = ext_of(path.to_str()?);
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
    native::quick_look(path, size, &target).then_some(target)
}
