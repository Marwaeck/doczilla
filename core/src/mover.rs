//! Die einzige Stelle, an der DocZilla eine Originaldatei bewegt. Aufruf nur nach Bestätigung, nie durch Regeln.
//! Überschreibt nichts und löscht keine Originale.
use anyhow::{bail, Context, Result};
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Benennt um, aber nur wenn das Ziel frei ist. Prüfung und Umbenennen sind für das System ein einziger Schritt.
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (CString::new(from.as_os_str().as_bytes())?, CString::new(to.as_os_str().as_bytes())?);
    // SAFETY: Beide Zeiger zeigen auf gültige, nullterminierte Pfade.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

pub fn move_to(from: &Path, to: &Path) -> Result<()> {
    let name = to.file_name().context("Datei hat keinen Namen")?.to_string_lossy().into_owned();
    match rename_exclusive(from, to) {
        Ok(()) => Ok(()),
        Err(error) => bail!("{}", match error.raw_os_error() {
            Some(libc::EEXIST) => format!("Am Ziel gibt es bereits „{name}“. Es wurde nichts verschoben."),
            // rename wechselt keine Laufwerke. Lieber abbrechen als kopieren und löschen.
            Some(libc::EXDEV) => "Das Ziel liegt auf einem anderen Laufwerk. Es wurde nichts verschoben.".into(),
            Some(libc::ENOTSUP) | Some(libc::EINVAL) => "Dieses Laufwerk unterstützt kein Verschieben mit Überschreibschutz. Bitte verwende dafür den Finder.".into(),
            Some(libc::EPERM) | Some(libc::EACCES) => "macOS erlaubt das Verschieben nicht. Die Datei oder der Ordner ist geschützt.".into(),
            _ => format!("Verschieben nicht möglich: {error}"),
        }),
    }
}

/// Kopiert über eine versteckte Zwischendatei. Am Ziel erscheint nur eine vollständige, geprüfte Kopie.
pub fn copy_to(from: &Path, to: &Path, part: &Path) -> Result<()> {
    let work = || -> Result<()> {
        let modified = from.metadata()?.modified()?;
        std::fs::copy(from, part).context("Kopieren nicht möglich")?;
        std::fs::File::options().write(true).open(part)?.set_modified(modified)?;
        let (old, new) = (crate::check::hash_file(from), crate::check::hash_file(part));
        if old.is_none() || old != new { bail!("Die Kopie stimmt nicht mit dem Original überein."); }
        move_to(part, to)
    };
    let result = work();
    // Eigene Zwischendatei, nach Erfolg gibt es sie nicht mehr.
    if result.is_err() { let _ = std::fs::remove_file(part); }
    result
}

/// Schreibt den Inhalt eines E-Mail-Anhangs als eigene Datei. Auch hier erscheint nur eine vollständige, geprüfte Datei.
pub fn write_to(data: &[u8], modified: std::time::SystemTime, to: &Path, part: &Path) -> Result<()> {
    let work = || -> Result<()> {
        std::fs::write(part, data).context("Schreiben nicht möglich")?;
        let file = std::fs::File::options().write(true).open(part)?;
        file.set_modified(modified)?;
        file.sync_all()?;
        if crate::check::hash_file(part) != Some(blake3::hash(data).to_hex().to_string()) { bail!("Die Datei stimmt nicht mit dem Anhang überein."); }
        move_to(part, to)
    };
    let result = work();
    if result.is_err() { let _ = std::fs::remove_file(part); }
    result
}

/// Verschiebt auf ein anderes Laufwerk: kopieren, prüfen, dann das Original in den Papierkorb.
/// Liefert einen Hinweis, wenn das Original liegen bleiben musste. Es entstand dann nur eine Kopie.
pub fn move_across(from: &Path, to: &Path, part: &Path) -> Result<Option<String>> {
    let before = from.symlink_metadata()?;
    copy_to(from, to, part)?;
    std::fs::File::open(to)?.sync_all()?;
    if let Some(directory) = to.parent() { std::fs::File::open(directory)?.sync_all()?; }
    let after = from.symlink_metadata()?;
    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Ok(Some("Das Original wurde währenddessen geändert und blieb deshalb liegen. Am Ziel liegt eine Kopie.".into()));
    }
    Ok(crate::native::trash(from).err().map(|error| format!("Das Original ließ sich nicht in den Papierkorb legen und blieb liegen. Am Ziel liegt eine Kopie. ({error})")))
}
