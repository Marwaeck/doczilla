use crate::kind::{ext_of, in_mailbox};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: String,
    pub size: i64,
    pub created: i64,
    pub modified: i64,
    pub inode: i64,
    /// Liegt nur in iCloud. Lesen würde die Datei herunterladen.
    pub cloud: bool,
}

#[derive(Debug, Default)]
pub struct ScanResult {
    pub files: Vec<Found>,
    /// Fehlende oder von macOS gesperrte Speicherorte.
    pub unreadable: Vec<String>,
}

const SKIP_DIRS: &[&str] = &["node_modules", "Pods", "DerivedData", "__pycache__", "venv", "site-packages", "bower_components"];
/// Ordner, die der Finder als eine Datei zeigt: Dokumente aufnehmen, ...
const DOC_PACKAGES: &[&str] = &["pages", "numbers", "key", "rtfd"];
/// ... Programme und Mediatheken übergehen.
const SKIP_PACKAGES: &[&str] = &["app", "framework", "bundle", "photoslibrary", "musiclibrary", "tvlibrary", "imovielibrary",
    "xcodeproj", "xcworkspace", "playground", "fcpbundle", "logicx", "band", "sparsebundle", "plugin", "kext", "lproj"];

/// Bereiche eines Postfachs ohne Belege: Verwaltung, ausgelagerte Anhänge (kommen über ihre Nachricht), Papierkorb, Werbung, Entwürfe.
const SKIP_MAIL: &[&str] = &["MailData", "Attachments", "Trash.mbox", "Deleted Messages.mbox", "Deleted Items.mbox", "Papierkorb.mbox", "Gelöschte Objekte.mbox",
    "Gelöschte Elemente.mbox", "Junk.mbox", "Junk E-mail.mbox", "Junk-E-Mail.mbox", "Spam.mbox", "Spamverdacht.mbox", "Werbung.mbox", "Drafts.mbox", "Entwürfe.mbox", "Outbox.mbox"];

fn skipped_mail(name: &str) -> bool {
    let name = crate::fold(name);
    SKIP_MAIL.iter().any(|skip| crate::fold(skip) == name)
}

/// Liest die Speicherorte ein. Hier wird nichts geschrieben.
pub fn scan(sources: &[String]) -> ScanResult {
    let mut result = ScanResult::default();
    let mut seen = HashSet::new();
    let home_library = std::env::var("HOME").map(|home| format!("{home}/Library")).unwrap_or_default();
    for source in sources {
        if std::fs::read_dir(source).is_err() {
            result.unreadable.push(source.clone());
            continue;
        }
        let mut walker = WalkDir::new(source).follow_links(false).into_iter();
        while let Some(entry) = walker.next() {
            let Ok(entry) = entry else { continue };
            if entry.depth() == 0 {
                continue;
            }
            let Some(name) = entry.file_name().to_str() else { continue };
            let Some(path) = entry.path().to_str() else { continue };
            let is_dir = entry.file_type().is_dir();
            if name.starts_with('.') {
                if is_dir { walker.skip_current_dir(); }
                continue;
            }
            let mailbox = in_mailbox(path);
            if is_dir && mailbox {
                if skipped_mail(name) { walker.skip_current_dir(); }
                continue;
            }
            if mailbox && !name.ends_with(".emlx") { continue; }
            if is_dir {
                let ext = ext_of(name);
                if DOC_PACKAGES.contains(&ext.as_str()) {
                    walker.skip_current_dir();
                } else {
                    if skipped(name, &ext) || path == home_library {
                        walker.skip_current_dir();
                    }
                    continue;
                }
            } else if !entry.file_type().is_file() {
                continue;
            }
            if let Some(found) = inspect(entry.path()) {
                if seen.insert(found.path.clone()) {
                    result.files.push(found);
                }
            }
        }
    }
    result
}

fn skipped(name: &str, ext: &str) -> bool {
    SKIP_DIRS.contains(&name) || SKIP_PACKAGES.contains(&ext)
}

/// Wo eine Datei aus diesem Ordner beim Einlesen landet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    /// Gehört zu einem Speicherort
    Visible,
    /// Liegt außerhalb, ließe sich aber als Speicherort aufnehmen
    Outside,
    /// Wird beim Einlesen immer übergangen, etwa versteckte Ordner oder Programmpakete
    Skipped,
}

pub fn reach(sources: &[String], directory: &str) -> Reach {
    if in_mailbox(directory) { return Reach::Skipped; }
    let Some(source) = sources.iter().find(|s| *s == directory || crate::is_inside(directory, s)) else { return Reach::Outside };
    let home_library = std::env::var("HOME").map(|home| format!("{home}/Library")).unwrap_or_default();
    let mut path = source.trim_end_matches('/').to_string();
    for name in directory[path.len()..].split('/').filter(|name| !name.is_empty()) {
        path = format!("{path}/{name}");
        let ext = ext_of(name);
        if name.starts_with('.') || skipped(name, &ext) || DOC_PACKAGES.contains(&ext.as_str()) || path == home_library { return Reach::Skipped; }
    }
    Reach::Visible
}

pub fn inspect(path: &Path) -> Option<Found> {
    let meta = path.symlink_metadata().ok()?;
    let ms = |time: std::io::Result<std::time::SystemTime>| {
        time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
    };
    Some(Found {
        path: path.to_str()?.to_string(),
        size: if meta.is_dir() { 0 } else { meta.len() as i64 },
        created: ms(meta.created()),
        modified: ms(meta.modified()),
        inode: meta.ino() as i64,
        cloud: is_cloud_only(&meta),
    })
}

#[cfg(target_os = "macos")]
fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
    const SF_DATALESS: u32 = 0x4000_0000;
    std::os::macos::fs::MetadataExt::st_flags(meta) & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
fn is_cloud_only(_: &std::fs::Metadata) -> bool {
    false
}
