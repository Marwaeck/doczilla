//! Zentrale Ablage: Originale nach Vorschau und Bestätigung an einen Ort bringen und wieder zurücklegen.
//! Ohne eingerichteten Ablageordner ist all das ausgeschaltet.
use super::*;
use crate::{mover, native};
use rusqlite::Transaction;
use serde::Serialize;
use std::os::unix::fs::MetadataExt;

/// Eine Datei in der Vorschau, mit den Änderungen des Nutzers.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Entry {
    id: i64,
    /// Nummer eines E-Mail-Anhangs. Ohne Angabe geht es um die Datei selbst.
    part: Option<usize>,
    folder: Option<String>,
    year: Option<i32>,
    name: Option<String>,
    copy: bool,
    /// Am alten Ort bleibt ein Alias.
    alias: bool,
    /// Abgewählt: bleibt liegen und belegt keinen Namen. Ohne Angabe sind nur Dubletten abgewählt.
    skip: Option<bool>,
    /// Ziel, das der Nutzer gesehen und bestätigt hat
    to: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Planned {
    id: i64,
    part: Option<usize>,
    from: String,
    to: String,
    folder: String,
    year: i32,
    name: String,
    copy: bool,
    alias: bool,
    /// Betreff der E-Mail, aus der ein Anhang stammt
    mail: Option<String>,
    /// Kommt auf ein anderes Laufwerk.
    across: bool,
    skip: bool,
    /// Datei mit gleichem Inhalt, die schon in der Ablage liegt
    twin: Option<String>,
    /// Grund, warum die Datei nur kopiert werden darf
    copy_only: Option<String>,
    /// Grund, warum die Datei gar nicht abgelegt werden kann
    blocked: Option<String>,
    renamed: bool,
}

struct Job {
    file: i64,
    part: Option<usize>,
    alias: bool,
    across: bool,
    from: String,
    to: String,
    copy: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub from: String,
    pub to: String,
    pub copy: bool,
    pub note: String,
}

struct Move {
    id: i64,
    source: String,
    target: String,
    copy: bool,
    file: i64,
    inode: i64,
    state: String,
    part: Option<usize>,
    across: bool,
    alias: bool,
}

/// Was beim Bewegen herauskam. Aus einem Verschieben kann eine Kopie werden, wenn das Original liegen bleiben musste.
#[derive(Default)]
struct Done { copy: bool, note: String }

const NO_CATEGORY: &str = "Ohne Kategorie";

impl Engine {
    // MARK: Einrichten

    fn archive(&self) -> Result<String> {
        archive_of(&self.db.lock().unwrap())?.context("Die zentrale Ablage ist ausgeschaltet. Du kannst sie in den Einstellungen einrichten.")
    }

    /// Legt den Ablageordner an, falls er fehlt, und nimmt ihn als Speicherort auf.
    pub(super) fn filing_setup(&self, path: &str) -> Result<Value> {
        let path = path.trim();
        let wanted = match (path.strip_prefix("~/"), std::env::var("HOME")) {
            (Some(rest), Ok(home)) => PathBuf::from(home).join(rest),
            _ => PathBuf::from(path),
        };
        if !wanted.is_absolute() { bail!("Bitte gib den vollständigen Pfad an, zum Beispiel ~/DocZilla-Ablage."); }
        if native::in_cloud(&existing(&wanted)) { bail!("Dieser Ordner liegt in einem Cloud-Speicher. Die Ablage braucht einen Ordner, der nur auf diesem Mac liegt."); }
        std::fs::create_dir_all(&wanted).with_context(|| format!("Der Ordner {} lässt sich nicht anlegen", wanted.display()))?;
        let root = wanted.canonicalize()?;
        let text = root.to_str().context("Ungültiger Pfad")?.to_string();
        if std::env::var("HOME").is_ok_and(|home| Path::new(&home) == root) || root.parent().is_none() {
            bail!("Bitte wähle einen eigenen Ordner für die Ablage.");
        }
        let reach = self.reach(&root)?;
        if reach == scan::Reach::Skipped { bail!("DocZilla liest diesen Ordner nicht ein. Bitte wähle einen anderen."); }
        self.change(|db| {
            if reach == scan::Reach::Outside { insert_source(db, &text)?; }
            db.execute("INSERT INTO settings VALUES ('archive', ?1) ON CONFLICT (key) DO UPDATE SET value=?1", [json!(text).to_string()])?;
            store::log(db, &format!("Zentrale Ablage eingeschaltet: {text}"))
        })?;
        self.scan()?;
        Ok(json!(text))
    }

    /// Ausschalten bewegt nichts: Ordner, Dateien und Verlauf bleiben, wie sie sind.
    pub(super) fn filing_off(&self) -> Result<Value> {
        self.change(|db| {
            db.execute("DELETE FROM settings WHERE key='archive'", [])?;
            store::log(db, "Zentrale Ablage ausgeschaltet")
        })?;
        Ok(Value::Null)
    }

    pub(super) fn guard_archive(&self, source: i64) -> Result<()> {
        let db = self.db.lock().unwrap();
        let path: Option<String> = db.query_row("SELECT path FROM sources WHERE id=?1", [source], |r| r.get(0)).optional()?;
        let (Some(path), Some(archive)) = (path, archive_of(&db)?) else { return Ok(()) };
        if archive == path || is_inside(&archive, &path) { bail!("In diesem Speicherort liegt deine zentrale Ablage. Schalte sie zuerst in den Einstellungen aus."); }
        Ok(())
    }

    // MARK: Vorschau

    /// Rechnet aus, wohin jede Datei käme. Ändert nichts.
    pub(super) fn filing_plan(&self, entries: &[Entry]) -> Result<Vec<Planned>> {
        let root = self.archive()?;
        let device = Path::new(&root).metadata().ok().filter(|_| native::mounted(Path::new(&root))).context("Der Ablageordner ist nicht erreichbar. Ist das Laufwerk angeschlossen?")?.dev();
        let sources = self.sources()?;
        if scan::reach(&sources, &root) != scan::Reach::Visible { bail!("Der Ablageordner wird nicht mehr eingelesen. Bitte richte die Ablage in den Einstellungen neu ein."); }
        let shot = self.shot();
        let mut taken = HashSet::new();
        entries.iter().map(|entry| {
            let item = shot.get(entry.id)?;
            let file = &item.file;
            let path = Path::new(&file.path);
            let category = item.category.and_then(|id| shot.targets.categories.get(&id)).map_or(NO_CATEGORY, String::as_str);
            let folder = clean(entry.folder.as_deref().unwrap_or(category));
            let attached = entry.part.map(|part| attached(path, part)).transpose();
            let original = match &attached { Ok(Some((name, _))) => clean(name), _ => file.name.clone() };
            let settled = is_inside(&file.path, &root) && entry.part.is_none();
            // Beim Umlagern bleibt das Jahr, sonst zählt das Rechnungsdatum vor dem Datum des Dokuments.
            let year = entry.year.or_else(|| settled.then(|| shelf(&file.path, &root)).flatten().map(|(_, year)| year))
                .or_else(|| file.invoice.as_ref()?.date.as_ref()?.get(..4)?.parse().ok()).or_else(|| file.day.get(..4)?.parse().ok()).unwrap_or_else(|| year_of(file.modified));
            let name = entry.name.as_deref().map_or(original.as_str(), str::trim).to_string();
            let meta = path.symlink_metadata().ok();
            let is_package = meta.as_ref().is_some_and(|m| m.is_dir());
            let copy_only = if entry.part.is_some() {
                Some("Der Anhang wird aus der E-Mail kopiert. Die E-Mail bleibt, wie sie ist.".to_string())
            } else if native::in_cloud(path) {
                Some("Liegt in einem Cloud-Ordner. Verschieben würde die Datei auf deinen anderen Geräten entfernen, deshalb wird nur kopiert.".to_string())
            } else {
                project_of(path).map(|project| format!("Gehört zum Projekt „{project}“ und wird deshalb nur kopiert."))
            };
            let copy = entry.copy || copy_only.is_some();
            let directory = format!("{root}/{folder}/{year}");
            let across = !copy && meta.as_ref().is_some_and(|m| m.dev() != device);
            let blocked = if file.mailbox && entry.part.is_none() {
                Some("Gehört zu Apple Mail und bleibt im Postfach. Ablegen kannst du die Anhänge.")
            } else if entry.part.is_some() && file.kind != "mail" {
                Some("Diese Datei ist keine E-Mail.")
            } else if settled && copy {
                Some("Liegt schon in der Ablage.")
            } else if settled && parent_dir(&file.path) == directory && (name == file.name) {
                Some("Liegt schon dort in der Ablage.")
            } else if meta.is_none() || file.missing {
                Some("Die Datei fehlt an ihrem Speicherort.")
            } else if file.cloud {
                Some("Liegt nur in iCloud. Öffne die Datei einmal, damit macOS sie lädt.")
            } else if matches!(&attached, Err(_) | Ok(Some((_, None)))) {
                Some("Apple Mail hat diesen Anhang noch nicht geladen. Öffne die Nachricht einmal in Mail.")
            } else if across && is_package {
                Some("Dieses Dokument besteht aus mehreren Dateien und lässt sich nicht auf ein anderes Laufwerk verschieben.")
            } else if copy && is_package {
                Some("Dieses Dokument besteht aus mehreren Dateien und lässt sich nicht kopieren.")
            } else if !valid_name(&name) {
                Some("Dieser Name ist nicht erlaubt.")
            } else if kind::ext_of(&name) != kind::ext_of(&original) {
                Some("Die Dateiendung muss gleich bleiben.")
            } else if folder.is_empty() || !(1900..=2200).contains(&year) || scan::reach(&sources, &directory) != scan::Reach::Visible {
                Some("Dieser Zielordner ist nicht möglich.")
            } else {
                None
            }.map(String::from);
            let mut to = format!("{directory}/{name}");
            let twin = if blocked.is_none() && !settled { self.twin(&shot, &root, path, file, attached.ok().flatten().and_then(|(_, hash)| hash)) } else { None };
            let skip = entry.skip.unwrap_or(twin.is_some());
            if blocked.is_none() && !skip { to = free_name(&directory, &name, &mut taken); }
            Ok(Planned { id: entry.id, part: entry.part, mail: entry.part.map(|_| file.name.clone()), across, twin, alias: entry.alias && !copy && !settled, from: file.path.clone(), renamed: file_name(&to) != name, to, folder, year, name, copy, skip, copy_only, blocked })
        }).collect()
    }

    /// Liegt derselbe Inhalt schon in der Ablage? Prüfsummen bleiben im Speicher, weil die Vorschau bei jeder Änderung neu rechnet.
    fn twin(&self, shot: &Snapshot, root: &str, path: &Path, file: &rules::File, attached: Option<(u64, String)>) -> Option<String> {
        let size = attached.as_ref().map_or(file.size, |(size, _)| *size as i64);
        let mut own = attached.map(|(_, hash)| hash);
        shot.items.iter().filter(|other| other.file.size == size && other.file.id != file.id && !other.file.missing && !other.file.cloud && is_inside(&other.file.path, root)).find_map(|other| {
            if own.is_none() { own = self.known_hash(path, file); }
            (own.is_some() && own == self.known_hash(Path::new(&other.file.path), &other.file)).then(|| other.file.path.clone())
        })
    }

    fn known_hash(&self, path: &Path, file: &rules::File) -> Option<String> {
        let key = (file.path.clone(), file.modified, file.size);
        if let Some(hash) = self.hashes.lock().unwrap().get(&key) { return Some(hash.clone()); }
        let hash = check::hash_file(path)?;
        self.hashes.lock().unwrap().insert(key, hash.clone());
        Some(hash)
    }

    /// Was lässt sich ablegen? Nachrichten aus Apple Mail bleiben im Postfach, an ihre Stelle treten die Anhänge.
    pub(super) fn filing_entries(&self, ids: &[i64]) -> Result<Value> {
        let shot = self.shot();
        let mut list = Vec::new();
        for id in ids {
            let file = &shot.get(*id)?.file;
            if !file.mailbox { list.push(json!({"id": id})); continue; }
            let parts = mail::Letter::read(Path::new(&file.path)).ok().and_then(|letter| letter.parse()).map(|mail| mail.attachments).unwrap_or_default();
            let found: Vec<Value> = parts.iter().filter(|p| !p.inline && !is_decoration(p)).map(|p| json!({"id": id, "part": p.index})).collect();
            if found.is_empty() { list.push(json!({"id": id})); } else { list.extend(found); }
        }
        Ok(json!(list))
    }

    /// Läge der Zielordner auf einem anderen Laufwerk als die Datei?
    pub fn crosses(&self, from: &Path, directory: &Path) -> bool {
        from.symlink_metadata().ok().zip(directory.metadata().ok()).is_some_and(|(a, b)| a.dev() != b.dev())
    }

    /// Orte, an denen DocZilla selbst einen Alias hinterlassen hat
    pub(super) fn aliases(&self) -> Result<HashSet<String>> {
        Ok(self.db.lock().unwrap().prepare("SELECT source FROM moves WHERE alias=1 AND state IN ('erledigt', 'geplant', 'rückwärts')")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    // MARK: Ausführen

    /// Führt genau das aus, was in der Vorschau stand. Hat sich seitdem etwas geändert, bleibt die Datei liegen.
    pub fn filing_run(&self, entries: Vec<Entry>) -> Result<Vec<Outcome>> {
        let paused = self.scan_lock.lock().unwrap();
        let entries: Vec<Entry> = entries.into_iter().filter(|e| e.skip != Some(true)).collect();
        let root = PathBuf::from(self.archive()?);
        let (mut jobs, mut outcomes) = (Vec::new(), Vec::new());
        for (entry, plan) in entries.iter().zip(self.filing_plan(&entries)?) {
            let changed = entry.to.as_deref() != Some(&plan.to) || entry.copy != plan.copy;
            if plan.skip { continue; }
            let note = plan.blocked.clone().or(changed.then(|| "Seit der Vorschau hat sich etwas geändert. Die Datei blieb liegen.".to_string()));
            match note {
                Some(note) => outcomes.push(Outcome { ok: false, from: plan.from, to: plan.to, copy: plan.copy, note }),
                None => jobs.push(Job { file: plan.id, part: plan.part, alias: plan.alias, across: plan.across, from: plan.from, to: plan.to, copy: plan.copy }),
            }
        }
        let copies: Vec<(i64, Option<usize>, String)> = jobs.iter().filter(|j| j.copy).map(|j| (j.file, j.part, j.to.clone())).collect();
        outcomes.extend(self.relocate("In die Ablage", jobs, Some(&root))?);
        drop(paused);
        if !copies.is_empty() {
            self.scan()?;
            // Die Kopie übernimmt, was der Nutzer am Original festgelegt hat.
            self.change(|db| {
                for (file, part, to) in &copies {
                    if let Some(part) = part { db.execute("INSERT OR REPLACE INTO links (file, mail, part) SELECT id, ?1, ?2 FROM files WHERE path=?3", params![file, *part as i64, to])?; }
                    for (table, columns) in [("file_tags", "target, state"), ("file_folders", "target, state"), ("file_fields", "target, value"), ("file_meta", "category_manual, category, favorite, note, due, due_done, sender, day")] {
                        db.execute(&format!("INSERT OR IGNORE INTO {table} (file, {columns}) SELECT f.id, {columns} FROM {table}, files f WHERE file=?1 AND f.path=?2"), (file, to))?;
                    }
                }
                Ok(())
            })?;
        }
        Ok(outcomes)
    }

    /// Verschiebt ein einzelnes Original in einen frei gewählten Ordner. Mit `adopt` wird der Ordner zugleich Speicherort.
    pub fn move_original(&self, id: i64, directory: &Path, adopt: bool) -> Result<PathBuf> {
        // Zwischen Verschieben und Eintragen darf kein Einlesen laufen, sonst gälte die Datei als verschwunden.
        let paused = self.scan_lock.lock().unwrap();
        let from = self.path_of(id)?;
        if from.to_str().is_some_and(kind::in_mailbox) { bail!("Diese E-Mail gehört zu Apple Mail und bleibt im Postfach."); }
        let adopt = adopt && self.reach(directory)? == scan::Reach::Outside;
        let across = self.crosses(&from, directory);
        if across && from.is_dir() { bail!("Dieses Dokument besteht aus mehreren Dateien und lässt sich nicht auf ein anderes Laufwerk verschieben."); }
        let to = directory.join(from.file_name().context("Datei hat keinen Namen")?);
        let text = |path: &Path| path.to_str().map(String::from).context("Ungültiger Pfad");
        let done = self.relocate("Original verschoben", vec![Job { file: id, part: None, alias: false, across, from: text(&from)?, to: text(&to)?, copy: false }], None)?;
        if let Some(failed) = done.iter().find(|o| !o.ok) { bail!("{}", failed.note); }
        if let Some(kept) = done.iter().find(|o| o.copy && !o.note.is_empty()) { drop(paused); self.scan()?; bail!("{}", kept.note); }
        if adopt { let path = text(directory)?; self.change(|db| insert_source(db, &path))?; }
        drop(paused);
        if adopt { self.scan()?; }
        Ok(to)
    }

    /// Der Ablauf ist so gebaut, dass ein Absturz an jeder Stelle folgenlos bleibt: Erst steht der Plan dauerhaft in der
    /// Datenbank, dann bewegt sich die Datei in einem Schritt, zuletzt wird das Ergebnis notiert. `recover` klärt offene Zeilen.
    fn relocate(&self, label: &str, jobs: Vec<Job>, root: Option<&Path>) -> Result<Vec<Outcome>> {
        if jobs.is_empty() { return Ok(vec![]); }
        let planned = self.durable(|tx| {
            let batch: i64 = tx.query_row("SELECT max(?1, coalesce(max(batch), 0) + 1) FROM moves", [now_ms()], |r| r.get(0))?;
            jobs.iter().map(|job| {
                let inode = Path::new(&job.from).symlink_metadata().map_or(0, |m| m.ino() as i64);
                tx.execute("INSERT INTO moves (batch, label, source, target, copy, file, inode, part, across, alias, state) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'geplant')",
                    params![batch, label, job.from, job.to, job.copy, job.file, inode, job.part.map(|part| part as i64), job.across, job.alias])?;
                Ok(tx.last_insert_rowid())
            }).collect::<Result<Vec<i64>>>()
        })?;
        let mut results = Vec::new();
        for (index, (job, id)) in jobs.iter().zip(&planned).enumerate() {
            self.maybe_interrupt(index)?;
            let (from, to) = (Path::new(&job.from), Path::new(&job.to));
            let part = part_of(to, *id);
            let work = || -> Result<Done> {
                prepare(from, to, root, job.copy || job.across)?;
                if let Some(index) = job.part {
                    let (_, data) = mail::Letter::read(from)?.attachment(index).filter(|(_, data)| !data.is_empty()).context("Der Anhang ist nicht lesbar.")?;
                    mover::write_to(&data, from.metadata()?.modified()?, to, &part)?;
                    return Ok(Done { copy: true, ..Default::default() });
                }
                if job.copy { return mover::copy_to(from, to, &part).map(|_| Done { copy: true, ..Default::default() }); }
                if job.across {
                    if let Some(note) = mover::move_across(from, to, &part)? { return Ok(Done { copy: true, note }); }
                } else { mover::move_to(from, to)?; }
                // Die Datei ist umgezogen. Ein fehlender Alias macht das nicht ungeschehen.
                let missing = job.alias.then(|| native::make_alias(to, from).err()).flatten();
                Ok(Done { copy: false, note: missing.map(|error| format!("Der Alias ließ sich nicht anlegen: {error}")).unwrap_or_default() })
            };
            results.push(work());
        }
        self.maybe_interrupt(jobs.len())?;
        sync_directories(jobs.iter().flat_map(|j| [&j.from, &j.to]));
        self.change(|db| {
            let mut count = 0;
            for ((job, id), result) in jobs.iter().zip(&planned).zip(&results) {
                match result {
                    Ok(done) => {
                        settle(db, *id, "erledigt", &done.note)?;
                        if done.copy { db.execute("UPDATE moves SET copy=1, alias=0 WHERE id=?1", [id])?; } else { place(db, &job.from, &job.to)?; renumber(db, *id, &job.to)?; }
                        count += 1;
                    }
                    Err(error) => settle(db, *id, "gescheitert", &format!("{error:#}"))?,
                }
            }
            if let [job] = &jobs[..] { return store::log(db, &format!("{label}: {} → {}{}", job.from, job.to, if count == 1 { "" } else { " (nicht möglich)" })); }
            store::log(db, &format!("{label}: {count} von {} Dateien", jobs.len()))
        })?;
        Ok(jobs.into_iter().zip(results).map(|(job, result)| match result {
            Ok(done) => Outcome { ok: true, from: job.from, to: job.to, copy: done.copy, note: done.note },
            Err(error) => Outcome { ok: false, from: job.from, to: job.to, copy: job.copy, note: format!("{error:#}") },
        }).collect())
    }

    // MARK: Zurücklegen

    /// Bringt verschobene Originale an ihren alten Ort. Kopien bleiben, ihr Original war nie weg.
    pub fn filing_return(&self, ids: Vec<i64>) -> Result<Vec<Outcome>> {
        let _paused = self.scan_lock.lock().unwrap();
        let mut moves = Vec::new();
        let mut outcomes = Vec::new();
        {
            let db = self.db.lock().unwrap();
            for id in ids {
                let Some(mut entry) = load_moves(&db, "id=?1 AND state='erledigt' AND copy=0", id)?.pop() else { continue };
                match whereabouts(&db, &entry)? {
                    Some(path) => { entry.target = path; moves.push(entry); }
                    None => {
                        let note = if native::mounted(Path::new(&entry.target)) { "Die Datei ist nicht mehr auffindbar." } else { "Das Laufwerk mit der Datei ist nicht angeschlossen." };
                        outcomes.push(Outcome { ok: false, from: entry.target, to: entry.source, copy: false, note: note.into() });
                    }
                }
            }
        }
        // Mehrere Schritte derselben Datei rückwärts gehen
        moves.sort_by_key(|m| std::cmp::Reverse(m.id));
        self.durable(|tx| {
            for m in &moves { tx.execute("UPDATE moves SET state='rückwärts', target=?2 WHERE id=?1", (m.id, &m.target))?; }
            Ok(())
        })?;
        let mut results = Vec::new();
        for (index, m) in moves.iter().enumerate() {
            self.maybe_interrupt(index)?;
            let (from, to) = (Path::new(&m.target), Path::new(&m.source));
            // Ein eigener Alias macht dem Original Platz.
            let alias = m.alias && native::is_alias(to);
            let work = || -> Result<Option<String>> {
                let across = to.parent().is_some_and(|directory| self.crosses(from, &existing(directory)));
                prepare(from, to, None, across)?;
                if alias { std::fs::remove_file(to)?; }
                if across { mover::move_across(from, to, &part_of(to, m.id)) } else { mover::move_to(from, to).map(|_| None) }
            };
            let result = work();
            if alias && result.is_err() && to.symlink_metadata().is_err() { let _ = native::make_alias(from, to); }
            results.push(result);
        }
        self.maybe_interrupt(moves.len())?;
        sync_directories(moves.iter().flat_map(|m| [&m.source, &m.target]));
        self.change(|db| {
            for (m, result) in moves.iter().zip(&results) {
                match result {
                    Ok(note) => {
                        settle(db, m.id, "zurück", note.as_ref().map_or("", |_| "In der Ablage blieb eine Kopie."))?;
                        place(db, &m.target, &m.source)?;
                        renumber(db, m.id, &m.source)?;
                        // Zurückgelegt heißt: Regeln sollen diese Datei nicht gleich wieder vorschlagen.
                        db.execute("INSERT OR IGNORE INTO refused SELECT id FROM files WHERE path=?1", [&m.source])?;
                    }
                    Err(error) => settle(db, m.id, "erledigt", &format!("Zurücklegen nicht möglich: {error:#}"))?,
                }
            }
            store::log(db, &format!("Zurückgelegt: {} von {} Dateien", results.iter().filter(|r| r.is_ok()).count(), results.len()))
        })?;
        for (m, result) in moves.into_iter().zip(results) {
            let hidden = result.is_ok() && self.reach(Path::new(parent_dir(&m.source)))? != scan::Reach::Visible;
            outcomes.push(Outcome { ok: result.is_ok(), from: m.target, to: m.source, copy: false,
                note: match result { Ok(None) => None, Ok(Some(_)) => Some("In der Ablage blieb eine Kopie, weil sie sich nicht in den Papierkorb legen ließ.".to_string()), Err(e) => Some(format!("{e:#}")) }.or(hidden.then(|| "Der alte Ort gehört nicht mehr zu deinen Speicherorten.".into())).unwrap_or_default() });
        }
        Ok(outcomes)
    }

    pub(super) fn filing_history(&self) -> Result<Value> {
        let db = self.db.lock().unwrap();
        let rows: Vec<(i64, String, Value)> = db.prepare("SELECT batch, label, id, source, target, copy, state, note, part, alias FROM moves
            WHERE batch IN (SELECT DISTINCT batch FROM moves ORDER BY batch DESC LIMIT 200) ORDER BY batch DESC, id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, json!({"id": r.get::<_, i64>(2)?, "from": r.get::<_, String>(3)?, "to": r.get::<_, String>(4)?,
                "copy": r.get::<_, bool>(5)?, "state": r.get::<_, String>(6)?, "note": r.get::<_, String>(7)?, "part": r.get::<_, Option<i64>>(8)?, "alias": r.get::<_, bool>(9)?}))))?.collect::<Result<_, _>>()?;
        let mut batches: Vec<Value> = Vec::new();
        for (batch, label, row) in rows {
            if batches.last().is_none_or(|b| b["at"] != batch) { batches.push(json!({"at": batch, "label": label, "moves": []})); }
            batches.last_mut().unwrap()["moves"].as_array_mut().unwrap().push(row);
        }
        Ok(json!(batches))
    }

    // MARK: Nach einem Absturz

    /// Vergleicht offene Zeilen mit der Festplatte. Läuft beim Start, bevor eingelesen wird. Bewegt nichts.
    pub(super) fn recover(&self) -> Result<()> {
        let db = self.db.lock().unwrap();
        let open = load_moves(&db, "state IN ('geplant', 'rückwärts') AND ?1=0", 0)?;
        if open.is_empty() { return Ok(()); }
        let is_at = |path: &str, inode: i64| Path::new(path).symlink_metadata().is_ok_and(|m| m.ino() as i64 == inode);
        let mut unclear = 0;
        for m in &open {
            if m.copy {
                let _ = std::fs::remove_file(part_of(Path::new(&m.target), m.id));
                let wanted = match m.part {
                    Some(part) => attached(Path::new(&m.source), part).ok().and_then(|(_, hash)| hash).map(|(_, hash)| hash),
                    None => check::hash_file(Path::new(&m.source)),
                };
                let done = wanted.is_some() && check::hash_file(Path::new(&m.target)) == wanted;
                settle(&db, m.id, if done { "erledigt" } else { "gescheitert" }, if done { "" } else { "Unterbrochen. Es wurde nichts kopiert." })?;
                continue;
            }
            let back = m.state == "rückwärts";
            let (old, new) = (Path::new(&m.source), Path::new(&m.target));
            let _ = std::fs::remove_file(part_of(if back { old } else { new }, m.id));
            // Über Laufwerksgrenzen gibt es keine gemeinsame Kennung, dort zählt der Inhalt.
            if m.across {
                let there = |path: &Path| path.exists() && !native::is_alias(path);
                let twins = || check::hash_file(old).is_some_and(|hash| check::hash_file(new) == Some(hash));
                match (there(old), there(new)) {
                    (true, true) if !twins() => settle(&db, m.id, if back { "erledigt" } else { "gescheitert" }, "Unterbrochen. Die Datei blieb an ihrem Ort.")?,
                    (true, true) if back => { settle(&db, m.id, "zurück", "Unterbrochen. In der Ablage blieb eine Kopie.")?; place(&db, &m.target, &m.source)?; renumber(&db, m.id, &m.source)?; }
                    (true, true) => { settle(&db, m.id, "erledigt", "Unterbrochen. Das Original blieb zusätzlich am alten Ort.")?; db.execute("UPDATE moves SET copy=1, alias=0 WHERE id=?1", [m.id])?; }
                    (true, false) if back && existing(new) == parent_dir_path(new) => { settle(&db, m.id, "zurück", "")?; place(&db, &m.target, &m.source)?; renumber(&db, m.id, &m.source)?; }
                    (true, false) if !back => settle(&db, m.id, "gescheitert", "Unterbrochen. Die Datei blieb am alten Ort.")?,
                    (false, true) if back => settle(&db, m.id, "erledigt", "Zurücklegen wurde unterbrochen. Die Datei blieb in der Ablage.")?,
                    (false, true) if existing(old) == parent_dir_path(old) || native::is_alias(old) => { settle(&db, m.id, "erledigt", "")?; place(&db, &m.source, &m.target)?; renumber(&db, m.id, &m.target)?; }
                    _ => unclear += 1,
                }
                continue;
            }
            match (is_at(&m.source, m.inode) || (back && !Path::new(&m.target).exists() && Path::new(&m.source).exists()), Path::new(&m.target).exists()) {
                (true, _) if back => { settle(&db, m.id, "zurück", "")?; place(&db, &m.target, &m.source)?; }
                (true, _) => settle(&db, m.id, "gescheitert", "Unterbrochen. Die Datei blieb am alten Ort.")?,
                (false, true) if back => settle(&db, m.id, "erledigt", "Zurücklegen wurde unterbrochen. Die Datei blieb in der Ablage.")?,
                (false, true) if is_at(&m.target, m.inode) => { settle(&db, m.id, "erledigt", "")?; place(&db, &m.source, &m.target)?; }
                // Laufwerk nicht angeschlossen: beim nächsten Start noch einmal
                _ => unclear += 1,
            }
        }
        store::log(&db, &format!("Unterbrochenes Verschieben geklärt: {} von {} Dateien", open.len() - unclear, open.len()))
    }

    /// Schreibt so, dass die Angaben auch einen Stromausfall überstehen.
    fn durable<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.connection()?;
        db.execute_batch("PRAGMA synchronous = FULL; PRAGMA fullfsync = ON;")?;
        let tx = db.transaction()?;
        let value = work(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    fn maybe_interrupt(&self, index: usize) -> Result<()> {
        if *self.interrupt.lock().unwrap() == Some(index) { bail!("Abgebrochen (Test)"); }
        Ok(())
    }
}

fn load_moves(db: &Connection, condition: &str, value: i64) -> Result<Vec<Move>> {
    Ok(db.prepare(&format!("SELECT id, source, target, copy, file, inode, state, part, across, alias FROM moves WHERE {condition} ORDER BY id"))?
        .query_map([value], |r| Ok(Move { id: r.get(0)?, source: r.get(1)?, target: r.get(2)?, copy: r.get(3)?, file: r.get(4)?, inode: r.get(5)?, state: r.get(6)?,
            part: r.get::<_, Option<i64>>(7)?.map(|part| part as usize), across: r.get(8)?, alias: r.get(9)? }))?
        .collect::<Result<_, _>>()?)
}

fn settle(db: &Connection, id: i64, state: &str, note: &str) -> Result<()> {
    db.execute("UPDATE moves SET state=?2, note=?3 WHERE id=?1", (id, state, note))?;
    Ok(())
}

/// Der Eintrag folgt der Datei, damit Tags, Kategorie und Notizen erhalten bleiben.
fn place(db: &Connection, from: &str, to: &str) -> Result<()> {
    if db.query_row("SELECT NOT EXISTS (SELECT 1 FROM files WHERE path=?1)", [from], |r| r.get(0))? { return Ok(()); }
    db.execute("DELETE FROM files WHERE path=?1", [to])?;
    db.execute("UPDATE files SET path=?2, missing=CASE missing WHEN 3 THEN 3 ELSE 0 END WHERE path=?1", (from, to))?;
    Ok(())
}

/// Auf einem anderen Laufwerk hat die Datei eine neue Kennung.
fn renumber(db: &Connection, id: i64, path: &str) -> Result<()> {
    let inode = Path::new(path).symlink_metadata()?.ino() as i64;
    db.execute("UPDATE moves SET inode=?2 WHERE id=?1", (id, inode))?;
    db.execute("UPDATE files SET inode=?2 WHERE path=?1", (path, inode))?;
    Ok(())
}

/// Name eines E-Mail-Anhangs, dazu Größe und Prüfsumme, sofern er geladen ist
fn attached(path: &Path, part: usize) -> Result<(String, Option<(u64, String)>)> {
    let (name, data) = mail::Letter::read(path)?.attachment(part).context("Diesen Anhang gibt es nicht.")?;
    Ok((name, (!data.is_empty()).then(|| (data.len() as u64, blake3::hash(&data).to_hex().to_string()))))
}

/// Kategorieordner und Jahr einer abgelegten Datei: Ablage/Rechnungen/2026/datei.pdf
fn shelf<'a>(path: &'a str, root: &str) -> Option<(&'a str, i32)> {
    let mut parts = path.strip_prefix(root)?.trim_start_matches('/').split('/');
    let (folder, year) = (parts.next()?, parts.next()?.parse().ok()?);
    parts.next().map(|_| (folder, year))
}

/// Streicht Vorschläge, die sich erledigt haben, und merkt sich, was nicht mehr im passenden Ordner liegt.
pub(super) fn mark(db: &Connection, shot: &mut Snapshot) -> Result<()> {
    let Some(root) = archive_of(db)? else {
        for item in &mut shot.items { item.propose = false; }
        return Ok(());
    };
    let ids = |sql: &str| -> Result<HashSet<i64>> { Ok(db.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?) };
    let settled = ids("SELECT file FROM refused UNION SELECT mail FROM links UNION SELECT file FROM moves WHERE copy=1 AND state='erledigt'")?;
    let with_parts = ids("SELECT DISTINCT file FROM attachments")?;
    let shelves: HashSet<String> = shot.targets.categories.values().map(|name| clean(name)).chain([NO_CATEGORY.to_string()]).collect();
    for item in &mut shot.items {
        let file = &item.file;
        let inside = is_inside(&file.path, &root);
        if item.propose { item.propose = !inside && !file.missing && !file.cloud && !settled.contains(&file.id) && (!file.mailbox || with_parts.contains(&file.id)); }
        if !inside || file.missing { continue; }
        let Some(category) = item.category.and_then(|id| shot.targets.categories.get(&id)) else { continue };
        item.misfit = shelf(&file.path, &root).map(|(folder, _)| folder).filter(|folder| *folder != clean(category) && shelves.contains(*folder)).map(String::from);
    }
    Ok(())
}

/// Wo liegt die abgelegte Datei jetzt? Im Finder verschobene Dateien kennt die Datenbank am neuen Ort.
fn whereabouts(db: &Connection, m: &Move) -> Result<Option<String>> {
    let known: Option<String> = db.query_row("SELECT path FROM files WHERE id=?1 AND inode=?2 AND missing IN (0, 3)", (m.file, m.inode), |r| r.get(0)).optional()?;
    Ok(known.into_iter().chain([m.target.clone()]).find(|path| Path::new(path).symlink_metadata().is_ok_and(|meta| !meta.is_symlink())))
}

/// Prüft die Quelle und legt fehlende Zielordner an.
fn prepare(from: &Path, to: &Path, root: Option<&Path>, across: bool) -> Result<()> {
    let meta = from.symlink_metadata().map_err(|_| anyhow!("Die Datei ist nicht mehr an ihrem Ort."))?;
    if meta.is_symlink() { bail!("Verknüpfungen werden nicht verschoben."); }
    let directory = to.parent().context("Ungültiges Ziel")?;
    // Zuerst prüfen, dann anlegen: Ein abgezogenes Laufwerk darf keinen leeren Ersatzordner bekommen.
    if !native::mounted(directory) { bail!("Das Laufwerk mit dem Zielordner ist nicht angeschlossen."); }
    if !across && existing(directory).metadata()?.dev() != meta.dev() { bail!("Der Zielordner liegt auf einem anderen Laufwerk oder ist nicht erreichbar."); }
    std::fs::create_dir_all(directory).context("Der Zielordner lässt sich nicht anlegen")?;
    if root.is_some_and(|root| directory.canonicalize().map_or(true, |real| !real.starts_with(root))) { bail!("Der Zielordner führt aus der Ablage heraus."); }
    Ok(())
}

/// Nächster vorhandener Ordner auf dem Weg nach oben
fn existing(path: &Path) -> PathBuf {
    path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("/")).to_path_buf()
}

fn parent_dir_path(path: &Path) -> &Path { path.parent().unwrap_or(path) }

fn part_of(target: &Path, id: i64) -> PathBuf {
    target.with_file_name(format!(".doczilla-{id}.teil"))
}

fn sync_directories<'a>(paths: impl Iterator<Item = &'a String>) {
    for directory in paths.map(|path| parent_dir(path)).collect::<HashSet<_>>() {
        if let Ok(handle) = std::fs::File::open(directory) { let _ = handle.sync_all(); }
    }
}

pub(super) fn year_of(ms: i64) -> i32 {
    use chrono::Datelike;
    chrono::DateTime::from_timestamp_millis(ms).map_or(1970, |date| date.with_timezone(&chrono::Local).year())
}

/// Macht aus einem Kategorienamen einen Ordnernamen.
fn clean(name: &str) -> String {
    let text: String = name.chars().map(|c| if c == '/' || c == ':' || c.is_control() { '-' } else { c }).collect();
    text.trim().trim_start_matches('.').trim().chars().take(80).collect()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 240 && !name.starts_with('.') && !name.chars().any(|c| c == '/' || c == ':' || c.is_control())
}

/// Name des Git-Projekts, in dem die Datei liegt. Der Benutzerordner selbst zählt nicht.
fn project_of(path: &Path) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    path.ancestors().skip(1).take_while(|dir| *dir != Path::new(&home)).find(|dir| dir.join(".git").exists())
        .map(|dir| dir.file_name().map_or_else(|| dir.display().to_string(), |name| name.to_string_lossy().into_owned()))
}

/// Freier Name am Ziel, bei Konflikt mit Zusatz „(2)“. macOS unterscheidet Groß- und Kleinschreibung meist nicht.
fn free_name(directory: &str, name: &str, taken: &mut HashSet<String>) -> String {
    let (stem, ext) = match name.rsplit_once('.') { Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")), _ => (name, String::new()) };
    (1..).map(|n| if n == 1 { format!("{directory}/{name}") } else { format!("{directory}/{stem} ({n}){ext}") })
        .find(|path| Path::new(path).symlink_metadata().is_err() && taken.insert(path.to_lowercase())).unwrap()
}
