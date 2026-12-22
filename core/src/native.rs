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
