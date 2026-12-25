//! Prüft die Datenbank in sich und gegen die Festplatte. Verändert nie Originaldateien.
use crate::{rules::Rule, scan};
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// error, warning oder info
    pub level: &'static str,
    pub code: &'static str,
    pub title: String,
    pub detail: String,
    pub files: Vec<(i64, String)>,
    pub rule: Option<i64>,
    /// Beschriftung der Reparatur, falls es eine gibt
    pub fix: Option<&'static str>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub problems: Vec<Problem>,
    pub checked: Vec<String>,
    pub at: i64,
}

fn problem(level: &'static str, code: &'static str, title: String, detail: &str, fix: Option<&'static str>) -> Problem {
    Problem { level, code, title, detail: detail.to_string(), files: vec![], rule: None, fix }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

pub fn run(db: &Connection, deep: bool, progress: &dyn Fn(usize, usize)) -> Result<Report> {
    let mut report = Report { at: crate::now_ms(), ..Default::default() };
    let problems = &mut report.problems;

    // Aufbau der Datenbankdatei
    let damage: Vec<String> = db.prepare("PRAGMA integrity_check(20)")?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    if damage != ["ok"] {
        problems.push(problem("error", "integrity", "Die Datenbankdatei ist beschädigt".into(),
            &format!("{} Eine Sicherung lässt sich unter Einstellungen zurückspielen.", damage.join("; ")), None));
    }
    report.checked.push("Aufbau der Datenbankdatei".into());

    // Verweise
    let broken = db.prepare("PRAGMA foreign_key_check")?.query_map([], |_| Ok(()))?.count();
    if broken > 0 {
        problems.push(problem("error", "references", count(broken, "Zuordnung zeigt ins Leere", "Zuordnungen zeigen ins Leere"),
            "Sie verweisen auf Dateien, Tags, Ordner oder Kategorien, die es nicht mehr gibt.", Some("Verwaiste Zuordnungen entfernen")));
    }
    let folders: HashMap<i64, Option<i64>> = db.prepare("SELECT id, parent FROM folders")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
    let looped = looped_folders(&folders);
    if !looped.is_empty() {
        problems.push(problem("error", "folder_loop", count(looped.len(), "Ordner enthält sich selbst", "Ordner enthalten sich gegenseitig"),
            "Die Ordner sind deshalb in der Seitenleiste nicht sichtbar.", Some("Auf oberste Ebene setzen")));
    }
    report.checked.push("Verweise zwischen Dateien, Tags, Kategorien und Ordnern".into());

    // Regeln
    let ids = |table: &str| -> Result<HashSet<i64>> {
        Ok(db.prepare(&format!("SELECT id FROM {table}"))?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
    };
    let (tags, categories, folder_ids, fields) = (ids("tags")?, ids("categories")?, ids("folders")?, ids("fields")?);
    let rules: Vec<(i64, String)> = db.prepare("SELECT id, body FROM rules")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, body) in rules {
        let mut add = |level, title: String, detail: &str| {
            let mut entry = problem(level, "rule", title, detail, None);
            entry.rule = Some(id);
            problems.push(entry);
        };
        let Ok(rule) = serde_json::from_str::<Rule>(&body) else {
            add("error", format!("Regel {id} ist nicht lesbar"), "Lösche sie und lege sie neu an.");
            continue;
        };
        let name = &rule.name;
        if rule.conditions.is_empty() { add("warning", format!("Regel „{name}“ hat keine Bedingung"), "Sie trifft auf keine Datei zu."); }
        if rule.actions.is_empty() { add("warning", format!("Regel „{name}“ hat keine Aktion"), "Sie bewirkt nichts."); }
        for c in &rule.conditions {
            let numeric = ["size", "modified", "created"].contains(&c.field.as_str());
            if c.field.strip_prefix("field:").is_some_and(|id| id.parse().is_ok_and(|id| !fields.contains(&id))) {
                add("warning", format!("Regel „{name}“ prüft ein gelöschtes Feld"), "Diese Bedingung trifft nie zu. Wähle ein anderes Feld.");
                break;
            }
            if ["set", "unset", "past"].contains(&c.op.as_str()) { continue; }
            if c.value.trim().is_empty() || (numeric && c.value.trim().replace(',', ".").parse::<f64>().is_err()) {
                add("warning", format!("Regel „{name}“ hat eine unvollständige Bedingung"), "Eine Bedingung ohne gültigen Wert trifft nie zu.");
                break;
            }
        }
        let missing = rule.actions.iter().any(|a| match a.kind.as_str() {
            "tag" => a.target.is_none_or(|t| !tags.contains(&t)),
            "category" => a.target.is_none_or(|t| !categories.contains(&t)),
            "folder" => a.target.is_none_or(|t| !folder_ids.contains(&t)),
            _ => false,
        });
        if missing { add("warning", format!("Regel „{name}“ hat eine Aktion ohne Ziel"), "Wähle Tag, Kategorie oder Ordner neu aus."); }
    }
    report.checked.push("Regeln".into());

    // Volltextindex
    let stray: i64 = db.query_row("SELECT count(*) FROM fts WHERE rowid NOT IN (SELECT id FROM files)", [], |r| r.get(0))?;
    let lost: i64 = db.query_row("SELECT count(*) FROM files WHERE indexed = 1 AND id NOT IN (SELECT rowid FROM fts)", [], |r| r.get(0))?;
    let fts_ok = db.execute("INSERT INTO fts(fts) VALUES ('integrity-check')", []).is_ok();
    if stray + lost > 0 || !fts_ok {
        problems.push(problem("error", "index", "Der Suchindex passt nicht zur Datenbank".into(),
            "Die Inhaltssuche kann deshalb Treffer auslassen.", Some("Suchindex neu aufbauen")));
    }
    report.checked.push("Suchindex".into());

    // Abgleich mit der Festplatte
    let sources: Vec<String> = db.prepare("SELECT path FROM sources")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let disk = scan::scan(&sources);
    for path in &disk.unreadable {
        problems.push(problem("warning", "source", format!("Speicherort „{}“ ist nicht erreichbar", crate::file_name(path)),
            "Das Laufwerk fehlt oder macOS verweigert den Zugriff (Systemeinstellungen, Datenschutz & Sicherheit, Dateien und Ordner).", None));
    }
    struct Known { id: i64, path: String, size: i64, modified: i64, inode: i64, created: i64, missing: i64, hash: Option<String>, cloud: bool }
    let known: Vec<Known> = db.prepare("SELECT id, path, size, modified, inode, missing, hash, cloud, created FROM files")?
        .query_map([], |r| Ok(Known { id: r.get(0)?, path: r.get(1)?, size: r.get(2)?, modified: r.get(3)?, inode: r.get(4)?,
            missing: r.get(5)?, hash: r.get(6)?, cloud: r.get(7)?, created: r.get(8)? }))?.collect::<Result<_, _>>()?;
    let on_disk: HashMap<&str, &scan::Found> = disk.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let paths: HashSet<&str> = known.iter().map(|k| k.path.as_str()).collect();
    // Kennung und Erstellzeit zusammen, weil Dateisysteme Kennungen wiederverwenden.
    let fresh: HashMap<(i64, i64), &str> = disk.files.iter().filter(|f| !paths.contains(f.path.as_str())).map(|f| ((f.inode, f.created), f.path.as_str())).collect();
    let (mut gone, mut moved, mut changed, mut detached) = (vec![], vec![], vec![], 0);
    for k in &known {
        if k.missing == 2 { detached += 1; continue; }
        // Abgewählter Dateityp
        if k.missing == crate::engine::types::HIDDEN { continue; }
        if disk.unreadable.iter().any(|dir| crate::is_inside(&k.path, dir)) { continue; }
        match on_disk.get(k.path.as_str()) {
            None => match fresh.get(&(k.inode, k.created)) {
                Some(path) => moved.push((k.id, format!("{} → {path}", k.path))),
                None => gone.push((k.id, k.path.clone())),
            },
            Some(f) if f.size != k.size || f.modified != k.modified => changed.push((k.id, k.path.clone())),
            _ => {}
        }
    }
    let new = fresh.len().saturating_sub(moved.len());
    let mut with_files = |level, code, title, detail: &str, fix, files: Vec<(i64, String)>| {
        if !files.is_empty() { problems.push(Problem { files, ..problem(level, code, title, detail, fix) }); }
    };
    with_files("warning", "missing", count(gone.len(), "Datei fehlt", "Dateien fehlen"),
        "Sie wurden gelöscht oder an einen Ort verschoben, den DocZilla nicht kennt. Tags und Notizen sind noch gespeichert.",
        Some("Einträge aus der Datenbank entfernen"), gone);
    with_files("warning", "moved", count(moved.len(), "Datei wurde verschoben", "Dateien wurden verschoben"),
        "DocZilla hat sie am neuen Ort wiedererkannt.", Some("Neue Speicherorte übernehmen"), moved);
    with_files("info", "changed", count(changed.len(), "Datei hat sich geändert", "Dateien haben sich geändert"),
        "Größe oder Änderungsdatum weichen von der Datenbank ab.", Some("Neu einlesen"), changed);
    if new > 0 {
        problems.push(problem("info", "new", count(new, "Datei ist noch nicht erfasst", "Dateien sind noch nicht erfasst"),
            "Sie liegen in deinen Speicherorten, stehen aber noch nicht in der Datenbank.", Some("Neu einlesen")));
    }
    if detached > 0 {
        problems.push(problem("info", "detached", count(detached, "Eintrag gehört zu einem entfernten Speicherort", "Einträge gehören zu entfernten Speicherorten"),
            "Tags und Notizen bleiben erhalten, falls du den Speicherort wieder hinzufügst.", Some("Endgültig aus der Datenbank entfernen")));
    }
    report.checked.push(format!("{} Dateien auf der Festplatte", disk.files.len()));

    // Prüfsummen: findet Dateien, deren Inhalt sich ohne neues Änderungsdatum verändert hat.
    if deep {
        let todo: Vec<&Known> = known.iter().filter(|k| k.missing == 0 && !k.cloud
            && on_disk.get(k.path.as_str()).is_some_and(|f| f.modified == k.modified && f.size == k.size)).collect();
        let mut silent = vec![];
        for (done, k) in todo.iter().enumerate() {
            if done % 25 == 0 { progress(done, todo.len()); }
            let Some(hash) = hash_file(Path::new(&k.path)) else { continue };
            match &k.hash {
                Some(old) if *old != hash => silent.push((k.id, k.path.clone())),
                Some(_) => {}
                None => { db.execute("UPDATE files SET hash = ?1 WHERE id = ?2", (&hash, k.id))?; }
            }
        }
        if !silent.is_empty() {
            problems.push(Problem { files: silent.clone(), ..problem("error", "silent", count(silent.len(), "Datei hat unbemerkt anderen Inhalt", "Dateien haben unbemerkt anderen Inhalt"),
                "Der Inhalt ist anders als bei der letzten Prüfung, das Änderungsdatum aber gleich. Vergleiche sie mit einer Sicherung.", Some("Als geprüft übernehmen")) });
        }
        report.checked.push(format!("Prüfsummen von {} Dateien", todo.len()));
    }
    let rank = |level: &str| ["error", "warning", "info"].iter().position(|l| *l == level);
    problems.sort_by_key(|p| rank(p.level));
    Ok(report)
}

pub fn looped_folders(parents: &HashMap<i64, Option<i64>>) -> Vec<i64> {
    parents.keys().copied().filter(|start| {
        let (mut current, mut seen) = (Some(*start), HashSet::new());
        while let Some(id) = current {
            if !seen.insert(id) { return true; }
            current = parents.get(&id).copied().flatten();
        }
        false
    }).collect()
}

pub fn hash_file(path: &Path) -> Option<String> {
    if !path.is_file() { return None; }
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut std::fs::File::open(path).ok()?, &mut hasher).ok()?;
    Some(hasher.finalize().to_hex().to_string())
}
