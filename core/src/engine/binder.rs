//! PDFs zusammenfügen, trennen und drehen. Quellen sind Dateien oder E-Mail-Anhänge, das Ergebnis immer eine neue Datei.
use super::*;
use crate::pages;

/// Ein PDF aus dem Bestand: eine Datei oder ein Anhang
#[derive(Debug, Clone, Deserialize)]
pub struct PdfPart {
    pub id: i64,
    #[serde(default)]
    pub index: Option<usize>,
}

impl Engine {
    fn pdf_data(&self, part: &PdfPart) -> Result<Vec<u8>> {
        match part.index {
            Some(index) => Ok(self.attachment(part.id, index)?.1),
            None => { let path = self.path_of(part.id)?; std::fs::read(&path).with_context(|| format!("„{}“ ist nicht lesbar.", file_name(&path.to_string_lossy()))) }
        }
    }

    pub(super) fn pdf_info(&self, sources: &[PdfPart]) -> Result<Value> {
        Ok(json!(sources.iter().map(|part| match self.pdf_data(part).and_then(|data| pages::open(&data)) {
            Ok(document) => json!(pages::info(&document)),
            Err(error) => json!({"error": format!("{error:#}")}),
        }).collect::<Vec<_>>()))
    }

    /// Ordner der ersten Quelle, als Vorschlag für das Ziel
    pub fn pdf_home(&self, sources: &[PdfPart]) -> Option<PathBuf> {
        let shot = self.shot();
        let file = &shot.get(sources.first()?.id).ok()?.file;
        (!file.mailbox).then(|| PathBuf::from(parent_dir(&file.path)))
    }

    /// Erzeugt je Teil ein PDF. Alle entstehen zuerst im Speicher, geschrieben wird erst, wenn jedes gelungen ist.
    /// Liefert die neuen Pfade und, falls sie in einem Speicherort liegen, ihre Dateien.
    pub fn pdf_build(&self, sources: &[PdfPart], parts: &[Vec<pages::Page>], targets: &[PathBuf]) -> Result<Value> {
        if parts.is_empty() || parts.len() != targets.len() { bail!("Zu jedem Teil gehört genau eine neue Datei."); }
        let documents = sources.iter().map(|part| pages::open(&self.pdf_data(part)?)).collect::<Result<Vec<_>>>()?;
        let made = parts.iter().map(|part| pages::build(&documents, part)).collect::<Result<Vec<_>>>()?;
        if let Some(taken) = targets.iter().find(|target| target.symlink_metadata().is_ok()) {
            bail!("„{}“ gibt es dort schon. Bitte wähle einen anderen Namen, DocZilla überschreibt keine Dokumente.", file_name(&taken.to_string_lossy()));
        }
        for (index, (target, data)) in targets.iter().zip(&made).enumerate() {
            if let Err(error) = pages::write_new(target, data) {
                // Nur entfernen, was dieser Vorgang selbst angelegt hat.
                for done in &targets[..index] { let _ = std::fs::remove_file(done); }
                return Err(error);
            }
        }
        store::log(&self.db.lock().unwrap(), &format!("PDF erstellt: {}", targets.iter().map(|target| file_name(&target.to_string_lossy()).to_string()).collect::<Vec<_>>().join(", ")))?;
        self.scan()?;
        let shot = self.shot();
        let ids: Vec<i64> = targets.iter().filter_map(|target| shot.items.iter().find(|item| Path::new(&item.file.path) == target.as_path())).map(|item| item.file.id).collect();
        Ok(json!({"paths": targets, "ids": ids}))
    }
}
