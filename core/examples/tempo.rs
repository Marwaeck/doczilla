//! Misst Einlesen, Suche und Zuordnung: cargo run --release --example tempo -- ORDNER
use doczilla_core::Engine;
use serde_json::json;
use std::time::Instant;

fn main() {
    let dir = std::env::args().nth(1).expect("Ordner angeben");
    let data = std::env::temp_dir().join(format!("doczilla-tempo-{}", std::process::id()));
    let engine = Engine::open(&data, None, None, Box::new(|_, _| {})).unwrap();
    let time = |name: &str, work: &dyn Fn()| { let start = Instant::now(); work(); println!("{name}: {} ms", start.elapsed().as_millis()); };
    let call = |command: &str, args: serde_json::Value| engine.call(command, &args).unwrap();
    time("Einlesen", &|| engine.add_source(&dir).unwrap());
    time("Texte erfassen", &|| while engine.index_batch().unwrap() > 0 {});
    let tag = call("tag_save", json!({"name": "Test", "color": "teal"}));
    time("Regel anlegen", &|| { call("rule_save", json!({"rule": {"name": "R", "conditions": [{"field": "content", "op": "contains", "value": "Lieferant"}], "actions": [{"kind": "tag", "target": tag}]}})); });
    time("Erneut einlesen", &|| { call("scan", json!({})); });
    time("Übersicht", &|| { call("state", json!({})); });
    time("Suche", &|| { call("query", json!({"query": {"text": "lieferanten 12"}, "limit": 100})); });
    time("Ein Tag vergeben", &|| { let id = call("ids", json!({}))[0].clone(); call("assign", json!({"ids": [id], "favorite": true})); });
    time("Prüfung", &|| { call("validate", json!({"deep": false})); });
    drop(engine);
    let _ = std::fs::remove_dir_all(data);
}
