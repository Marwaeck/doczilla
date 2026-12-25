//! Dateitypen abwählen
use doczilla_core::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, docs: PathBuf, engine: Arc<Engine> }

fn lab() -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let docs = base.join("Dokumente");
    std::fs::create_dir_all(&docs).unwrap();
    for (name, text) in [("Miete.txt", "Miete Juni"), ("Notiz.md", "Miete notiert"), ("Skript.py", "miete = 1"), ("Seite.html", "<p>Miete</p>"), ("Ohne", "x")] { std::fs::write(docs.join(name), text).unwrap(); }
    let engine = Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap();
    engine.add_source(docs.to_str().unwrap()).unwrap();
    let lab = Lab { _temp: temp, docs, engine };
    lab.index();
    lab
}

impl Lab {
    fn index(&self) { while self.engine.index_batch().unwrap() > 0 {} self.engine.refresh().unwrap(); }
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn rows(&self, scope: &str, text: &str) -> Vec<Value> { self.call("lookup", json!({"query": {"scope": scope, "text": text, "sort": "name"}, "limit": 100})).as_array().unwrap().clone() }
    fn names(&self, scope: &str, text: &str) -> Vec<String> { self.rows(scope, text).iter().map(|r| r["name"].as_str().unwrap().into()).collect() }
    fn id(&self, name: &str) -> i64 { self.rows("all", "").iter().find(|r| r["name"] == name).unwrap()["id"].as_i64().unwrap() }
    fn kind(&self, name: &str, on: bool) { self.call("type_set", json!({"kind": name, "ext": null, "on": on})); }
    fn ext(&self, name: &str, on: bool) { self.call("type_set", json!({"kind": null, "ext": name, "on": on})); }
    fn problems(&self) -> Vec<String> { self.call("validate", json!({"deep": false}))["problems"].as_array().unwrap().iter().map(|p| p["code"].as_str().unwrap().into()).collect() }
}

#[test]
fn abgewaehlte_typen_verschwinden_und_kommen_vollstaendig_zurueck() {
    let lab = lab();
    let id = lab.id("Skript.py");
    let tag = lab.call("tag_save", json!({"id": null, "name": "Wichtig", "color": "red"})).as_i64().unwrap();
    lab.call("assign", json!({"ids": [id], "add_tags": [tag], "favorite": true, "label": "x"}));
    lab.kind("code", false);
    assert_eq!(lab.names("all", ""), ["Miete.txt", "Notiz.md", "Ohne"]);
    assert_eq!(lab.names("all", "miete"), ["Miete.txt", "Notiz.md"]);
    let state = lab.call("state", json!({}));
    assert_eq!((&state["counts"]["all"], &state["counts"]["favorites"], &state["counts"]["missing"], &state["kinds"]["code"]), (&json!(3), &json!(0), &json!(0), &Value::Null));
    assert!(lab.engine.call("item", &json!({"id": id})).is_err());

    // Neue Dateien des Typs bleiben draußen, auch nach erneutem Einlesen, und die Prüfung meldet nichts.
    std::fs::write(lab.docs.join("Neu.py"), "miete = 2").unwrap();
    lab.engine.scan().unwrap();
    lab.index();
    assert_eq!(lab.names("all", ""), ["Miete.txt", "Notiz.md", "Ohne"]);
    assert_eq!(lab.problems(), Vec::<String>::new());
    let types = lab.call("types", json!({}));
    let code = types.as_array().unwrap().iter().find(|t| t["kind"] == "code").unwrap();
    assert_eq!((&code["on"], &code["count"]), (&json!(false), &json!(3)));

    lab.kind("code", true);
    lab.index();
    assert_eq!(lab.names("all", "miete"), ["Miete.txt", "Neu.py", "Notiz.md", "Seite.html", "Skript.py"]);
    let row = lab.rows("favorites", "").remove(0);
    assert_eq!((&row["id"], &row["tags"]), (&json!(id), &json!([tag])));
    for name in ["Skript.py", "Seite.html", "Neu.py"] { assert!(lab.docs.join(name).is_file()); }
}

#[test]
fn einzelne_endungen_und_dateien_ohne_endung() {
    let lab = lab();
    lab.ext("md", false);
    lab.ext("", false);
    assert_eq!(lab.names("all", ""), ["Miete.txt", "Seite.html", "Skript.py"]);
    // Umbenannt in einen gewählten Typ erscheint die Datei wieder, mit demselben Eintrag.
    std::fs::rename(lab.docs.join("Notiz.md"), lab.docs.join("Notiz.txt")).unwrap();
    lab.engine.scan().unwrap();
    assert_eq!(lab.names("all", ""), ["Miete.txt", "Notiz.txt", "Seite.html", "Skript.py"]);
    std::fs::rename(lab.docs.join("Miete.txt"), lab.docs.join("Miete.md")).unwrap();
    lab.engine.scan().unwrap();
    assert_eq!(lab.names("all", ""), ["Notiz.txt", "Seite.html", "Skript.py"]);
    lab.ext("md", true);
    lab.ext("", true);
    assert_eq!(lab.names("all", ""), ["Miete.md", "Notiz.txt", "Ohne", "Seite.html", "Skript.py"]);
    assert!(lab.engine.call("type_set", &json!({"kind": "quatsch", "ext": null, "on": false})).is_err());
}

#[test]
fn waehrend_der_abwahl_geloeschte_dateien() {
    let lab = lab();
    lab.call("assign", json!({"ids": [lab.id("Skript.py")], "favorite": true, "label": "x"}));
    lab.kind("code", false);
    std::fs::remove_file(lab.docs.join("Skript.py")).unwrap();
    std::fs::remove_file(lab.docs.join("Seite.html")).unwrap();
    lab.engine.scan().unwrap();
    assert_eq!(lab.names("missing", ""), Vec::<String>::new());
    lab.kind("code", true);
    // Mit eigenen Angaben bleibt der Eintrag als fehlend stehen, ohne verschwindet er.
    assert_eq!(lab.names("missing", ""), ["Skript.py"]);
}
