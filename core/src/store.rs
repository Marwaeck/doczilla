use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use std::path::Path;

const SCHEMA_VERSION: i64 = 3;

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

pub fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path).with_context(|| format!("Datenbank {} lässt sich nicht öffnen", path.display()))?;
    db.busy_timeout(std::time::Duration::from_secs(20))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 => db.execute_batch(&format!("BEGIN; {SCHEMA} {MOVES} {MAILS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        1 => db.execute_batch(&format!("BEGIN; {MOVES} {MAILS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
        2 => db.execute_batch(&format!("BEGIN; {MAILS} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?,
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
