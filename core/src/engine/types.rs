//! Abgewählte Dateitypen. DocZilla merkt sich solche Dateien, liest und zeigt sie aber nicht.
//! Der Eintrag bleibt samt Tags, Kategorie und Notizen bestehen (Zustand 3 in `files.missing`) und kommt beim Anwählen zurück.
use super::*;

/// Zustand in `files.missing` für Dateien eines abgewählten Typs
pub const HIDDEN: i64 = 3;
const KEY: &str = "hidden_types";

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Hidden {
    /// Ganze Arten, siehe `kind::KINDS`, dazu "other"
    pub kinds: Vec<String>,
    /// Einzelne Endungen ohne Punkt
    pub exts: Vec<String>,
}

impl Hidden {
    pub fn load(db: &Connection) -> Result<Hidden> {
        let value: Option<String> = db.query_row("SELECT value FROM settings WHERE key=?1", [KEY], |r| r.get(0)).optional()?;
        Ok(value.and_then(|value| serde_json::from_str(&value).ok()).unwrap_or_default())
    }

    pub fn hides(&self, ext: &str) -> bool {
        self.exts.iter().any(|hidden| hidden == ext) || self.kinds.iter().any(|hidden| hidden == kind::kind_of(ext))
    }
}

impl Engine {
    /// Alle Arten mit ihren Endungen und der Zahl der Dateien, abgewählte eingeschlossen
    pub(super) fn types(&self) -> Result<Value> {
        let db = self.connection()?;
        let hidden = Hidden::load(&db)?;
        // Aus dem Postfach zählen nur Nachrichten, die DocZilla auch zeigen würde.
        let mut found: BTreeMap<String, i64> = db.prepare(&format!("SELECT ext, count(*) FROM files WHERE missing != 2 AND ({NOT_MAILBOX} OR id IN (SELECT file FROM attachments)
                OR id IN (SELECT file FROM invoices WHERE coalesce(cents, number, sender) IS NOT NULL)) GROUP BY ext"))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for ext in &hidden.exts { found.entry(ext.clone()).or_default(); }
        Ok(kind::KINDS.iter().map(|(name, _)| *name).chain(["other"]).map(|name| {
            let mut exts: Vec<(&String, &i64)> = found.iter().filter(|(ext, _)| kind::kind_of(ext) == name).collect();
            exts.sort_by_key(|(ext, count)| (-**count, (*ext).clone()));
            json!({"kind": name, "on": !hidden.kinds.iter().any(|kind| kind == name), "count": exts.iter().map(|(_, count)| **count).sum::<i64>(),
                "exts": exts.iter().map(|(ext, count)| json!({"ext": ext, "count": count, "on": !hidden.exts.contains(*ext)})).collect::<Vec<_>>()})
        }).collect())
    }

    /// Wählt eine Art (`kind`) oder eine Endung (`ext`) ab oder wieder an. Dateien und Zuordnungen bleiben unberührt.
    pub(super) fn type_set(&self, kind: Option<String>, ext: Option<String>, on: bool) -> Result<()> {
        self.change(|db| {
            let mut hidden = Hidden::load(db)?;
            let (list, value) = match (kind, ext) {
                (Some(kind), None) if kind == "other" || kind::KINDS.iter().any(|(name, _)| *name == kind) => (&mut hidden.kinds, kind),
                (None, Some(ext)) => (&mut hidden.exts, ext.trim_start_matches('.').to_lowercase()),
                _ => bail!("Unbekannter Dateityp"),
            };
            list.retain(|old| *old != value);
            if !on { list.push(value); }
            db.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value=?2", (KEY, serde_json::to_string(&hidden)?))?;
            let exts: Vec<String> = db.prepare("SELECT DISTINCT ext FROM files")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            for ext in exts {
                if hidden.hides(&ext) { db.execute("UPDATE files SET missing=?2 WHERE ext=?1 AND missing < 2", (&ext, HIDDEN))?; }
                else { db.execute("UPDATE files SET missing=0 WHERE ext=?1 AND missing=?2", (&ext, HIDDEN))?; }
            }
            Ok(())
        })?;
        // Was in der Zwischenzeit gelöscht oder geändert wurde, zeigt erst ein Abgleich.
        self.scan()
    }
}
