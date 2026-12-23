//! Zentrale Ablage: Jede Datei muss mit gleichem Inhalt an den alten Ort zurückfinden, auch nach einem Absturz.
use doczilla_core::{check, native, Engine};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, base: PathBuf, engine: Arc<Engine> }

fn start(base: &Path) -> Arc<Engine> { Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap() }

fn lab() -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    for (name, text) in [("Post/Brief.txt", "Brief eins"), ("Alt/Brief.txt", "Brief zwei"), ("Rechnung.txt", "Strom 84 Euro"), ("Tief/er/Ordner/Notiz.md", "# Notiz"),
        ("Projekt/.git/HEAD", "ref"), ("Projekt/liesmich.md", "Projekt")] {
        let path = base.join("Dokumente").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let engine = start(&base);
    engine.add_source(base.join("Dokumente").to_str().unwrap()).unwrap();
    Lab { _temp: temp, base, engine }
}

impl Lab {
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn setup(&self) { self.call("filing_setup", json!({"path": self.base.join("Ablage")})); }
    fn rows(&self) -> Vec<Value> { self.call("query", json!({"query": {"sort": "path"}, "limit": 100}))["rows"].as_array().unwrap().clone() }
    fn id(&self, end: &str) -> i64 {
        self.rows().iter().find(|r| format!("{}/{}", r["dir"].as_str().unwrap(), r["name"].as_str().unwrap()).ends_with(end)).unwrap_or_else(|| panic!("{end}"))["id"].as_i64().unwrap()
    }
    fn plan(&self, entries: Value) -> Vec<Value> { self.call("filing_plan", json!({"entries": entries})).as_array().unwrap().clone() }
    fn all(&self) -> Value { json!(["Post/Brief.txt", "Alt/Brief.txt", "Rechnung.txt", "Notiz.md"].map(|name| json!({"id": self.id(name)}))) }
    /// Führt aus, was die Vorschau gezeigt hat.
    fn run(&self, entries: Value) -> doczilla_core::Result<Value> { self.engine.call("filing_run", &json!({"entries": self.plan(entries)})) }
    fn done(&self) -> Vec<i64> {
        self.call("filing_history", json!({})).as_array().unwrap().iter().flat_map(|b| b["moves"].as_array().unwrap().clone())
            .filter(|m| m["state"] == "erledigt" && m["copy"] == false).map(|m| m["id"].as_i64().unwrap()).collect()
    }
    fn crash_and_restart(&mut self) { self.engine = start(&self.base); self.engine.scan().unwrap(); }
}

/// Pfad, Inode, Größe, Änderungszeit und Prüfsumme aller Dateien
fn fingerprint(dir: &Path) -> BTreeMap<String, String> {
    walkdir::WalkDir::new(dir).into_iter().map(Result::unwrap).filter(|e| e.file_type().is_file()).map(|e| {
        let m = e.path().symlink_metadata().unwrap();
        (e.path().display().to_string(), format!("{} {} {}.{} {:?}", m.ino(), m.len(), m.mtime(), m.mtime_nsec(), check::hash_file(e.path())))
    }).collect()
}

#[test]
fn ohne_einrichtung_ausgeschaltet() {
    let lab = lab();
    let before = fingerprint(&lab.base.join("Dokumente"));
    assert_eq!(lab.call("state", json!({}))["archive"], Value::Null);
    assert!(lab.engine.call("filing_plan", &json!({"entries": lab.all()})).is_err());
    assert!(lab.engine.call("filing_run", &json!({"entries": lab.all()})).is_err());
    lab.setup();
    let source = lab.call("state", json!({}))["sources"].as_array().unwrap().iter().find(|s| s["name"] == "Ablage").unwrap()["id"].clone();
    assert!(lab.engine.call("source_remove", &json!({"id": source})).is_err(), "Ablage bleibt eingelesen, solange sie an ist");
    lab.call("filing_off", json!({}));
    assert!(lab.engine.call("filing_plan", &json!({"entries": lab.all()})).is_err());
    lab.call("source_remove", json!({"id": source}));
    assert_eq!(fingerprint(&lab.base.join("Dokumente")), before);
}

#[test]
fn ablegen_und_zuruecklegen() {
    let lab = lab();
    lab.setup();
    let docs = lab.base.join("Dokumente");
    let before = fingerprint(&docs);
    let bill = lab.id("Rechnung.txt");
    let category = lab.call("category_save", json!({"name": "Strom/Gas", "color": "teal"})).as_i64().unwrap();
    lab.call("assign", json!({"ids": [bill], "category": category, "note": "bezahlt"}));

    let plan = lab.plan(lab.all());
    assert_eq!(fingerprint(&docs), before, "die Vorschau ändert nichts");
    let year = plan[0]["year"].as_i64().unwrap();
    let target = |folder: &str, name: &str| lab.base.join(format!("Ablage/{folder}/{year}/{name}")).display().to_string();
    assert_eq!(plan[0]["to"], target("Ohne Kategorie", "Brief.txt"));
    assert_eq!(plan[1]["to"], target("Ohne Kategorie", "Brief (2).txt"), "gleicher Name im selben Vorgang");
    assert_eq!(plan[2]["to"], target("Strom-Gas", "Rechnung.txt"));

    let result = lab.run(lab.all()).unwrap();
    assert!(result.as_array().unwrap().iter().all(|o| o["ok"] == true), "{result}");
    assert_eq!(lab.id("Strom-Gas/2026/Rechnung.txt".replace("2026", &year.to_string()).as_str()), bill);
    lab.engine.scan().unwrap();
    let item = lab.call("item", json!({"id": bill}));
    assert_eq!((&item["note"], &item["category"]), (&json!("bezahlt"), &json!(category)), "Angaben wandern mit");
    assert_eq!(fingerprint(&docs).len(), 2, "nur das Projekt bleibt");
    assert_eq!(lab.plan(json!([{"id": bill}]))[0]["blocked"], "Liegt schon dort in der Ablage.");

    // Alten Ordner entfernen: Er entsteht beim Zurücklegen neu.
    std::fs::remove_dir_all(docs.join("Tief")).unwrap();
    let back = lab.call("filing_return", json!({"moves": lab.done()}));
    assert!(back.as_array().unwrap().iter().all(|o| o["ok"] == true), "{back}");
    assert_eq!(fingerprint(&docs), before);
    assert_eq!(lab.id("Dokumente/Rechnung.txt"), bill);
    assert!(lab.done().is_empty());
    assert_eq!(lab.call("validate", json!({"deep": false}))["problems"], json!([]));
}

#[test]
fn absturz_an_jeder_stelle() {
    for stop in 0..=4 {
        for back in [false, true] {
            let mut lab = lab();
            lab.setup();
            let docs = lab.base.join("Dokumente");
            let before = fingerprint(&docs);
            let ids: Vec<i64> = lab.all().as_array().unwrap().iter().map(|e| e["id"].as_i64().unwrap()).collect();
            lab.call("assign", json!({"ids": ids, "note": "wichtig"}));
            if back {
                lab.run(lab.all()).unwrap();
                *lab.engine.interrupt.lock().unwrap() = Some(stop);
                assert!(lab.engine.filing_return(lab.done()).is_err());
            } else {
                *lab.engine.interrupt.lock().unwrap() = Some(stop);
                assert!(lab.run(lab.all()).is_err());
            }
            lab.crash_and_restart();
            assert_eq!(lab.done().len(), if back { 4 - stop } else { stop }, "stop {stop} back {back}");
            assert_eq!(lab.rows().len(), 5, "keine Datei fehlt oder erscheint doppelt");
            for id in &ids { assert_eq!(lab.call("item", json!({"id": id}))["note"], "wichtig"); }
            lab.call("filing_return", json!({"moves": lab.done()}));
            assert_eq!(fingerprint(&docs), before, "stop {stop} back {back}");
            lab.crash_and_restart();
            assert_eq!(lab.rows().len(), 5);
        }
    }
}

#[test]
fn ueberschreibt_nie() {
    let lab = lab();
    lab.setup();
    let id = lab.id("Rechnung.txt");
    let plan = lab.plan(json!([{"id": id, "folder": "Strom", "year": 2025, "name": "Strom März.txt"}]));
    let to = PathBuf::from(plan[0]["to"].as_str().unwrap());
    assert!(to.ends_with("Ablage/Strom/2025/Strom März.txt"));
    // Zwischen Vorschau und Bestätigung taucht dort eine andere Datei auf.
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::write(&to, "fremd").unwrap();
    let result = lab.call("filing_run", json!({"entries": plan}));
    assert_eq!(result[0]["ok"], false);
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "fremd");
    assert!(lab.base.join("Dokumente/Rechnung.txt").exists());

    // Die neue Vorschau weicht aus. Beim Zurücklegen ist der alte Ort belegt.
    let result = lab.run(json!([{"id": id, "folder": "Strom", "year": 2025, "name": "Strom März.txt"}])).unwrap();
    assert!(result[0]["to"].as_str().unwrap().ends_with("Strom März (2).txt"));
    std::fs::write(lab.base.join("Dokumente/Rechnung.txt"), "neu").unwrap();
    let back = lab.call("filing_return", json!({"moves": lab.done()}));
    assert_eq!(back[0]["ok"], false);
    assert_eq!(std::fs::read_to_string(lab.base.join("Dokumente/Rechnung.txt")).unwrap(), "neu");
    assert_eq!(lab.done().len(), 1, "bleibt zurücklegbar");
}

#[test]
fn projekte_werden_nur_kopiert_und_eingaben_geprueft() {
    let lab = lab();
    lab.setup();
    let id = lab.id("liesmich.md");
    let before = fingerprint(&lab.base.join("Dokumente"));
    let tag = lab.call("tag_save", json!({"name": "Doku", "color": "teal"})).as_i64().unwrap();
    lab.call("assign", json!({"ids": [id], "add_tags": [tag]}));
    let plan = lab.plan(json!([{"id": id}]));
    assert_eq!(plan[0]["copy"], true);
    assert_eq!(lab.call("filing_run", json!({"entries": plan}))[0]["ok"], true);
    assert_eq!(fingerprint(&lab.base.join("Dokumente")), before);
    assert_eq!(lab.call("query", json!({"query": {"tags": [tag]}, "limit": 10}))["total"], 2, "die Kopie übernimmt den Tag");
    assert!(lab.done().is_empty());

    let bill = lab.id("Rechnung.txt");
    for wrong in [json!({"id": bill, "name": "../Rechnung.txt"}), json!({"id": bill, "name": "Rechnung.exe"}), json!({"id": bill, "name": ".txt"}),
        json!({"id": bill, "folder": "../.."  , "year": 3}), json!({"id": bill, "folder": ""}), json!({"id": bill, "folder": "node_modules"})] {
        assert!(lab.plan(json!([wrong]))[0]["blocked"].is_string(), "{wrong}");
    }
    let odd = lab.plan(json!([{"id": bill, "folder": "../../weg"}]));
    assert!(odd[0]["blocked"].is_string() || !odd[0]["to"].as_str().unwrap().contains("/../"), "{}", odd[0]);

    // Eine Verknüpfung in der Ablage darf nicht nach draußen führen.
    let outside = lab.base.join("Draussen");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, lab.base.join("Ablage/Falle")).unwrap();
    assert_eq!(lab.run(json!([{"id": bill, "folder": "Falle"}])).unwrap()[0]["ok"], false);
    assert!(lab.base.join("Dokumente/Rechnung.txt").exists());
}

#[test]
fn alte_datenbank_wird_erweitert() {
    let lab = lab();
    let path = lab.base.join("Daten/doczilla.sqlite");
    let facts = "DROP TABLE relations; DROP TABLE file_fields; DROP TABLE fields; DROP TABLE letters; ALTER TABLE file_meta DROP COLUMN sender; ALTER TABLE file_meta DROP COLUMN day;";
    let bills = "DROP INDEX files_billed; ALTER TABLE files DROP COLUMN billed; DROP TABLE invoices; DROP TABLE links; DROP TABLE refused;";
    let moves = "ALTER TABLE moves DROP COLUMN part; ALTER TABLE moves DROP COLUMN across; ALTER TABLE moves DROP COLUMN alias;";
    let older = "ALTER TABLE files DROP COLUMN title; ALTER TABLE files DROP COLUMN dated;";
    for back in [format!("{facts} {bills} {older} DROP TABLE moves; PRAGMA user_version = 1;"), format!("{facts} {bills} {moves} {older} PRAGMA user_version = 2;"), format!("{facts} {bills} {moves} PRAGMA user_version = 3;"), format!("{facts} PRAGMA user_version = 4;")] {
        rusqlite::Connection::open(&path).unwrap().execute_batch(&back).unwrap();
        let engine = start(&lab.base);
        assert_eq!(engine.call("filing_history", &json!({})).unwrap(), json!([]));
        assert_eq!(engine.call("query", &json!({"query": {}, "limit": 10})).unwrap()["total"], 5);
    }
}

#[test]
fn lokale_dateien_gelten_nicht_als_cloud() {
    let lab = lab();
    // Fragt auf dem Mac auch das System. Sonst würde alles nur noch kopiert.
    assert!(!native::in_cloud(&lab.base.join("Dokumente/Rechnung.txt")));
    assert!(!native::in_cloud(&lab.base.join("Dokumente")));
    assert!(!native::in_cloud(&lab.base.join("Dokumente/fehlt.txt")));
    assert!(native::in_cloud(Path::new("/Users/x/Library/Mobile Documents/com~apple~CloudDocs/a.pdf")));
    assert!(native::in_cloud(Path::new("/Users/x/Library/CloudStorage/Dropbox/a.pdf")));
}
