//! Bordwerkzeuge von macOS. Alle lesen nur das Original und schreiben höchstens in den Datenordner der App.
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Führt ein Programm mit Zeitlimit aus und liefert die Standardausgabe.
pub fn run(command: &mut Command, limit: Duration) -> Option<Vec<u8>> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut data).ok().map(|_| data)
    });
    let end = Instant::now() + limit;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let data = reader.join().ok().flatten();
    if ok { data } else { None }
}

/// Word, RTF und OpenDocument über textutil. `format` ist "html" oder "txt".
pub fn textutil(path: &Path, format: &str) -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut command = Command::new("/usr/bin/textutil");
    command.args(["-convert", format, "-encoding", "UTF-8", "-stdout"]).arg(path);
    run(&mut command, Duration::from_secs(20)).map(|data| String::from_utf8_lossy(&data).into_owned())
}

/// Vorschaubild über Quick Look, für alles, was macOS kennt (Pages, Keynote, Photoshop, RAW ...).
pub fn quick_look(path: &Path, size: u32, target: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let work = target.with_extension("ql");
    if std::fs::create_dir_all(&work).is_err() {
        return false;
    }
    let mut command = Command::new("/usr/bin/qlmanage");
    command.args(["-t", "-s", &size.to_string(), "-o"]).arg(&work).arg(path);
    // Ohne passendes Bild beendet sich qlmanage auf manchen Systemen nie. Für Kacheln zählt Tempo, im Betrachter Geduld.
    let _ = run(&mut command, Duration::from_secs(if size <= 400 { 5 } else { 20 }));
    let made = std::fs::read_dir(&work).ok()
        .and_then(|mut entries| entries.find_map(|entry| entry.ok()).map(|entry| entry.path()));
    let ok = made.is_some_and(|image| std::fs::rename(image, target).is_ok());
    let _ = std::fs::remove_dir_all(&work);
    ok
}

/// Gehört die Datei zu iCloud Drive oder einem anderen Cloud-Ordner? Herausziehen würde sie auf allen Geräten entfernen.
pub fn in_cloud(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.contains("/Library/Mobile Documents/") || text.contains("/Library/CloudStorage/") { return true; }
    // Schreibtisch und Dokumente können über iCloud laufen, ohne dass der Pfad es verrät.
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        let url = NSURL::fileURLWithPath(&NSString::from_str(&text));
        return NSFileManager::defaultManager().isUbiquitousItemAtURL(&url);
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// Legt eine Datei in den Papierkorb. Auf Laufwerken ohne Papierkorb schlägt das fehl, und die Datei bleibt liegen.
#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> anyhow::Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().ok_or_else(|| anyhow::anyhow!("Ungültiger Pfad"))?));
    NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))
}

/// Nur zum Entwickeln: Der Ordner für den Papierkorb kommt aus der Umgebung.
#[cfg(not(target_os = "macos"))]
pub fn trash(path: &Path) -> anyhow::Result<()> {
    let bin = std::env::var("DOCZILLA_PAPIERKORB").map_err(|_| anyhow::anyhow!("Hier gibt es keinen Papierkorb."))?;
    std::fs::create_dir_all(&bin)?;
    std::fs::copy(path, Path::new(&bin).join(path.file_name().unwrap_or_default()))?;
    Ok(std::fs::remove_file(path)?)
}

/// Hinterlässt am Ort `at` einen Alias auf `target`.
#[cfg(target_os = "macos")]
pub fn make_alias(target: &Path, at: &Path) -> anyhow::Result<()> {
    use objc2_foundation::{NSString, NSURLBookmarkCreationOptions, NSURL};
    let url = |path: &Path| path.to_str().map(|path| NSURL::fileURLWithPath(&NSString::from_str(path))).ok_or_else(|| anyhow::anyhow!("Ungültiger Pfad"));
    if at.symlink_metadata().is_ok() { anyhow::bail!("Der Ort ist schon belegt."); }
    let options = NSURLBookmarkCreationOptions::SuitableForBookmarkFile;
    let data = url(target)?.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(options, None, None).map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))?;
    let place = url(at)?;
    NSURL::writeBookmarkData_toURL_options_error(&data, &place, options.0).map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))
}

#[cfg(not(target_os = "macos"))]
pub fn make_alias(target: &Path, at: &Path) -> anyhow::Result<()> { Ok(std::os::unix::fs::symlink(target, at)?) }

/// Alias des Finders oder symbolische Verknüpfung, also kein eigener Inhalt
pub fn is_alias(path: &Path) -> bool {
    let Ok(meta) = path.symlink_metadata() else { return false };
    if meta.is_symlink() { return true; }
    let mut head = [0u8; 12];
    meta.is_file() && std::fs::File::open(path).and_then(|mut file| std::io::Read::read_exact(&mut file, &mut head)).is_ok() && head == *b"book\0\0\0\0mark"
}

/// Ist das Laufwerk zu diesem Pfad angeschlossen? Ein abgezogenes darf keinen leeren Ersatzordner unter /Volumes bekommen.
pub fn mounted(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(rest) = path.strip_prefix("/Volumes") else { return true };
    let Some(name) = rest.components().next() else { return false };
    let device = |path: &Path| path.metadata().ok().map(|meta| meta.dev());
    match (device(&Path::new("/Volumes").join(name)), device(Path::new("/Volumes"))) { (Some(drive), Some(system)) => drive != system, _ => false }
}
