use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Die einzige Stelle, an der DocZilla eine Originaldatei bewegt.
/// Aufruf nur nach Bestätigung im Systemdialog, nie durch Regeln. Überschreibt nichts.
pub fn move_original(path: &Path, directory: &Path) -> Result<PathBuf> {
    let name = path.file_name().context("Datei hat keinen Namen")?;
    let target = directory.join(name);
    if target.symlink_metadata().is_ok() {
        bail!("Im Zielordner gibt es bereits „{}“. Es wurde nichts verschoben.", name.to_string_lossy());
    }
    // rename wechselt keine Laufwerke. Dort lieber abbrechen als kopieren und löschen.
    std::fs::rename(path, &target)
        .context("Verschieben nicht möglich. Liegt das Ziel auf einem anderen Laufwerk, bitte den Finder verwenden")?;
    Ok(target)
}
