//! Hält die App aktuell. Neue Fassungen liegen als Archiv mit Beschreibung in einem Ordner auf diesem Mac oder als
//! Release auf GitHub. Von GitHub kommen dieselben zwei Dateien in einen eigenen Ordner, danach ist der Weg gleich.
//! Installiert wird nur auf Knopfdruck. Bis zum letzten Schritt bleibt die laufende Fassung unberührt.
use doczilla_core::{native, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const IDENTIFIER: &str = "de.doczilla.app";
pub const MANIFEST: &str = "aktuell.json";
/// Vom Bauskript vorgegeben, in den Einstellungen änderbar
pub const DEFAULT_DIR: Option<&str> = option_env!("DOCZILLA_UPDATES");
/// "Konto/Repository", vom Bauskript vorgegeben
pub const REPO: Option<&str> = option_env!("DOCZILLA_REPO");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Update {
    pub version: String,
    /// Dateiname des Archivs im selben Ordner
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

macro_rules! fail { ($($text:tt)*) => { return Err(doczilla_core::anyhow!($($text)*)) } }

fn numbers(version: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| parts.len() == 3)
}

/// Neuere Fassung im Ordner? Fehlt die Beschreibung, gibt es einfach kein Update.
pub fn find(dir: &Path, current: &str) -> Result<Option<Update>> {
    let path = dir.join(MANIFEST);
    if !path.exists() { return Ok(None); }
    let update: Update = serde_json::from_slice(&std::fs::read(&path)?).map_err(|e| doczilla_core::anyhow!("Die Update-Beschreibung ist nicht lesbar: {e}"))?;
    let (Some(new), Some(old)) = (numbers(&update.version), numbers(current)) else { fail!("Die Update-Beschreibung nennt keine gültige Version.") };
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if !update.file.chars().all(plain) || !update.file.starts_with(|c: char| c.is_ascii_alphanumeric()) { fail!("Die Update-Beschreibung nennt eine ungültige Datei."); }
    Ok((new > old).then_some(update))
}

/// Holt eine Datei des neuesten Releases nach `dir`. Bei privaten Repositories über das GitHub-Programm gh und dessen
/// Anmeldung, DocZilla selbst kennt keine Zugangsdaten. Ist das Repository öffentlich, genügt curl.
pub fn fetch(repo: &str, file: &str, dir: &Path, limit: Duration) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(file);
    let _ = std::fs::remove_file(&target);
    // Aus dem Finder gestartet kennt eine App den Suchpfad der Shell nicht.
    let gh = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/usr/bin/gh"].iter().find(|path| Path::new(path).exists());
    if let Some(gh) = gh {
        let mut command = Command::new(gh);
        command.args(["release", "download", "--repo", repo, "--pattern", file, "--clobber", "--dir"]).arg(dir).env("GH_PROMPT_DISABLED", "1");
        if native::run(&mut command, limit).is_some() && target.is_file() { return Ok(()); }
    }
    let part = dir.join(format!("{file}.teil"));
    let mut command = Command::new("/usr/bin/curl");
    command.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "-o"]).arg(&part).arg(format!("https://github.com/{repo}/releases/latest/download/{file}"));
    let loaded = native::run(&mut command, limit).is_some() && part.is_file();
    if loaded { std::fs::rename(&part, &target)?; return Ok(()); }
    let _ = std::fs::remove_file(&part);
    if gh.is_none() { fail!("Für Updates von GitHub fehlt das Programm gh. Installiere es und melde dich einmal mit „gh auth login“ an."); }
    fail!("GitHub liefert kein Update. Entweder fehlt die Verbindung, dieser Mac ist nicht mit „gh auth login“ angemeldet, oder es gibt noch keine veröffentlichte Version.")
}

/// Die höhere von zwei Fassungen. Bei Gleichstand gewinnt der Ordner, dann muss nichts geladen werden.
pub fn newer(folder: Option<Update>, github: Option<Update>) -> Option<(Update, bool)> {
    match (folder, github) {
        (Some(a), Some(b)) if numbers(&b.version) > numbers(&a.version) => Some((b, true)),
        (Some(a), _) => Some((a, false)),
        (None, b) => b.map(|b| (b, true)),
    }
}

/// Das Programmpaket, aus dem diese App läuft
pub fn bundle() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = program.parent()?.parent()?.parent()?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// Prüft das Archiv vollständig und tauscht erst dann das Paket aus. Die bisherige Fassung kommt nach `previous`.
pub fn install(dir: &Path, update: &Update, bundle: &Path, previous: &Path) -> Result<()> {
    let archive = dir.join(&update.file);
    let data = std::fs::read(&archive).map_err(|e| doczilla_core::anyhow!("Das Update ist nicht lesbar: {e}"))?;
    let sum: String = Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect();
    if !sum.eq_ignore_ascii_case(&update.sha256) { fail!("Das Update ist beschädigt. Es wurde nichts geändert."); }

    // Neben der App auspacken, damit der Austausch ein einziger Schritt auf demselben Laufwerk ist.
    let work = bundle.parent().unwrap_or(Path::new("/")).join(format!(".DocZilla-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    if let Err(error) = std::fs::create_dir(&work) { fail!("DocZilla darf seinen Programmordner nicht ändern: {error}"); }
    let result = unpack(&data, &work).and_then(|new| {
        check(&new, &update.version)?;
        swap(&new, bundle)?;
        // Ab hier läuft die neue Fassung. Die alte aufzuheben ist ein Zusatz und darf scheitern.
        let _ = std::fs::remove_dir_all(previous);
        if let Some(parent) = previous.parent() { let _ = std::fs::create_dir_all(parent); }
        let _ = std::fs::rename(&new, previous);
        Ok(())
    });
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn unpack(data: &[u8], work: &Path) -> Result<PathBuf> {
    // Genau die geprüften Bytes auspacken, nicht noch einmal die Datei im Ordner lesen.
    let copy = work.join("update.tar.gz");
    std::fs::write(&copy, data)?;
    if !Command::new("/usr/bin/tar").arg("-xzf").arg(&copy).arg("-C").arg(work).status()?.success() { fail!("Das Update lässt sich nicht auspacken."); }
    Ok(work.join("DocZilla.app"))
}

fn check(new: &Path, version: &str) -> Result<()> {
    let info = std::fs::read_to_string(new.join("Contents/Info.plist")).unwrap_or_default();
    let value = |key: &str| info.split_once(&format!("<key>{key}</key>"))?.1.split_once("<string>")?.1.split_once("</string>").map(|(text, _)| text.to_string());
    if value("CFBundleIdentifier").as_deref() != Some(IDENTIFIER) || value("CFBundleShortVersionString").as_deref() != Some(version) || !new.join("Contents/MacOS/DocZilla").is_file() {
        fail!("Das Update enthält nicht die angekündigte DocZilla-Version. Es wurde nichts geändert.");
    }
    if cfg!(target_os = "macos") && !Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(new).status()?.success() {
        fail!("Die Signatur des Updates ist ungültig. Es wurde nichts geändert.");
    }
    Ok(())
}

/// Tauscht zwei Ordner in einem Schritt. So gibt es nie einen Moment ohne lauffähige App.
fn swap(a: &Path, b: &Path) -> Result<()> {
    let (from, to) = (CString::new(a.as_os_str().as_bytes())?, CString::new(b.as_os_str().as_bytes())?);
    // SAFETY: Beide Zeiger zeigen auf gültige, nullterminierte Pfade.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    #[cfg(target_os = "linux")]
    let result = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_EXCHANGE) };
    if result != 0 { fail!("Die App lässt sich nicht austauschen: {}", std::io::Error::last_os_error()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(dir: &Path, version: &str, text: &str) -> PathBuf {
        let app = dir.join("DocZilla.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/DocZilla"), text).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), format!("<key>CFBundleIdentifier</key><string>{IDENTIFIER}</string>\n<key>CFBundleShortVersionString</key><string>{version}</string>")).unwrap();
        // Auf dem Mac verlangt die Prüfung eine gültige Signatur.
        if cfg!(target_os = "macos") { let _ = Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).status(); }
        app
    }

    #[test]
    fn versionen() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(find(temp.path(), "0.2.0").unwrap(), None);
        let write = |version: &str, file: &str| std::fs::write(temp.path().join(MANIFEST), format!(r#"{{"version":"{version}","file":"{file}","sha256":"x"}}"#)).unwrap();
        write("0.10.0", "a.tar.gz");
        assert_eq!(find(temp.path(), "0.9.3").unwrap().unwrap().version, "0.10.0");
        assert_eq!(find(temp.path(), "0.10.0").unwrap(), None);
        assert_eq!(find(temp.path(), "1.0.0").unwrap(), None);
        write("0.10.0", "../a.tar.gz");
        assert!(find(temp.path(), "0.9.3").is_err());
        write("neu", "a.tar.gz");
        assert!(find(temp.path(), "0.9.3").is_err());
        write("0.10.0", "--repo");
        assert!(find(temp.path(), "0.9.3").is_err(), "kein Schalter als Dateiname");
        let update = |version: &str| Some(Update { version: version.into(), file: "a".into(), sha256: String::new(), notes: String::new() });
        let pick = |a, b| newer(a, b).map(|(update, github)| (update.version, github));
        assert_eq!(pick(update("0.9.0"), update("0.10.0")), Some(("0.10.0".into(), true)));
        assert_eq!(pick(update("0.10.0"), update("0.10.0")), Some(("0.10.0".into(), false)));
        assert_eq!(pick(None, update("0.2.0")), Some(("0.2.0".into(), true)));
        assert_eq!(pick(None, None), None);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn tauscht_nur_gepruefte_pakete() {
        let temp = tempfile::tempdir().unwrap();
        let (updates, programs, build) = (temp.path().join("updates"), temp.path().join("Programme"), temp.path().join("bau"));
        for dir in [&updates, &programs, &build] { std::fs::create_dir_all(dir).unwrap(); }
        let installed = app(&programs, "0.2.0", "alt");
        app(&build, "0.3.0", "neu");
        assert!(Command::new("/usr/bin/tar").arg("-czf").arg(updates.join("neu.tar.gz")).arg("-C").arg(&build).arg("DocZilla.app").status().unwrap().success());
        let sha256: String = Sha256::digest(std::fs::read(updates.join("neu.tar.gz")).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        let update = Update { version: "0.3.0".into(), file: "neu.tar.gz".into(), sha256, notes: String::new() };
        let previous = temp.path().join("vorher/DocZilla.app");
        let program = |app: &Path| std::fs::read_to_string(app.join("Contents/MacOS/DocZilla")).unwrap_or_default();

        for wrong in [Update { sha256: "0".repeat(64), ..update.clone() }, Update { version: "0.4.0".into(), ..update.clone() }, Update { file: "fehlt".into(), ..update.clone() }] {
            assert!(install(&updates, &wrong, &installed, &previous).is_err());
            assert_eq!(program(&installed), "alt");
            assert_eq!(std::fs::read_dir(&programs).unwrap().count(), 1, "keine Reste");
        }
        install(&updates, &update, &installed, &previous).unwrap();
        assert_eq!((program(&installed), program(&previous)), ("neu".into(), "alt".into()));
        assert_eq!(std::fs::read_dir(&programs).unwrap().count(), 1, "keine Reste");
    }
}
