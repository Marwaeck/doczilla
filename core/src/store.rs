use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use std::path::Path;

const SCHEMA_VERSION: i64 = 5;

const SCHEMA: &str = "
CREATE TABLE sources (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
CREATE TABLE files (
  id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, ext TEXT NOT NULL, kind TEXT NOT NULL,
  size INTEGER NOT NULL, created INTEGER NOT NULL, modified INTEGER NOT NULL, inode INTEGER NOT NULL,
  cloud INTEGER NOT NULL DEFAULT 0, missing INTEGER NOT NULL DEFAULT 0, hash TEXT,
  -- 0 offen, 1 Text erfasst, 2 kein Text, 3 nicht lesbar, 4 wartet auf Texterkennung
  indexed INTEGER NOT NULL DEFAULT 0, added INTEGER NOT NULL);
CREATE INDEX files_inode ON files(inode);
CREATE INDEX files_open ON files(indexed) WHERE indexed = 0;
CREATE TABLE categories (id INTEGER PRIMARY KEY, name TEXT NOT NULL, color TEXT NOT NULL);
CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, color TEXT NOT NULL);
CREATE TABLE folders (id INTEGER PRIMARY KEY, name TEXT NOT NULL, parent INTEGER REFERENCES folders ON DELETE CASCADE);
CREATE TABLE rules (id INTEGER PRIMARY KEY, position INTEGER NOT NULL, body TEXT NOT NULL);
-- state 1: zugeordnet, -1: trotz Regel entfernt
CREATE TABLE file_tags (file INTEGER NOT NULL REFERENCES files ON DELETE CASCADE,
  target INTEGER NOT NULL REFERENCES tags ON DELETE CASCADE, state INTEGER NOT NULL, PRIMARY KEY (file, target)) WITHOUT ROWID;
CREATE TABLE file_folders (file INTEGER NOT NULL REFERENCES files ON DELETE CASCADE,
  target INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE, state INTEGER NOT NULL, PRIMARY KEY (file, target)) WITHOUT ROWID;
-- category_manual 0: Regeln entscheiden, 1: category gilt, auch wenn leer
CREATE TABLE file_meta (file INTEGER PRIMARY KEY REFERENCES files ON DELETE CASCADE,
  category_manual INTEGER NOT NULL DEFAULT 0, category INTEGER REFERENCES categories ON DELETE SET NULL,
  favorite INTEGER, note TEXT NOT NULL DEFAULT '', due TEXT, due_done INTEGER NOT NULL DEFAULT 0);
CREATE TABLE attachments (id INTEGER PRIMARY KEY, file INTEGER NOT NULL REFERENCES files ON DELETE CASCADE,
  idx INTEGER NOT NULL, name TEXT NOT NULL, size INTEGER NOT NULL);
CREATE INDEX attachments_file ON attachments(file);
CREATE TABLE searches (id INTEGER PRIMARY KEY, name TEXT NOT NULL, body TEXT NOT NULL);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE log (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, text TEXT NOT NULL);
CREATE VIRTUAL TABLE fts USING fts5(body, tokenize = 'unicode61 remove_diacritics 2');
CREATE TRIGGER files_fts AFTER DELETE ON files BEGIN DELETE FROM fts WHERE rowid = old.id; END;
INSERT INTO categories (name, color) VALUES ('Rechnungen', 'gold'), ('Verträge', 'blue'), ('Privat', 'berry'), ('Arbeit', 'teal');
";

/// Verlauf der verschobenen und kopierten Originale. Jede Zeile entsteht, bevor sich auf der Festplatte etwas ändert.
/// state: geplant, erledigt, gescheitert, rückwärts (Zurücklegen läuft), zurück
const MOVES: &str = "
CREATE TABLE moves (id INTEGER PRIMARY KEY, batch INTEGER NOT NULL, label TEXT NOT NULL, source TEXT NOT NULL, target TEXT NOT NULL,
  copy INTEGER NOT NULL, file INTEGER NOT NULL, inode INTEGER NOT NULL, state TEXT NOT NULL, note TEXT NOT NULL DEFAULT '');
CREATE INDEX moves_batch ON moves(batch);
";

/// Betreff und Datum von E-Mails, weil Apple Mail seine Dateien nur nummeriert
const MAILS: &str = "
ALTER TABLE files ADD COLUMN title TEXT;
ALTER TABLE files ADD COLUMN dated INTEGER;
";

/// Ausgelesene Rechnungsdaten, erweiterter Verlauf und Vorschläge für die Ablage
const BILLS: &str = "
-- manual 1: vom Nutzer eingetragen, wird nie überschrieben. Ohne Angaben heißt das: keine Rechnung
CREATE TABLE invoices (file INTEGER PRIMARY KEY REFERENCES files ON DELETE CASCADE, manual INTEGER NOT NULL DEFAULT 0,
  sender TEXT, number TEXT, date TEXT, cents INTEGER, currency TEXT, payable TEXT);
-- billed 0: Text ist erfasst, aber noch nicht nach Rechnungsdaten durchsucht
ALTER TABLE files ADD COLUMN billed INTEGER NOT NULL DEFAULT 0;
UPDATE files SET billed = 1 WHERE indexed <> 1;
CREATE INDEX files_billed ON files(billed) WHERE billed = 0;
-- Nachrichten ohne Anhang hatten bisher keinen gespeicherten Text, können aber selbst eine Rechnung sein.
UPDATE files SET indexed = 0 WHERE ext = 'emlx' AND id NOT IN (SELECT file FROM attachments);
-- part: Nummer des E-Mail-Anhangs, across: über Laufwerksgrenzen, alias: am alten Ort bleibt ein Alias
ALTER TABLE moves ADD COLUMN part INTEGER;
ALTER TABLE moves ADD COLUMN across INTEGER NOT NULL DEFAULT 0;
ALTER TABLE moves ADD COLUMN alias INTEGER NOT NULL DEFAULT 0;
-- Abgelegter Anhang und die E-Mail, aus der er stammt
CREATE TABLE links (file INTEGER PRIMARY KEY REFERENCES files ON DELETE CASCADE, mail INTEGER NOT NULL REFERENCES files ON DELETE CASCADE, part INTEGER NOT NULL);
-- Für diese Dateien soll keine Regel mehr die Ablage vorschlagen.
CREATE TABLE refused (file INTEGER PRIMARY KEY REFERENCES files ON DELETE CASCADE);
";

/// Absender, Datum, eigene Felder und Verknüpfungen für alle Dokumente
const FACTS: &str = "
-- Automatisch gelesen. Was der Nutzer einträgt, steht in file_meta und geht vor.
CREATE TABLE letters (file INTEGER PRIMARY KEY REFERENCES files ON DELETE CASCADE, sender TEXT, day TEXT);
-- NULL: automatisch, leerer Text: ausdrücklich kein Absender
ALTER TABLE file_meta ADD COLUMN sender TEXT;
ALTER TABLE file_meta ADD COLUMN day TEXT;
-- kind: text, number, money, date
CREATE TABLE fields (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, kind TEXT NOT NULL);
CREATE TABLE file_fields (file INTEGER NOT NULL REFERENCES files ON DELETE CASCADE,
  target INTEGER NOT NULL REFERENCES fields ON DELETE CASCADE, value TEXT NOT NULL, PRIMARY KEY (file, target)) WITHOUT ROWID;
-- Verknüpfte Dokumente, jedes Paar einmal
CREATE TABLE relations (a INTEGER NOT NULL REFERENCES files ON DELETE CASCADE, b INTEGER NOT NULL REFERENCES files ON DELETE CASCADE,
  PRIMARY KEY (a, b), CHECK (a < b)) WITHOUT ROWID;
CREATE INDEX relations_b ON relations(b);
-- Texte, die schon erfasst sind, noch einmal durchsehen
UPDATE files SET billed = 0 WHERE indexed IN (1, 4);
";

pub fn open(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path).with_context(|| format!("Datenbank {} lässt sich nicht öffnen", path.display()))?;
    db.busy_timeout(std::time::Duration::from_secs(20))?;
    // Gleich zum Schreiben öffnen: Wer erst liest und dann schreibt, scheitert sonst sofort, wenn dazwischen jemand anderes schrieb
    db.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 => db.execute_batch(&format!("BEGIN; {SCHEMA} {MOVES} {MAILS} {BILLS} {FACTS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        1 => db.execute_batch(&format!("BEGIN; {MOVES} {MAILS} {BILLS} {FACTS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        2 => db.execute_batch(&format!("BEGIN; {MAILS} {BILLS} {FACTS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        3 => db.execute_batch(&format!("BEGIN; {BILLS} {FACTS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        4 => db.execute_batch(&format!("BEGIN; {FACTS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        SCHEMA_VERSION => {}
        newer => bail!("Die Datenbank stammt aus einer neueren DocZilla-Version ({newer})."),
    }
    Ok(db)
}

pub fn log(db: &Connection, text: &str) -> Result<()> {
    db.execute("INSERT INTO log (at, text) VALUES (?1, ?2)", (crate::now_ms(), text))?;
    db.execute("DELETE FROM log WHERE id <= (SELECT max(id) FROM log) - 1000", [])?;
    Ok(())
}
