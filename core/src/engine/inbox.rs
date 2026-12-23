//! Eingang für Belege vom iPhone. Es entstehen nur neue Dateien, Vorhandenes bleibt, wie es ist.
use super::*;
use crate::pages;

/// Erkennt am Inhalt, ob es ein erlaubtes Dokument ist, und liefert die passende Endung.
pub fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"%PDF-") { return Some("pdf"); }
    if data.starts_with(&[0xff, 0xd8, 0xff]) { return Some("jpg"); }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") { return Some("png"); }
    let brand = data.get(8..12)?;
    (&data[4..8] == b"ftyp" && [&b"heic"[..], b"heix", b"mif1", b"msf1", b"heim", b"heis"].contains(&brand)).then_some("heic")
}

/// Macht aus einem Namen vom iPhone einen gültigen Dateinamen ohne Endung.
fn clean_name(name: &str) -> String {
    let name: String = name.chars().map(|c| if "/\\:".contains(c) || c.is_control() { '-' } else { c }).take(120).collect();
    let name = name.trim().trim_start_matches('.').trim();
    let stem = match name.rsplit_once('.') { Some((stem, ext)) if ["pdf", "jpg", "jpeg", "png", "heic"].contains(&ext.to_lowercase().as_str()) => stem.trim(), _ => name };
    if stem.is_empty() { "Beleg".into() } else { stem.into() }
}

impl Engine {
    /// Schreibt einen Vorgang ins Protokoll der App.
    pub fn note(&self, text: &str) { let _ = store::log(&self.db.lock().unwrap(), text); }

    /// Meldet der Oberfläche ein Ereignis.
    pub fn tell(&self, event: &str) { (self.emit)(event, Value::Null); }

    /// Der erfasste Text eines Dokuments, wie ihn auch die Suche kennt
    pub fn text_of(&self, id: i64) -> Result<String> {
        self.shot().get(id)?;
        Ok(self.db.lock().unwrap().query_row("SELECT body FROM fts WHERE rowid=?1", [id], |r| r.get(0)).optional()?.unwrap_or_default())
    }

    /// Legt den Eingang an und nimmt ihn als Speicherort auf, falls er nicht schon in einem liegt.
    pub fn open_inbox(&self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder).with_context(|| format!("Der Ordner „{}“ lässt sich nicht anlegen.", folder.display()))?;
        match self.reach(folder)? {
            scan::Reach::Visible => Ok(()),
            scan::Reach::Skipped => bail!("DocZilla liest diesen Ordner nicht ein. Bitte wähle einen anderen."),
            scan::Reach::Outside => self.add_source(folder.to_str().context("Ungültiger Pfad")?),
        }
    }

    /// Legt ein neues Dokument im Eingang ab. Ist der Name vergeben, bekommt es eine Nummer.
    pub fn receive(&self, folder: &Path, name: &str, data: &[u8]) -> Result<PathBuf> {
        let ext = sniff(data).context("Dieses Format nimmt DocZilla vom iPhone nicht an. Möglich sind PDF, JPEG, PNG und HEIC.")?;
        self.open_inbox(folder)?;
        let stem = clean_name(name);
        let target = (1..1000).map(|n| folder.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") }))
            .find(|path| path.symlink_metadata().is_err()).context("Dieser Name ist zu oft vergeben.")?;
        pages::write_new(&target, data)?;
        self.note(&format!("Vom iPhone empfangen: {}", file_name(&target.to_string_lossy())));
        self.scan()?;
        Ok(target)
    }
}
