use crate::extract::{Extractor, Ocr};
use crate::query::{self, Query};
use crate::rules::{self, Action, File, Item, Manual, PreparedRule, Rule, Targets};
use crate::{check, file_name, fold, glimpse, invoice, is_inside, kind, letter, mail, native, now_ms, parent_dir, preview, scan, store, thumbs};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

pub mod bills;
pub mod binder;
pub mod inbox;
mod facts;
mod filing;
mod suggest;
mod tax;
pub mod types;

/// Gilt in SQL für alles, was nicht aus Apple Mail stammt
const NOT_MAILBOX: &str = "instr(path, '/Library/Mail/') = 0";

use binder::PdfPart;

type Emit = Box<dyn Fn(&str, Value) + Send + Sync>;

/// Alle Dateien mit ihren Zuordnungen, fertig ausgewertet im Speicher.
#[derive(Default)]
struct Snapshot {
    items: Vec<Item>,
    by_id: HashMap<i64, usize>,
    targets: Targets,
    folder_names: HashMap<i64, String>,
    folder_parents: HashMap<i64, Option<i64>>,
}

impl Snapshot {
    fn get(&self, id: i64) -> Result<&Item> {
        self.by_id.get(&id).map(|index| &self.items[*index]).context("Datei ist nicht mehr in der Datenbank")
    }

    fn folder_tree(&self, id: i64) -> HashSet<i64> {
        let mut tree = HashSet::from([id]);
        loop {
            let before = tree.len();
            let more: Vec<i64> = self.folder_parents.iter()
                .filter(|(_, parent)| parent.is_some_and(|p| tree.contains(&p))).map(|(id, _)| *id).collect();
            tree.extend(more);
            if tree.len() == before { return tree; }
        }
    }
}

#[derive(Default)]
struct Status {
    scanning: bool,
    index_left: i64,
    ocr_left: i64,
    offline: Vec<String>,
}

#[derive(Default)]
struct LastResult {
    ids: Vec<i64>,
    expression: Option<String>,
}

/// Vorheriger Stand der Angaben zu den betroffenen Dateien.
struct Undo {
    label: String,
    files: Vec<i64>,
    meta: Vec<Meta>,
    fields: Vec<(i64, i64, String)>,
    relations: Vec<(i64, i64)>,
    tags: Vec<(i64, i64, i64)>,
    folders: Vec<(i64, i64, i64)>,
}

/// Zeile aus file_meta: Datei, dann alle Angaben in der Reihenfolge von META
type Meta = (i64, i64, Option<i64>, Option<i64>, String, Option<String>, i64, Option<String>, Option<String>);
const META: &str = "file, category_manual, category, favorite, note, due, due_done, sender, day";

pub struct Engine {
    pub dir: PathBuf,
    db: Mutex<Connection>,
    snapshot: RwLock<Arc<Snapshot>>,
    last: Mutex<LastResult>,
    undo: Mutex<Vec<Undo>>,
    status: Mutex<Status>,
    scan_lock: Mutex<()>,
    wake: (Mutex<bool>, Condvar),
    stop: AtomicBool,
    /// Gelerntes für Vorschläge, gültig für genau einen Stand
    model: Mutex<Option<(Arc<Snapshot>, Arc<suggest::Model>)>>,
    extractor: Extractor,
    emit: Emit,
    /// Prüfsummen für den Hinweis auf Dubletten in der Ablage, je Pfad, Änderungszeit und Größe
    hashes: Mutex<HashMap<(String, i64, i64), String>>,
    /// Nur für Tests: bricht nach so vielen Dateien ab, als wäre die App mitten im Vorgang abgestürzt.
    pub interrupt: Mutex<Option<usize>>,
}

/// Unterscheidet "nicht angegeben" von "null".
fn given<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Assign {
    ids: Vec<i64>,
    label: String,
    add_tags: Vec<i64>,
    remove_tags: Vec<i64>,
    /// Vorschlag abgelehnt: kommt für diese Datei nicht wieder
    refuse_tags: Vec<i64>,
    add_folders: Vec<i64>,
    remove_folders: Vec<i64>,
    /// Zahl, null (keine) oder "auto" (Regeln entscheiden)
    #[serde(deserialize_with = "given")]
    category: Option<Value>,
    favorite: Option<bool>,
    note: Option<String>,
    #[serde(deserialize_with = "given")]
    due: Option<Value>,
    due_done: Option<bool>,
    /// Name, null (kein Absender) oder "auto"
    #[serde(deserialize_with = "given")]
    sender: Option<Value>,
    /// JJJJ-MM-TT oder null (automatisch)
    #[serde(deserialize_with = "given")]
    day: Option<Value>,
    /// Feld -> Wert, null leert das Feld
    fields: HashMap<i64, Option<String>>,
    link: Vec<i64>,
    unlink: Vec<i64>,
}

fn arg<T: serde::de::DeserializeOwned>(args: &Value, name: &str) -> Result<T> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null)).map_err(|e| anyhow!("Angabe „{name}“ fehlt oder ist ungültig: {e}"))
}

impl Engine {
    pub fn open(dir: &Path, helper: Option<PathBuf>, ocr: Option<Ocr>, emit: Emit) -> Result<Arc<Engine>> {
        std::fs::create_dir_all(dir)?;
        let _ = std::fs::remove_dir_all(dir.join("tmp"));
        // Vorschaubilder bis 0.3.1, teils mit unlesbarem Text im dunklen Design. Sie entstehen neu.
        let _ = std::fs::remove_dir_all(dir.join("vorschau"));
        let db = store::open(&dir.join("doczilla.sqlite"))?;
        let engine = Arc::new(Engine {
            db: Mutex::new(db),
            snapshot: Default::default(),
            last: Default::default(),
            undo: Default::default(),
            status: Default::default(),
            scan_lock: Default::default(),
            wake: Default::default(),
            stop: AtomicBool::new(false),
            model: Default::default(),
            extractor: Extractor { helper, ocr, temp: dir.join("tmp") },
            emit,
            dir: dir.to_path_buf(),
            hashes: Default::default(),
            interrupt: Default::default(),
        });
        engine.recover()?;
        engine.daily_backup();
        engine.refresh()?;
        Ok(engine)
    }

    fn connection(&self) -> Result<Connection> {
        store::open(&self.dir.join("doczilla.sqlite"))
    }

    // MARK: Hintergrundarbeit

    /// Startet Einlesen, Textindex und Dateiüberwachung.
    pub fn start(self: &Arc<Self>) {
        let engine = self.clone();
        std::thread::spawn(move || engine.index_loop());
        let engine = self.clone();
        std::thread::spawn(move || {
            if let Err(error) = engine.scan() { engine.fail(&error); }
            engine.watch_loop();
        });
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.wake_indexer();
    }

    fn fail(&self, error: &anyhow::Error) {
        (self.emit)("error", json!(format!("{error:#}")));
    }

    fn send_status(&self) {
        let status = self.status.lock().unwrap();
        (self.emit)("status", json!({"scanning": status.scanning, "index_left": status.index_left, "ocr_left": status.ocr_left, "offline": status.offline}));
    }

    pub fn setting(&self, key: &str) -> Option<Value> {
        let value: Option<String> = self.db.lock().unwrap().query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0)).optional().ok()?;
        serde_json::from_str(&value?).ok()
    }

    fn wake_indexer(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    fn sources(&self) -> Result<Vec<String>> {
        let db = self.db.lock().unwrap();
        let list = db.prepare("SELECT path FROM sources ORDER BY path")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(list)
    }

    fn watch_loop(self: Arc<Self>) {
        use notify::{RecursiveMode, Watcher};
        let (send, receive) = std::sync::mpsc::channel();
        let Ok(mut watcher) = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Lesezugriffe (auch die eigenen) sind keine Änderung.
            // Apple Mail schreibt ständig in seine Verwaltung. Nur neue oder geänderte Nachrichten zählen.
            let counts = |path: &PathBuf| !path.to_str().is_some_and(kind::in_mailbox) || path.extension().is_some_and(|ext| ext == "emlx");
            if event.is_ok_and(|e| !e.kind.is_access() && (e.paths.is_empty() || e.paths.iter().any(counts))) { let _ = send.send(()); }
        }) else { return };
        let mut watched: HashSet<String> = HashSet::new();
        while !self.stop.load(Ordering::Relaxed) {
            let wanted: HashSet<String> = self.sources().unwrap_or_default().into_iter().collect();
            for path in watched.difference(&wanted) { let _ = watcher.unwatch(Path::new(path)); }
            watched = wanted.into_iter()
                .filter(|path| watched.contains(path) || watcher.watch(Path::new(path), RecursiveMode::Recursive).is_ok()).collect();
            if receive.recv_timeout(Duration::from_secs(5)).is_err() { continue; }
            // Kurz sammeln: Kopiervorgänge melden viele Änderungen hintereinander.
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end && receive.recv_timeout(Duration::from_millis(1200)).is_ok() {}
            if let Err(error) = self.scan() { self.fail(&error); }
        }
    }

    /// Gleicht die Datenbank mit den Speicherorten ab.
    pub fn scan(&self) -> Result<()> {
        let _only_one = self.scan_lock.lock().unwrap();
        self.status.lock().unwrap().scanning = true;
        self.send_status();
        let outcome = self.scan_inner();
        self.status.lock().unwrap().scanning = false;
        self.send_status();
        let changed = outcome?;
        if changed {
            self.refresh()?;
            (self.emit)("changed", Value::Null);
        }
        self.wake_indexer();
        Ok(())
    }

    fn scan_inner(&self) -> Result<bool> {
        let sources = self.sources()?;
        let mut result = scan::scan(&sources);
        let aliases = self.aliases()?;
        result.files.retain(|file| !(aliases.contains(&file.path) && native::is_alias(Path::new(&file.path))));
        struct Known { id: i64, inode: i64, created: i64, size: i64, modified: i64, missing: i64, cloud: bool }
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        let hidden = types::Hidden::load(&tx)?;
        let state_of = |path: &str| if hidden.hides(&kind::ext_of(file_name(path))) { types::HIDDEN } else { 0 };
        let mut known: HashMap<String, Known> = tx.prepare("SELECT path, id, inode, created, size, modified, missing, cloud FROM files")?
            .query_map([], |r| Ok((r.get(0)?, Known { id: r.get(1)?, inode: r.get(2)?, created: r.get(3)?, size: r.get(4)?,
                modified: r.get(5)?, missing: r.get(6)?, cloud: r.get(7)? })))?.collect::<Result<_, _>>()?;
        let (mut added, mut moved, mut updated, mut removed) = (0, 0, 0, 0);
        let mut fresh = Vec::new();
        for file in result.files {
            let state = state_of(&file.path);
            match known.remove(&file.path) {
                None => fresh.push(file),
                Some(k) if k.size != file.size || k.modified != file.modified || k.cloud != file.cloud => {
                    tx.execute("UPDATE files SET size=?2, created=?3, modified=?4, inode=?5, cloud=?6, missing=?7, hash=NULL, indexed=0 WHERE id=?1",
                        params![k.id, file.size, file.created, file.modified, file.inode, file.cloud, state])?;
                    if state == 0 || k.missing != state { updated += 1; }
                }
                Some(k) if k.missing != state || k.inode != file.inode => {
                    tx.execute("UPDATE files SET missing=?4, inode=?2, created=?3 WHERE id=?1", params![k.id, file.inode, file.created, state])?;
                    updated += 1;
                }
                _ => {}
            }
        }
        // Übrig sind Einträge ohne Datei am alten Ort. Gleiche Kennung und Erstellzeit heißt: im Finder verschoben.
        let gone: HashMap<i64, (String, i64)> = known.iter().map(|(path, k)| (k.inode, (path.clone(), k.created))).collect();
        for file in fresh {
            let old = gone.get(&file.inode).filter(|(path, created)| *created == file.created && known.contains_key(path)).map(|(path, _)| path.clone());
            let (ext, state) = (kind::ext_of(file_name(&file.path)), state_of(&file.path));
            if let Some(k) = old.and_then(|path| known.remove(&path)) {
                let same = k.size == file.size && k.modified == file.modified;
                tx.execute("UPDATE files SET path=?2, ext=?3, kind=?4, size=?5, modified=?6, cloud=?7, missing=?9,
                    indexed = CASE WHEN ?8 THEN indexed ELSE 0 END, hash = CASE WHEN ?8 THEN hash END WHERE id=?1",
                    params![k.id, file.path, ext, kind::kind_of(&ext), file.size, file.modified, file.cloud, same, state])?;
                moved += 1;
            } else {
                tx.prepare_cached("INSERT INTO files (path, ext, kind, size, created, modified, inode, cloud, added, missing) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)")?
                    .execute(params![file.path, ext, kind::kind_of(&ext), file.size, file.created, file.modified, file.inode, file.cloud, now_ms(), state])?;
                if state == 0 { added += 1; }
            }
        }
        for (path, k) in known {
            if result.unreadable.iter().any(|dir| is_inside(&path, dir)) { continue; }
            // 1: Datei fehlt, 2: Speicherort wurde aus DocZilla entfernt
            let state = if sources.iter().any(|dir| is_inside(&path, dir)) { 1 } else { 2 };
            // Abgewählte Dateien meldet DocZilla nicht als fehlend.
            let state = if state == 1 && state_of(&path) == types::HIDDEN { types::HIDDEN } else { state };
            if k.missing == state && state != types::HIDDEN { continue; }
            let kept: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM file_meta WHERE file=?1) OR EXISTS (SELECT 1 FROM file_tags WHERE file=?1)
                OR EXISTS (SELECT 1 FROM file_folders WHERE file=?1) OR EXISTS (SELECT 1 FROM invoices WHERE file=?1 AND manual=1)
                OR EXISTS (SELECT 1 FROM file_fields WHERE file=?1) OR EXISTS (SELECT 1 FROM relations WHERE a=?1 OR b=?1)", [k.id], |r| r.get(0))?;
            if kept { tx.execute("UPDATE files SET missing=?2 WHERE id=?1", (k.id, state))?; } else { tx.execute("DELETE FROM files WHERE id=?1", [k.id])?; }
            if k.missing != types::HIDDEN { removed += 1; }
        }
        let changed = added + moved + updated + removed > 0;
        if changed {
            let parts: Vec<String> = [(added, "neu"), (updated, "geändert"), (moved, "am neuen Ort wiedererkannt"), (removed, "nicht mehr vorhanden")]
                .iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
            store::log(&tx, &format!("Eingelesen: {}", parts.join(", ")))?;
        }
        tx.commit()?;
        let mut status = self.status.lock().unwrap();
        let news = status.offline != result.unreadable;
        status.offline = result.unreadable;
        Ok(changed || news)
    }

    fn index_loop(self: Arc<Self>) {
        let mut last_refresh = Instant::now();
        while !self.stop.load(Ordering::Relaxed) {
            match self.index_batch() {
                Ok(0) => {
                    let mut wake = self.wake.0.lock().unwrap();
                    while !*wake { wake = self.wake.1.wait(wake).unwrap(); }
                    *wake = false;
                }
                Ok(_) => {
                    let done = { let status = self.status.lock().unwrap(); status.index_left == 0 && status.ocr_left == 0 };
                    if done || last_refresh.elapsed() > Duration::from_secs(6) {
                        if let Err(error) = self.refresh() { self.fail(&error); }
                        (self.emit)("changed", Value::Null);
                        last_refresh = Instant::now();
                    }
                }
                Err(error) => {
                    self.fail(&error);
                    std::thread::sleep(Duration::from_secs(10));
                }
            }
        }
    }

    /// Erfasst den Text der nächsten Dateien. Dateien, die nur in iCloud liegen, bleiben unangetastet.
    pub fn index_batch(&self) -> Result<usize> {
        let mut db = self.connection()?;
        let ocr = self.ocr_enabled(&db);
        let todo: Vec<(i64, String, String)> = db.prepare("SELECT id, path, ext FROM files WHERE indexed=0 AND missing=0 AND cloud=0 ORDER BY ext='emlx', modified DESC LIMIT 24")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        if todo.is_empty() {
            let read = self.read_bills(&mut db)?;
            if read > 0 { return Ok(read); }
        }
        if todo.is_empty() { return if ocr { self.ocr_next(&db) } else { Ok(0) }; }
        let queue = Mutex::new(todo.iter());
        let results = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| loop {
                    let next = queue.lock().unwrap().next();
                    let Some((id, path, ext)) = next else { break };
                    let extracted = self.extractor.file(Path::new(path), ext);
                    results.lock().unwrap().push((*id, extracted));
                });
            }
        });
        let results = results.into_inner().unwrap();
        let tx = db.transaction()?;
        let known = bills::known_senders(&tx)?;
        for (id, extracted) in &results {
            // Inzwischen verschoben: Der Leseversuch am alten Ort sagt nichts, die Datei kommt gleich wieder dran.
            let read_from = todo.iter().find(|(file, _, _)| file == id).map(|(_, path, _)| path);
            let current: Option<String> = tx.query_row("SELECT path FROM files WHERE id=?1", [id], |r| r.get(0)).optional()?;
            if extracted.failed && current.is_some() && current.as_ref() != read_from { continue; }
            tx.execute("DELETE FROM fts WHERE rowid=?1", [id])?;
            let mailbox = current.as_deref().is_some_and(kind::in_mailbox);
            let parts: Vec<&mail::Attachment> = extracted.attachments.iter().filter(|part| !part.inline && !(mailbox && is_decoration(part))).collect();
            let billed = match (&extracted.text, &current) {
                (Some(text), Some(path)) => bills::note(&tx, *id, path, extracted.title.as_deref(), text, &known)?,
                _ => { if !extracted.failed { bills::forget(&tx, *id)?; } false }
            };
            // Nachrichten ohne Anhang und ohne Rechnung erscheinen nirgends, ihr Text braucht keinen Platz.
            let unused = mailbox && parts.is_empty() && !billed && !extracted.failed;
            if unused { exec(&tx, "DELETE FROM letters WHERE file=?1", *id)?; }
            let state = match extracted.text.as_ref().filter(|_| !unused) {
                Some(text) => { tx.execute("INSERT INTO fts (rowid, body) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1)", (id, text))?; 1 }
                None if extracted.failed => 3,
                None => 2,
            };
            let state = if ocr && extracted.scans && !unused { 4 } else { state };
            tx.execute("DELETE FROM attachments WHERE file=?1", [id])?;
            for part in parts {
                tx.execute("INSERT INTO attachments (file, idx, name, size) SELECT ?1,?2,?3,?4 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1)",
                    params![id, part.index as i64, part.name, part.size as i64])?;
            }
            tx.execute("UPDATE files SET indexed=?2, title=?3, dated=?4, billed=1 WHERE id=?1", params![id, state, extracted.title, extracted.dated])?;
        }
        let left = tx.query_row("SELECT count(*) FROM files WHERE indexed=0 AND missing=0 AND cloud=0", [], |r| r.get(0))?;
        tx.commit()?;
        let ocr_left = db.query_row("SELECT count(*) FROM files WHERE indexed=4 AND missing=0 AND cloud=0", [], |r| r.get(0))?;
        {
            let mut status = self.status.lock().unwrap();
            status.index_left = left;
            status.ocr_left = ocr_left;
        }
        self.send_status();
        Ok(results.len())
    }

    /// Schaltet die Warteschlange der Texterkennung um: beim Einschalten kommen alle Bilder und
    /// PDFs ohne Text hinein, beim Ausschalten wird sie geleert.
    fn ocr_requeue(&self, on: bool) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        if on {
            let files: Vec<(i64, String, String)> = tx.prepare("SELECT id, ext, ext FROM files WHERE indexed=2
                UNION ALL SELECT f.id, f.ext, a.name FROM files f JOIN attachments a ON a.file=f.id WHERE f.indexed=1")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            for (id, ext, part) in files {
                if self.extractor.wants_ocr(&ext) {
                    tx.execute("UPDATE files SET indexed=4 WHERE id=?1", [id])?;
                } else if self.extractor.wants_ocr(&crate::kind::ext_of(&part)) {
                    // E-Mail mit PDF oder Bild: neu lesen, dabei zeigt sich, ob der Anhang ein Scan ist
                    tx.execute("UPDATE files SET indexed=0 WHERE id=?1", [id])?;
                }
            }
        } else {
            tx.execute("UPDATE files SET indexed=CASE WHEN id IN (SELECT rowid FROM fts) THEN 1 ELSE 2 END WHERE indexed=4", [])?;
        }
        let left = tx.query_row("SELECT count(*) FROM files WHERE indexed=4 AND missing=0 AND cloud=0", [], |r| r.get(0))?;
        tx.commit()?;
        drop(db);
        self.status.lock().unwrap().ocr_left = left;
        self.send_status();
        Ok(())
    }

    fn ocr_enabled(&self, db: &Connection) -> bool {
        let setting: Option<String> = db.query_row("SELECT value FROM settings WHERE key='ocr'", [], |r| r.get(0)).optional().unwrap_or(None);
        self.extractor.ocr.is_some() && setting.as_deref() != Some("false")
    }

    /// Erkennt den Text einer Datei. Kommt erst dran, wenn alle anderen Texte erfasst sind.
    fn ocr_next(&self, db: &Connection) -> Result<usize> {
        let next: Option<(i64, String, String, i64)> = db.query_row("SELECT id, path, ext, modified FROM files WHERE indexed=4 AND missing=0 AND cloud=0 ORDER BY kind='pdf' DESC, modified DESC LIMIT 1",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        let Some((id, path, ext, modified)) = next else { return Ok(0) };
        let text = self.extractor.recognize(Path::new(&path), &ext);
        // Bei E-Mails steht der Nachrichtentext schon im Suchindex, der erkannte Text kommt dazu.
        let known: Option<String> = db.query_row("SELECT body FROM fts WHERE rowid=?1", [id], |r| r.get(0)).optional()?;
        let state = if text.is_some() || known.is_some() { 1 } else { 2 };
        // Hat sich die Datei inzwischen geändert, wird sie ohnehin neu erfasst.
        let current = db.execute("UPDATE files SET indexed=?2, billed=0 WHERE id=?1 AND modified=?3 AND indexed=4", params![id, state, modified])? > 0;
        if let (true, Some(text)) = (current, text) {
            let body = known.map_or(text.clone(), |known| format!("{known}\n{text}"));
            db.execute("DELETE FROM fts WHERE rowid=?1", [id])?;
            db.execute("INSERT INTO fts (rowid, body) VALUES (?1, ?2)", (id, body))?;
        }
        self.status.lock().unwrap().ocr_left = db.query_row("SELECT count(*) FROM files WHERE indexed=4 AND missing=0 AND cloud=0", [], |r| r.get(0))?;
        self.send_status();
        Ok(1)
    }

    fn daily_backup(&self) {
        let dir = self.dir.join("sicherungen");
        let file = dir.join(format!("{}.sqlite", chrono::Local::now().format("%Y-%m-%d")));
        if file.exists() || self.snapshot_db(&file).is_err() { return; }
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "sqlite")).collect();
        old.sort();
        for path in old.iter().rev().skip(14) { let _ = std::fs::remove_file(path); }
    }

    pub fn snapshot_db(&self, target: &Path) -> Result<()> {
        if let Some(dir) = target.parent() { std::fs::create_dir_all(dir)?; }
        self.db.lock().unwrap().execute("VACUUM INTO ?1", [target.to_str().context("Ungültiger Pfad")?])?;
        Ok(())
    }

    // MARK: Auswertung

    /// Baut den Stand im Speicher neu auf und wendet alle Regeln an.
    pub fn refresh(&self) -> Result<()> {
        let db = self.db.lock().unwrap();
        let mut shot = Snapshot::default();
        let names = |table: &str| -> Result<HashMap<i64, String>> {
            Ok(db.prepare(&format!("SELECT id, name FROM {table}"))?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        };
        shot.targets.tags = names("tags")?;
        shot.targets.categories = names("categories")?;
        shot.folder_names = names("folders")?;
        shot.targets.fields = facts::fields(&db)?;
        shot.targets.folders = shot.folder_names.keys().copied().collect();
        shot.folder_parents = db.prepare("SELECT id, parent FROM folders")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;

        let mut manual: HashMap<i64, Manual> = HashMap::new();
        let mut rows = db.prepare(&format!("SELECT {META} FROM file_meta"))?;
        let mut rows = rows.query([])?;
        while let Some(r) = rows.next()? {
            manual.insert(r.get(0)?, Manual { category_manual: r.get(1)?, category: r.get(2)?, favorite: r.get(3)?, note: r.get(4)?,
                due: r.get(5)?, due_done: r.get(6)?, sender: r.get(7)?, day: r.get(8)?, ..Default::default() });
        }
        for (table, is_tag) in [("file_tags", true), ("file_folders", false)] {
            let mut rows = db.prepare(&format!("SELECT file, target, state FROM {table}"))?;
            let mut rows = rows.query([])?;
            while let Some(r) = rows.next()? {
                let entry = manual.entry(r.get(0)?).or_default();
                if is_tag { &mut entry.tags } else { &mut entry.folders }.push((r.get(1)?, r.get(2)?));
            }
        }
        let rules = load_rules(&db)?;
        let search = |text: &str| content_hits(&db, text);
        let prepared: Vec<PreparedRule> = rules.iter().filter(|r| r.enabled).map(|r| PreparedRule::new(r, &search, &shot.targets.fields)).collect();
        let now = now_ms();
        let (mut invoices, mut letters, mut values, mut relations) = (bills::load(&db)?, facts::letters(&db)?, facts::values(&db)?, facts::relations(&db)?);
        let mut files = db.prepare(&format!("SELECT f.id, path, ext, kind, f.size, created, modified, cloud, missing, count(a.id), title, dated
            FROM files f LEFT JOIN attachments a ON a.file = f.id WHERE missing < 2 GROUP BY f.id HAVING count(a.id) > 0 OR {NOT_MAILBOX}
                OR f.id IN (SELECT file FROM invoices WHERE coalesce(cents, number, sender) IS NOT NULL)"))?;
        let mut files = files.query([])?;
        while let Some(r) = files.next()? {
            let path: String = r.get(1)?;
            let mailbox = kind::in_mailbox(&path);
            let subject = r.get::<_, Option<String>>(10)?.filter(|title| mailbox && !title.trim().is_empty());
            let name = subject.map_or_else(|| file_name(&path).to_string(), |title| title.split_whitespace().collect::<Vec<_>>().join(" "));
            let id: i64 = r.get(0)?;
            let dated: Option<i64> = r.get(11)?;
            let mut file = File { id, invoice: invoices.remove(&id), fields: values.remove(&id).unwrap_or_default(), fold_name: fold(&name), name, fold_dir: fold(parent_dir(&path)),
                path, ext: r.get(2)?, kind: r.get(3)?, size: r.get(4)?, created: r.get(5)?, modified: dated.filter(|_| mailbox).map_or_else(|| r.get(6), Ok)?,
                cloud: r.get(7)?, missing: r.get::<_, i64>(8)? != 0, attachments: r.get(9)?, mailbox, ..Default::default() };
            facts::settle(&mut file, manual.get(&id), letters.remove(&id).unwrap_or_default(), dated);
            shot.by_id.insert(id, shot.items.len());
            let mut item = rules::evaluate(file, manual.get(&id), &prepared, &shot.targets, now);
            item.linked = relations.remove(&id).unwrap_or_default();
            shot.items.push(item);
        }
        drop(files);
        // Verknüpfungen zu Dateien, die gerade nicht sichtbar sind, ruhen.
        let Snapshot { items, by_id, .. } = &mut shot;
        for item in items.iter_mut() { item.linked.retain(|id| by_id.contains_key(id)); }
        filing::mark(&db, &mut shot)?;
        *self.snapshot.write().unwrap() = Arc::new(shot);
        Ok(())
    }

    fn shot(&self) -> Arc<Snapshot> { self.snapshot.read().unwrap().clone() }

    /// Ändert die Datenbank, wertet neu aus und meldet die Änderung.
    fn change<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let value = {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction()?;
            let value = work(&tx)?;
            tx.commit()?;
            value
        };
        self.refresh()?;
        (self.emit)("changed", Value::Null);
        Ok(value)
    }

    // MARK: Befehle der Oberfläche

    pub fn call(&self, command: &str, args: &Value) -> Result<Value> {
        let id = || arg::<i64>(args, "id");
        Ok(match command {
            "state" => self.state()?,
            "query" => self.query(arg(args, "query")?, arg(args, "limit")?)?,
            // Nebenabfrage, die die angezeigte Liste nicht verändert
            "lookup" => self.lookup(arg(args, "query")?, arg(args, "limit")?)?,
            "rows" => self.rows(arg(args, "offset")?, arg(args, "limit")?)?,
            "ids" => json!(self.last.lock().unwrap().ids),
            "item" => self.item(id()?)?,
            "assign" => { self.assign(serde_json::from_value(args.clone())?)?; Value::Null }
            "undo" => self.undo()?,
            "glimpse" => self.glimpse(id()?)?,
            "preview" => self.preview(id()?, arg(args, "attachment")?)?,
            "attachments" => self.attachments(&arg::<String>(args, "text")?)?,

            "tag_save" => self.save_label("tags", args)?,
            "category_save" => self.save_label("categories", args)?,
            "tag_delete" => { let id = id()?; self.change(|db| { drop_target(db, "tag", &[id])?; exec(db, "DELETE FROM tags WHERE id=?1", id) })?; Value::Null }
            "category_delete" => {
                let id = id()?;
                self.change(|db| {
                    drop_target(db, "category", &[id])?;
                    exec(db, "UPDATE file_meta SET category_manual=0 WHERE category=?1", id)?;
                    exec(db, "DELETE FROM categories WHERE id=?1", id)
                })?;
                Value::Null
            }
            "folder_save" => self.save_folder(arg(args, "id")?, &arg::<String>(args, "name")?, arg(args, "parent")?)?,
            "folder_delete" => {
                let tree: Vec<i64> = self.shot().folder_tree(id()?).into_iter().collect();
                self.change(|db| { drop_target(db, "folder", &tree)?; for id in &tree { exec(db, "DELETE FROM folders WHERE id=?1", *id)?; } Ok(()) })?;
                Value::Null
            }

            "rule_save" => {
                let mut rule: Rule = arg(args, "rule")?;
                if rule.name.trim().is_empty() { bail!("Die Regel braucht einen Namen."); }
                self.change(|db| {
                    if rule.id == 0 {
                        db.execute("INSERT INTO rules (position, body) SELECT coalesce(max(position), 0) + 1, '' FROM rules", [])?;
                        rule.id = db.last_insert_rowid();
                    }
                    db.execute("UPDATE rules SET body=?2 WHERE id=?1", (rule.id, serde_json::to_string(&rule)?))?;
                    Ok(())
                })?;
                json!(rule.id)
            }
            "rule_delete" => { let id = id()?; self.change(|db| exec(db, "DELETE FROM rules WHERE id=?1", id))?; Value::Null }
            "rule_order" => {
                let ids: Vec<i64> = arg(args, "ids")?;
                self.change(|db| { for (position, id) in ids.iter().enumerate() { db.execute("UPDATE rules SET position=?2 WHERE id=?1", (id, position as i64))?; } Ok(()) })?;
                Value::Null
            }
            "rule_preview" => self.rule_preview(arg(args, "rule")?)?,

            "search_save" => {
                let (name, query): (String, Query) = (arg(args, "name")?, arg(args, "query")?);
                self.change(|db| { db.execute("INSERT INTO searches (name, body) VALUES (?1, ?2)", (name.trim(), serde_json::to_string(&query)?))?; Ok(()) })?;
                Value::Null
            }
            "search_delete" => { let id = id()?; self.change(|db| exec(db, "DELETE FROM searches WHERE id=?1", id))?; Value::Null }

            "source_add" => { self.add_source(&arg::<String>(args, "path")?)?; Value::Null }
            "source_remove" => {
                let id = id()?;
                self.guard_archive(id)?;
                self.change(|db| exec(db, "DELETE FROM sources WHERE id=?1", id))?;
                self.scan()?;
                Value::Null
            }
            "filing_setup" => self.filing_setup(&arg::<String>(args, "path")?)?,
            "filing_off" => self.filing_off()?,
            "filing_plan" => json!(self.filing_plan(&arg::<Vec<filing::Entry>>(args, "entries")?)?),
            "filing_run" => json!(self.filing_run(arg(args, "entries")?)?),
            "filing_return" => json!(self.filing_return(arg(args, "moves")?)?),
            "filing_entries" => self.filing_entries(&arg::<Vec<i64>>(args, "ids")?)?,
            "filing_refuse" => {
                let (ids, on): (Vec<i64>, bool) = (arg(args, "ids")?, arg(args, "on")?);
                self.change(|db| {
                    for id in &ids { exec(db, if on { "INSERT OR IGNORE INTO refused SELECT id FROM files WHERE id=?1" } else { "DELETE FROM refused WHERE file=?1" }, *id)?; }
                    Ok(())
                })?;
                Value::Null
            }
            "invoice_save" => { self.invoice_save(id()?, arg(args, "invoice")?)?; Value::Null }
            "invoice_reset" => { self.invoice_reset(id()?)?; Value::Null }
            "reminders" => json!(self.reminders()),
            "filing_history" => self.filing_history()?,
            "mail_connect" => self.mail_connect()?,
            "suggest" => self.suggest(id()?)?,
            "similar" => self.alike(id()?)?,
            "facets" => self.facets(),
            "field_save" => self.field_save(arg(args, "id")?, &arg::<String>(args, "name")?, &arg::<String>(args, "kind")?)?,
            "field_delete" => { let id = id()?; self.change(|db| exec(db, "DELETE FROM fields WHERE id=?1", id))?; Value::Null }
            "pdf_info" => self.pdf_info(&arg::<Vec<PdfPart>>(args, "sources")?)?,
            "suggest_all" => self.suggest_all()?,
            "tax_plan" => self.tax_plan(arg(args, "year")?, arg(args, "categories")?, arg(args, "tags")?, args["invoices"].as_bool().unwrap_or(false))?,
            "scan" => { self.scan()?; Value::Null }
            "duplicates" => self.find_duplicates()?,
            "validate" => self.validate(arg(args, "deep")?)?,
            "repair" => { self.repair(&arg::<String>(args, "code")?, arg(args, "ids")?)?; Value::Null }
            "backup" => { self.snapshot_db(Path::new(&arg::<String>(args, "path")?))?; Value::Null }
            "export" => self.export(Path::new(&arg::<String>(args, "path")?))?,
            "log" => {
                let db = self.db.lock().unwrap();
                let list: Vec<Value> = db.prepare("SELECT at, text FROM log ORDER BY id DESC LIMIT 300")?
                    .query_map([], |r| Ok(json!({"at": r.get::<_, i64>(0)?, "text": r.get::<_, String>(1)?})))?.collect::<Result<_, _>>()?;
                json!(list)
            }
            "types" => self.types()?,
            "type_set" => { self.type_set(arg(args, "kind")?, arg(args, "ext")?, arg(args, "on")?)?; Value::Null }
            "setting" => {
                let (key, value): (String, Value) = (arg(args, "key")?, arg(args, "value")?);
                self.db.lock().unwrap().execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value=?2", (&key, value.to_string()))?;
                if key == "ocr" {
                    self.ocr_requeue(value != Value::Bool(false))?;
                    self.wake_indexer();
                }
                (self.emit)("changed", Value::Null);
                Value::Null
            }
            other => bail!("Unbekannter Befehl {other}"),
        })
    }

    fn state(&self) -> Result<Value> {
        let shot = self.shot();
        let db = self.db.lock().unwrap();
        let list = |sql: &str, row: &dyn Fn(&rusqlite::Row) -> rusqlite::Result<Value>| -> Result<Vec<Value>> {
            Ok(db.prepare(sql)?.query_map([], |r| row(r))?.collect::<Result<_, _>>()?)
        };
        let sources: Vec<(i64, String)> = db.prepare("SELECT id, path FROM sources ORDER BY path")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let (mut categories, mut tags, mut folders, mut rules, mut source_counts) =
            (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let (mut favorites, mut unsorted, mut recent, mut missing, mut due, mut parts) = (0, 0, 0, 0, 0, 0);
        let mut kinds: BTreeMap<&str, i64> = BTreeMap::new();
        let now = now_ms();
        let (mut all, mut mails, mut bills, mut proposals) = (0, 0, 0, 0);
        for item in &shot.items {
            let file = !item.file.mailbox as i64;
            all += file;
            mails += 1 - file;
            bills += item.file.invoice.is_some() as i64;
            proposals += item.propose as i64;
            favorites += item.favorite as i64;
            unsorted += item.unsorted() as i64 * file;
            recent += (now - item.file.modified <= 30 * 86_400_000) as i64 * file;
            missing += item.file.missing as i64;
            due += (item.due.is_some() && !item.due_done) as i64;
            parts += item.file.attachments;
            *kinds.entry(&item.file.kind).or_default() += 1;
            if let Some(id) = item.category { *categories.entry(id).or_insert(0) += 1; }
            for id in &item.tags { *tags.entry(*id).or_insert(0) += 1; }
            for id in &item.rules { *rules.entry(*id).or_insert(0) += 1; }
            for (id, dir) in &sources { if is_inside(&item.file.path, dir) { *source_counts.entry(*id).or_insert(0) += 1; } }
            // Eine Datei zählt für ihren Ordner und jeden übergeordneten genau einmal.
            let mut chain = HashSet::new();
            for id in &item.folders {
                let mut current = Some(*id);
                while let Some(id) = current { if !chain.insert(id) { break; } current = shot.folder_parents.get(&id).copied().flatten(); }
            }
            for id in chain { *folders.entry(id).or_insert(0) += 1; }
        }
        let count = |map: &HashMap<i64, i32>, id: i64| map.get(&id).copied().unwrap_or(0);
        let mut settings = Map::new();
        for entry in list("SELECT key, value FROM settings", &|r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?])))? {
            settings.insert(entry[0].as_str().unwrap_or("").into(), serde_json::from_str(entry[1].as_str().unwrap_or("null")).unwrap_or(Value::Null));
        }
        let status = self.status.lock().unwrap();
        Ok(json!({
            "counts": {"invoices": bills, "filing": proposals, "all": all, "mail": mails, "favorites": favorites, "unsorted": unsorted, "recent": recent, "missing": missing, "due": due, "attachments": parts},
            "kinds": kinds,
            "categories": list("SELECT id, name, color FROM categories ORDER BY name COLLATE NOCASE", &|r| { let id = r.get(0)?;
                Ok(json!({"id": id, "name": r.get::<_, String>(1)?, "color": r.get::<_, String>(2)?, "count": count(&categories, id)})) })?,
            "tags": list("SELECT id, name, color FROM tags ORDER BY name COLLATE NOCASE", &|r| { let id = r.get(0)?;
                Ok(json!({"id": id, "name": r.get::<_, String>(1)?, "color": r.get::<_, String>(2)?, "count": count(&tags, id)})) })?,
            "folders": list("SELECT id, name, parent FROM folders ORDER BY name COLLATE NOCASE", &|r| { let id = r.get(0)?;
                Ok(json!({"id": id, "name": r.get::<_, String>(1)?, "parent": r.get::<_, Option<i64>>(2)?, "count": count(&folders, id)})) })?,
            "fields": list("SELECT id, name, kind, (SELECT count(*) FROM file_fields WHERE target=fields.id) FROM fields ORDER BY name COLLATE NOCASE", &|r| Ok(json!({"id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?, "count": r.get::<_, i64>(3)?})))?,
            "rules": load_rules(&db)?.into_iter().map(|rule| { let n = count(&rules, rule.id); let mut v = json!(rule); v["count"] = json!(n); v }).collect::<Vec<_>>(),
            "searches": list("SELECT id, name, body FROM searches ORDER BY name COLLATE NOCASE", &|r| Ok(json!({"id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?, "query": serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(Value::Null)})))?,
            "sources": sources.iter().map(|(id, path)| json!({"id": id, "path": path, "name": if kind::in_mailbox(path) { "Apple Mail" } else { file_name(path) }, "mailbox": kind::in_mailbox(path), "count": count(&source_counts, *id),
                "offline": status.offline.contains(path)})).collect::<Vec<_>>(),
            "settings": settings,
            "status": {"scanning": status.scanning, "index_left": status.index_left, "ocr_left": status.ocr_left, "offline": status.offline},
            "undo": self.undo.lock().unwrap().last().map(|u| u.label.clone()),
            "archive": archive_of(&db)?,
            "archive_default": std::env::var("HOME").map(|home| format!("{home}/DocZilla-Ablage")).unwrap_or_default(),
            "ocr_available": self.extractor.ocr.is_some(),
            "data_dir": self.dir,
        }))
    }

    fn search(&self, shot: &Snapshot, query: &Query) -> Result<(Vec<usize>, Option<String>)> {
        let terms = query::parse_with(&query.text, &shot.targets.fields);
        let expression = query::fts_expression(&terms.words).filter(|_| terms.words.iter().all(|w| w.chars().count() > 1));
        let (mut content_hits, mut duplicates, mut source) = (HashSet::new(), HashMap::new(), None);
        {
            let db = self.db.lock().unwrap();
            if let Some(expression) = &expression {
                content_hits = db.prepare("SELECT rowid FROM fts WHERE fts MATCH ?1")?.query_map([expression], |r| r.get(0))?.collect::<Result<_, _>>()?;
            }
            if query.scope == "duplicates" {
                duplicates = db.prepare(&format!("SELECT id, hash FROM files WHERE missing=0 AND size > 0 AND {NOT_MAILBOX} AND hash IN
                    (SELECT hash FROM files WHERE hash IS NOT NULL AND missing=0 AND size > 0 AND {NOT_MAILBOX} GROUP BY hash HAVING count(*) > 1)"))?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            }
            if query.scope == "source" {
                source = db.query_row("SELECT path FROM sources WHERE id=?1", [query.id], |r| r.get(0)).optional()?;
            }
        }
        let context = query::Context {
            now: now_ms(), categories: &shot.targets.categories, tags: &shot.targets.tags, folder_names: &shot.folder_names, fields: &shot.targets.fields,
            folder_tree: query.id.filter(|_| query.scope == "folder").map(|id| shot.folder_tree(id)).unwrap_or_default(),
            source, content_hits, duplicates,
        };
        Ok((query::run(&shot.items, query, &terms, &context), expression))
    }

    fn query(&self, query: Query, limit: usize) -> Result<Value> {
        let shot = self.shot();
        let (hits, expression) = self.search(&shot, &query)?;
        let bytes: i64 = hits.iter().map(|i| shot.items[*i].file.size).sum();
        *self.last.lock().unwrap() = LastResult { ids: hits.iter().map(|i| shot.items[*i].file.id).collect(), expression };
        let rows = self.rows(0, limit)?;
        // Summe je Währung, damit sich Beträge nicht vermischen
        let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
        for bill in hits.iter().filter_map(|i| shot.items[*i].file.invoice.as_ref()) {
            if let Some(cents) = bill.cents { *sums.entry(bill.currency.as_deref().unwrap_or("")).or_default() += cents; }
        }
        Ok(json!({"total": hits.len(), "bytes": bytes, "rows": rows, "sums": sums}))
    }

    fn lookup(&self, query: Query, limit: usize) -> Result<Value> {
        let shot = self.shot();
        let (hits, _) = self.search(&shot, &query)?;
        Ok(json!(hits.iter().take(limit).map(|i| summary(&shot.items[*i])).collect::<Vec<_>>()))
    }

    fn rows(&self, offset: usize, limit: usize) -> Result<Value> {
        let shot = self.shot();
        let last = self.last.lock().unwrap();
        let db = self.db.lock().unwrap();
        let mut snippet = db.prepare_cached("SELECT snippet(fts, 0, char(1), char(2), '…', 14) FROM fts WHERE fts MATCH ?1 AND rowid = ?2")?;
        let rows: Vec<Value> = last.ids.iter().skip(offset).take(limit.min(500)).filter_map(|id| shot.get(*id).ok()).map(|item| {
            let mut row = summary(item);
            if let Some(expression) = &last.expression {
                if let Ok(text) = snippet.query_row(params![expression, item.file.id], |r| r.get::<_, String>(0)) {
                    row["snippet"] = json!(text.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            row
        }).collect();
        Ok(json!(rows))
    }

    fn item(&self, id: i64) -> Result<Value> {
        let shot = self.shot();
        let item = shot.get(id)?;
        let db = self.db.lock().unwrap();
        let mut value = summary(item);
        value["note"] = json!(item.note);
        value["created"] = json!(item.file.created);
        value["rule_tags"] = json!(item.rule_tags);
        value["rule_folders"] = json!(item.rule_folders);
        value["category_by_rule"] = json!(item.category_by_rule);
        value["rules"] = json!(item.rules);
        value["category_manual"] = json!(db.query_row("SELECT category_manual FROM file_meta WHERE file=?1", [id], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(false));
        value["attachments"] = json!(db.prepare("SELECT idx, name, size FROM attachments WHERE file=?1 ORDER BY idx")?
            .query_map([id], |r| Ok(json!({"index": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "size": r.get::<_, i64>(2)?})))?
            .collect::<Result<Vec<_>, _>>()?);
        value["day_from"] = json!(item.file.day_from);
        value["sender_from"] = json!(item.file.sender_from);
        value["linked"] = json!(item.linked.iter().filter_map(|id| shot.get(*id).ok()).map(|other| json!({"id": other.file.id, "name": other.file.name, "kind": other.file.kind,
            "category": other.category, "day": other.file.shown_day(), "missing": other.file.missing})).collect::<Vec<_>>());
        value["misfit"] = json!(item.misfit);
        value["invoice_manual"] = json!(db.query_row("SELECT manual FROM invoices WHERE file=?1", [id], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(false));
        let mail: Option<i64> = db.query_row("SELECT mail FROM links WHERE file=?1", [id], |r| r.get(0)).optional()?;
        value["from_mail"] = json!(mail.and_then(|mail| shot.get(mail).ok()).map(|mail| json!({"id": mail.file.id, "name": mail.file.name})));
        value["text_state"] = json!(db.query_row("SELECT indexed FROM files WHERE id=?1", [id], |r| r.get::<_, i64>(0))?);
        Ok(value)
    }

    pub fn path_of(&self, id: i64) -> Result<PathBuf> {
        Ok(PathBuf::from(&self.shot().get(id)?.file.path))
    }

    fn assign(&self, change: Assign) -> Result<()> {
        if change.ids.is_empty() { return Ok(()); }
        let label = if change.label.is_empty() { "Zuordnung".to_string() } else { change.label.clone() };
        let shot = self.shot();
        // Ein neu eingetragener Absender hilft beim Erkennen weiterer Dokumente.
        let learn = change.sender.as_ref().and_then(Value::as_str).is_some_and(|name| name != "auto" && !name.trim().is_empty());
        if let Some(day) = change.day.as_ref().and_then(Value::as_str) { if chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_err() { bail!("Dieses Datum gibt es nicht."); } }
        let fields: Vec<(i64, Option<String>)> = change.fields.iter().map(|(id, value)| {
            let field = shot.targets.fields.get(id).context("Dieses Feld gibt es nicht mehr.")?;
            Ok((*id, value.as_deref().map(|value| facts::clean(field, value)).transpose()?.flatten()))
        }).collect::<Result<_>>()?;
        let undo = self.change(|db| {
            let undo = remember(db, label.clone(), &change.ids)?;
            for id in &change.ids {
                let item = shot.get(*id)?;
                for (table, add, remove, by_rule) in [("file_tags", &change.add_tags, &change.remove_tags, &item.rule_tags),
                    ("file_folders", &change.add_folders, &change.remove_folders, &item.rule_folders)] {
                    for target in add {
                        db.execute(&format!("INSERT INTO {table} VALUES (?1,?2,1) ON CONFLICT DO UPDATE SET state=1"), (id, target))?;
                    }
                    for target in remove {
                        // Kommt die Zuordnung aus einer Regel, gilt für diese Datei eine Ausnahme.
                        if by_rule.contains(target) {
                            db.execute(&format!("INSERT INTO {table} VALUES (?1,?2,-1) ON CONFLICT DO UPDATE SET state=-1"), (id, target))?;
                        } else {
                            db.execute(&format!("DELETE FROM {table} WHERE file=?1 AND target=?2"), (id, target))?;
                        }
                    }
                }
                for target in &change.refuse_tags {
                    db.execute("INSERT INTO file_tags VALUES (?1,?2,-1) ON CONFLICT DO UPDATE SET state=-1", (id, target))?;
                }
                let set = |column: &str, value: &dyn rusqlite::ToSql| -> Result<()> {
                    db.execute("INSERT OR IGNORE INTO file_meta (file) VALUES (?1)", [id])?;
                    db.execute(&format!("UPDATE file_meta SET {column}=?2 WHERE file=?1"), params![id, value])?;
                    Ok(())
                };
                if let Some(category) = &change.category {
                    set("category_manual", &(category != "auto"))?;
                    set("category", &category.as_i64())?;
                }
                if let Some(favorite) = change.favorite { set("favorite", &favorite)?; }
                if let Some(note) = &change.note { set("note", note)?; }
                if let Some(due) = &change.due { set("due", &due.as_str())?; set("due_done", &false)?; }
                if let Some(done) = change.due_done { set("due_done", &done)?; }
                match &change.sender {
                    Some(name) if name == "auto" => set("sender", &None::<String>)?,
                    Some(name) => set("sender", &name.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))?,
                    None => {}
                }
                if let Some(day) = &change.day { set("day", &day.as_str())?; }
                for (field, value) in &fields {
                    match value {
                        Some(value) => db.execute("INSERT INTO file_fields VALUES (?1,?2,?3) ON CONFLICT DO UPDATE SET value=?3", (id, field, value))?,
                        None => db.execute("DELETE FROM file_fields WHERE file=?1 AND target=?2", (id, field))?,
                    };
                }
                for (others, on) in [(&change.link, true), (&change.unlink, false)] { for other in others { facts::relate(db, *id, *other, on)?; } }
                db.execute("DELETE FROM file_meta WHERE file=?1 AND category_manual=0 AND favorite IS NULL AND note='' AND due IS NULL AND sender IS NULL AND day IS NULL", [id])?;
            }
            if learn { bills::review(db)?; }
            store::log(db, &format!("{label}: {}", if change.ids.len() == 1 { shot.get(change.ids[0])?.file.name.clone() } else { format!("{} Dateien", change.ids.len()) }))?;
            Ok(undo)
        })?;
        if learn { self.wake_indexer(); }
        let mut stack = self.undo.lock().unwrap();
        stack.push(undo);
        if stack.len() > 50 { stack.remove(0); }
        Ok(())
    }

    fn undo(&self) -> Result<Value> {
        let Some(undo) = self.undo.lock().unwrap().pop() else { return Ok(Value::Null) };
        self.change(|db| {
            for id in &undo.files {
                for table in ["file_meta", "file_tags", "file_folders", "file_fields"] { exec(db, &format!("DELETE FROM {table} WHERE file=?1"), *id)?; }
                exec(db, "DELETE FROM relations WHERE a=?1 OR b=?1", *id)?;
            }
            // OR IGNORE: Tag, Ordner oder Datei können inzwischen gelöscht sein.
            for m in &undo.meta {
                db.execute(&format!("INSERT INTO file_meta ({META}) SELECT ?1,?2,(SELECT id FROM categories WHERE id=?3),?4,?5,?6,?7,?8,?9 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1)"),
                    params![m.0, m.1, m.2, m.3, m.4, m.5, m.6, m.7, m.8])?;
            }
            for (table, parent, list) in [("file_tags", "tags", &undo.tags), ("file_folders", "folders", &undo.folders)] {
                for (file, target, state) in list {
                    db.execute(&format!("INSERT INTO {table} SELECT ?1,?2,?3 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1) AND EXISTS (SELECT 1 FROM {parent} WHERE id=?2)"),
                        (file, target, state))?;
                }
            }
            for (file, field, value) in &undo.fields {
                db.execute("INSERT INTO file_fields SELECT ?1,?2,?3 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1) AND EXISTS (SELECT 1 FROM fields WHERE id=?2)", (file, field, value))?;
            }
            for (a, b) in &undo.relations { facts::relate(db, *a, *b, true)?; }
            store::log(db, &format!("Rückgängig: {}", undo.label))
        })?;
        Ok(json!(undo.label))
    }

    fn save_label(&self, table: &str, args: &Value) -> Result<Value> {
        let (id, name, color): (Option<i64>, String, String) = (arg(args, "id")?, arg(args, "name")?, arg(args, "color")?);
        let name = name.trim().to_string();
        if name.is_empty() { bail!("Bitte gib einen Namen ein."); }
        let id = self.change(|db| {
            let taken: Option<i64> = db.query_row(&format!("SELECT id FROM {table} WHERE name=?1 COLLATE NOCASE"), [&name], |r| r.get(0)).optional()?;
            if taken.is_some() && taken != id { bail!("„{name}“ gibt es schon."); }
            match id {
                Some(id) => { db.execute(&format!("UPDATE {table} SET name=?2, color=?3 WHERE id=?1"), (id, &name, &color))?; Ok(id) }
                None => { db.execute(&format!("INSERT INTO {table} (name, color) VALUES (?1, ?2)"), (&name, &color))?; Ok(db.last_insert_rowid()) }
            }
        })?;
        Ok(json!(id))
    }

    fn save_folder(&self, id: Option<i64>, name: &str, parent: Option<i64>) -> Result<Value> {
        let name = name.trim();
        if name.is_empty() { bail!("Bitte gib einen Namen ein."); }
        if let (Some(id), Some(parent)) = (id, parent) {
            if self.shot().folder_tree(id).contains(&parent) { bail!("Ein Ordner kann nicht in sich selbst liegen."); }
        }
        Ok(json!(self.change(|db| Ok(match id {
            Some(id) => { db.execute("UPDATE folders SET name=?2, parent=?3 WHERE id=?1", (id, name, parent))?; id }
            None => { db.execute("INSERT INTO folders (name, parent) VALUES (?1, ?2)", (name, parent))?; db.last_insert_rowid() }
        }))?))
    }

    fn rule_preview(&self, mut rule: Rule) -> Result<Value> {
        rule.id = -1;
        let shot = self.shot();
        let db = self.db.lock().unwrap();
        let search = |text: &str| content_hits(&db, text);
        let prepared = PreparedRule::new(&rule, &search, &shot.targets.fields);
        let now = now_ms();
        let hits: Vec<&Item> = shot.items.iter().filter(|i| prepared.matches(&i.file, now)).collect();
        Ok(json!({"total": hits.len(), "rows": hits.iter().take(100).map(|i| summary(i)).collect::<Vec<_>>()}))
    }

    /// Bleibt eine Datei in DocZilla sichtbar, wenn sie in diesem Ordner liegt?
    pub fn reach(&self, directory: &Path) -> Result<scan::Reach> {
        Ok(scan::reach(&self.sources()?, directory.to_str().context("Ungültiger Pfad")?))
    }

    pub fn add_source(&self, path: &str) -> Result<()> {
        let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
        if !Path::new(path).is_dir() { bail!("„{path}“ ist kein Ordner."); }
        if let Some(outer) = self.sources()?.iter().find(|s| *s == path || (is_inside(path, s) && !kind::in_mailbox(path))) {
            bail!("Dieser Ordner ist über „{}“ schon enthalten.", file_name(outer));
        }
        self.change(|db| insert_source(db, path))?;
        self.scan()
    }

    /// Nimmt das Postfach von Apple Mail als Speicherort auf. Ohne Festplattenvollzugriff verweigert macOS das Lesen.
    fn mail_connect(&self) -> Result<Value> {
        let path = PathBuf::from(std::env::var("HOME")?).join("Library/Mail");
        match std::fs::read_dir(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => bail!("Auf diesem Mac ist Apple Mail nicht eingerichtet."),
            Err(_) => return Ok(json!({"access": false})),
            Ok(_) => {}
        }
        let path = path.to_str().context("Ungültiger Pfad")?;
        if !self.sources()?.iter().any(|source| source == path) { self.add_source(path)?; } else { self.scan()?; }
        Ok(json!({"access": true}))
    }

    // MARK: Anzeigen

    fn preview(&self, id: i64, attachment: Option<usize>) -> Result<Value> {
        let path = self.path_of(id)?;
        if !path.exists() { return Ok(json!({"type": "none", "reason": "Die Datei ist an ihrem Speicherort nicht mehr vorhanden."})); }
        let ext = kind::ext_of(file_name(path.to_str().unwrap_or("")));
        Ok(match attachment {
            None => preview::describe(Some(&path), &ext, &format!("file/{id}"), &|| std::fs::read(&path)),
            Some(index) => {
                let (name, data) = mail::Letter::read(&path)?.attachment(index).context("Anhang nicht gefunden")?;
                if data.is_empty() { return Ok(json!({"type": "none", "name": name, "reason": "Dieser Anhang ist leer oder noch nicht geladen. Öffne die E-Mail einmal in Apple Mail, dann erscheint er hier."})); }
                let mut value = preview::describe(None, &kind::ext_of(&name), &format!("attachment/{id}/{index}"), &|| Ok(data.clone()));
                value["name"] = json!(name);
                value
            }
        })
    }

    /// Rohdaten eines Anhangs mit Dateinamen.
    pub fn attachment(&self, id: i64, index: usize) -> Result<(String, Vec<u8>)> {
        let part = mail::Letter::read(&self.path_of(id)?)?.attachment(index).context("Anhang nicht gefunden")?;
        if part.1.is_empty() { bail!("Der Anhang „{}“ ist leer oder noch nicht aus dem Postfach geladen.", part.0); }
        Ok(part)
    }

    pub fn thumbnail(&self, id: i64, size: u32) -> Option<PathBuf> {
        let shot = self.shot();
        let file = &shot.get(id).ok()?.file;
        // Ein Vorschaubild würde iCloud-Dateien herunterladen.
        if file.cloud || file.missing { return None; }
        thumbs::thumbnail(&self.dir.join("vorschau-2"), id, Path::new(&file.path), file.modified, size)
    }

    /// Auszug für die Galerie, wenn es kein Vorschaubild gibt.
    fn glimpse(&self, id: i64) -> Result<Value> {
        let path = {
            let shot = self.shot();
            let file = &shot.get(id)?.file;
            if file.cloud || file.missing { return Ok(json!({"type": "sheet"})); }
            PathBuf::from(&file.path)
        };
        let ext = kind::ext_of(file_name(path.to_str().unwrap_or("")));
        Ok(glimpse::glimpse(&path, &ext, &self.extractor))
    }

    fn attachments(&self, text: &str) -> Result<Value> {
        let shot = self.shot();
        let words: Vec<String> = fold(text).split_whitespace().map(str::to_string).collect();
        let db = self.db.lock().unwrap();
        let mut list: Vec<(i64, Value)> = db.prepare("SELECT file, idx, name, size FROM attachments")?.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
        })?.filter_map(Result::ok).filter_map(|(file, index, name, size)| {
            let mail = &shot.get(file).ok()?.file;
            let hay = fold(&format!("{name} {}", mail.name));
            words.iter().all(|w| hay.contains(w)).then(|| {
                let ext = kind::ext_of(&name);
                (mail.modified, json!({"file": file, "index": index, "kind": kind::kind_of(&ext), "ext": ext, "name": name, "size": size, "mail": mail.name, "modified": mail.modified}))
            })
        }).collect();
        // PDFs zuerst, darin die neuesten E-Mails.
        list.sort_by_key(|(modified, v)| (v["ext"] != "pdf", -modified));
        Ok(json!(list.into_iter().take(2000).map(|(_, v)| v).collect::<Vec<_>>()))
    }

    // MARK: Pflege

    fn find_duplicates(&self) -> Result<Value> {
        let db = self.connection()?;
        let todo: Vec<(i64, String)> = db.prepare(&format!("SELECT id, path FROM files WHERE hash IS NULL AND missing=0 AND cloud=0 AND size > 0 AND {NOT_MAILBOX}
            AND size IN (SELECT size FROM files WHERE missing=0 AND {NOT_MAILBOX} GROUP BY size HAVING count(*) > 1)"))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (done, (id, path)) in todo.iter().enumerate() {
            if done % 20 == 0 { (self.emit)("progress", json!({"what": "Dubletten suchen", "done": done, "total": todo.len()})); }
            if let Some(hash) = check::hash_file(Path::new(path)) { db.execute("UPDATE files SET hash=?2 WHERE id=?1", (id, hash))?; }
        }
        (self.emit)("progress", Value::Null);
        let (groups, wasted): (i64, i64) = db.query_row(&format!("SELECT count(*), coalesce(sum(extra), 0) FROM (SELECT (count(*) - 1) * size AS extra FROM files
            WHERE hash IS NOT NULL AND missing=0 AND size > 0 AND {NOT_MAILBOX} GROUP BY hash HAVING count(*) > 1)"), [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(json!({"groups": groups, "wasted": wasted}))
    }

    fn validate(&self, deep: bool) -> Result<Value> {
        let db = self.connection()?;
        let report = check::run(&db, deep, &|done, total| (self.emit)("progress", json!({"what": "Prüfsummen vergleichen", "done": done, "total": total})));
        (self.emit)("progress", Value::Null);
        let report = report?;
        store::log(&db, &format!("Datenbank geprüft: {}", match report.problems.len() { 0 => "keine Auffälligkeiten".into(), 1 => "1 Hinweis".into(), n => format!("{n} Hinweise") }))?;
        Ok(json!(report))
    }

    /// Repariert nur die Datenbank. Vorher entsteht eine Sicherung.
    fn repair(&self, code: &str, ids: Vec<i64>) -> Result<()> {
        self.snapshot_db(&self.dir.join("sicherungen").join(format!("vor-reparatur-{}.sqlite", now_ms())))?;
        let shot = self.shot();
        match code {
            "references" => self.change(|db| {
                for (table, parent) in [("file_tags", "tags"), ("file_folders", "folders")] {
                    db.execute(&format!("DELETE FROM {table} WHERE file NOT IN (SELECT id FROM files) OR target NOT IN (SELECT id FROM {parent})"), [])?;
                }
                db.execute("DELETE FROM file_meta WHERE file NOT IN (SELECT id FROM files)", [])?;
                for table in ["attachments", "invoices", "links", "refused", "letters", "file_fields"] { db.execute(&format!("DELETE FROM {table} WHERE file NOT IN (SELECT id FROM files)"), [])?; }
                db.execute("DELETE FROM file_fields WHERE target NOT IN (SELECT id FROM fields)", [])?;
                db.execute("DELETE FROM relations WHERE a NOT IN (SELECT id FROM files) OR b NOT IN (SELECT id FROM files)", [])?;
                db.execute("UPDATE file_meta SET category=NULL, category_manual=0 WHERE category NOT IN (SELECT id FROM categories)", [])?;
                db.execute("UPDATE folders SET parent=NULL WHERE parent NOT IN (SELECT id FROM folders)", [])?;
                Ok(())
            })?,
            "folder_loop" => self.change(|db| { for id in check::looped_folders(&shot.folder_parents) { exec(db, "UPDATE folders SET parent=NULL WHERE id=?1", id)?; } Ok(()) })?,
            "index" => {
                self.change(|db| {
                    db.execute_batch("DROP TABLE fts; CREATE VIRTUAL TABLE fts USING fts5(body, tokenize = 'unicode61 remove_diacritics 2'); UPDATE files SET indexed=0;")?;
                    Ok(())
                })?;
                self.wake_indexer();
            }
            // Nur Einträge löschen, deren Datei wirklich fehlt.
            "missing" => self.change(|db| {
                for id in &ids {
                    let path: Option<String> = db.query_row("SELECT path FROM files WHERE id=?1", [id], |r| r.get(0)).optional()?;
                    if path.is_some_and(|p| Path::new(&p).symlink_metadata().is_err()) { exec(db, "DELETE FROM files WHERE id=?1", *id)?; }
                }
                Ok(())
            })?,
            "detached" => self.change(|db| { db.execute("DELETE FROM files WHERE missing=2", [])?; Ok(()) })?,
            "silent" => self.change(|db| { for id in &ids { exec(db, "UPDATE files SET hash=NULL, indexed=0 WHERE id=?1", *id)?; } Ok(()) })?,
            "moved" | "changed" | "new" => self.scan()?,
            other => bail!("Keine Reparatur für {other}"),
        }
        store::log(&self.db.lock().unwrap(), "Datenbank repariert")
    }

    fn export(&self, target: &Path) -> Result<Value> {
        let shot = self.shot();
        let quote = tax::cell;
        let day = tax::day;
        let ids = self.last.lock().unwrap().ids.clone();
        let mut out = String::from("\u{feff}Name;Speicherort;Kategorie;Tags;Ordner;Größe in Byte;Geändert;Frist;Notiz;Absender;Dokumentdatum;Rechnungsnummer;Rechnungsdatum;Betrag;Währung");
        let mut fields: Vec<(&i64, &rules::Field)> = shot.targets.fields.iter().collect();
        fields.sort_by_key(|(_, field)| fold(&field.name));
        for (_, field) in &fields { out.push(';'); out.push_str(&quote(&field.name)); }
        out.push_str("\r\n");
        for item in ids.iter().filter_map(|id| shot.get(*id).ok()) {
            let join = |ids: &std::collections::BTreeSet<i64>, names: &HashMap<i64, String>| ids.iter().filter_map(|id| names.get(id)).cloned().collect::<Vec<_>>().join(", ");
            let cells = [quote(&item.file.name), quote(parent_dir(&item.file.path)),
                quote(item.category.and_then(|id| shot.targets.categories.get(&id)).map_or("", String::as_str)),
                quote(&join(&item.tags, &shot.targets.tags)), quote(&join(&item.folders, &shot.folder_names)),
                item.file.size.to_string(), day(item.file.modified), quote(item.due.as_deref().unwrap_or("")), quote(&item.note),
                quote(item.file.sender.as_deref().unwrap_or("")), bills::german(item.file.shown_day())].into_iter().chain(bills::cells(item.file.invoice.as_ref()).into_iter().skip(1))
                .chain(fields.iter().map(|(id, field)| match (item.file.fields.get(id), field.kind.as_str()) {
                    (None, _) => String::new(),
                    (Some(day), "date") => bills::german(day),
                    (Some(value), "number" | "money") => value.replace('.', ","),
                    (Some(value), _) => quote(value),
                })).collect::<Vec<_>>();
            out.push_str(&cells.join(";"));
            out.push_str("\r\n");
        }
        std::fs::write(target, out)?;
        Ok(json!(ids.len()))
    }
}

/// Ordner der zentralen Ablage. Ohne Eintrag ist sie ausgeschaltet.
fn archive_of(db: &Connection) -> Result<Option<String>> {
    let value: Option<String> = db.query_row("SELECT value FROM settings WHERE key='archive'", [], |r| r.get(0)).optional()?;
    Ok(value.and_then(|value| serde_json::from_str(&value).ok()).flatten())
}

fn insert_source(db: &Connection, path: &str) -> Result<()> {
    // Enthaltene Speicherorte gehen im neuen auf.
    let inner: Vec<(i64, String)> = db.prepare("SELECT id, path FROM sources")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, old) in inner { if is_inside(&old, path) && !kind::in_mailbox(&old) { exec(db, "DELETE FROM sources WHERE id=?1", id)?; } }
    db.execute("INSERT INTO sources (path) VALUES (?1)", [path])?;
    store::log(db, &format!("Speicherort hinzugefügt: {path}"))
}

fn exec(db: &Connection, sql: &str, id: i64) -> Result<()> {
    db.execute(sql, [id])?;
    Ok(())
}

fn summary(item: &Item) -> Value {
    json!({"id": item.file.id, "name": item.file.name, "dir": parent_dir(&item.file.path), "path": item.file.path, "mailbox": item.file.mailbox, "ext": item.file.ext, "kind": item.file.kind,
        "size": item.file.size, "modified": item.file.modified, "category": item.category, "tags": item.tags, "folders": item.folders,
        "favorite": item.favorite, "due": item.due, "due_done": item.due_done, "missing": item.file.missing, "cloud": item.file.cloud,
        "invoice": item.file.invoice, "sender": item.file.sender, "day": item.file.shown_day(), "fields": item.file.fields, "links": item.linked.len(), "propose": item.propose, "has_note": !item.note.is_empty(), "attachment_count": item.file.attachments})
}

/// Bildchen aus Signaturen und Prüfdaten, die niemand als Anhang sucht
fn is_decoration(part: &mail::Attachment) -> bool {
    ["p7s", "p7m", "asc", "sig"].contains(&part.ext.as_str()) || (kind::kind_of(&part.ext) == "image" && part.size < 60_000)
}

fn load_rules(db: &Connection) -> Result<Vec<Rule>> {
    let list: Vec<(i64, String)> = db.prepare("SELECT id, body FROM rules ORDER BY position, id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(list.into_iter().filter_map(|(id, body)| serde_json::from_str::<Rule>(&body).ok().map(|rule| Rule { id, ..rule })).collect())
}

/// Entfernt Verweise auf gelöschte Tags, Kategorien oder Ordner aus allen Regeln.
fn drop_target(db: &Connection, kind: &str, ids: &[i64]) -> Result<()> {
    for mut rule in load_rules(db)? {
        let before = rule.actions.len();
        rule.actions.retain(|a: &Action| a.kind != kind || a.target.is_none_or(|t| !ids.contains(&t)));
        if rule.actions.len() != before { db.execute("UPDATE rules SET body=?2 WHERE id=?1", (rule.id, serde_json::to_string(&rule)?))?; }
    }
    Ok(())
}

fn content_hits(db: &Connection, text: &str) -> HashSet<i64> {
    let words = query::parse(text).words;
    let Some(expression) = query::fts_expression(&words) else { return HashSet::new() };
    let run = || -> Result<HashSet<i64>> {
        Ok(db.prepare_cached("SELECT rowid FROM fts WHERE fts MATCH ?1")?.query_map([expression], |r| r.get(0))?.collect::<Result<_, _>>()?)
    };
    run().unwrap_or_default()
}

fn remember(db: &Connection, label: String, ids: &[i64]) -> Result<Undo> {
    let mut undo = Undo { label, files: ids.to_vec(), meta: vec![], tags: vec![], folders: vec![], fields: vec![], relations: vec![] };
    for id in ids {
        if let Some(meta) = db.prepare_cached(&format!("SELECT {META} FROM file_meta WHERE file=?1"))?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))).optional()? { undo.meta.push(meta); }
        for (table, list) in [("file_tags", &mut undo.tags), ("file_folders", &mut undo.folders)] {
            for row in db.prepare_cached(&format!("SELECT file, target, state FROM {table} WHERE file=?1"))?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? { list.push(row?); }
        }
        for row in db.prepare_cached("SELECT file, target, value FROM file_fields WHERE file=?1")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? { undo.fields.push(row?); }
        for row in db.prepare_cached("SELECT a, b FROM relations WHERE a=?1 OR b=?1")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))? { undo.relations.push(row?); }
    }
    Ok(undo)
}
