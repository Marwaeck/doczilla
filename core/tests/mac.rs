//! Teile, die es nur unter macOS gibt: Finder-Alias, Papierkorb und ein echtes zweites Laufwerk.
#![cfg(target_os = "macos")]
use doczilla_core::{native, Engine};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const TEXT: &str = "Stadtwerke Süd GmbH\nRechnung\nRechnungsnummer: SW-1\nRechnungsdatum: 02.11.2020\nRechnungsbetrag 1.190,00 EUR";

struct Lab { base: PathBuf, engine: Arc<Engine> }

impl Lab {
    fn new(base: &Path, name: &str) -> Lab {
        let base = base.canonicalize().unwrap();
        let docs = base.join("Dokumente");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join(name), TEXT).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_604_300_000);
        std::fs::File::options().write(true).open(docs.join(name)).unwrap().set_modified(old).unwrap();
        let engine = Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap();
        engine.add_source(docs.to_str().unwrap()).unwrap();
        let lab = Lab { base, engine };
        lab.index();
        lab
    }
    fn index(&self) { self.engine.scan().unwrap(); while self.engine.index_batch().unwrap() > 0 {} self.engine.refresh().unwrap(); }
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn rows(&self) -> Vec<Value> { self.call("query", json!({"query": {"scope": "all", "text": "", "sort": "name"}, "limit": 100}))["rows"].as_array().unwrap().clone() }
    fn file(&self, id: i64) -> Value {
        let plan = self.call("filing_plan", json!({"entries": [{"id": id, "alias": true}]}));
        self.call("filing_run", json!({"entries": plan}))[0].clone()
    }
    fn back(&self) -> Value {
        let last = self.call("filing_history", json!({}))[0]["moves"][0]["id"].clone();
        self.call("filing_return", json!({"moves": [last]}))[0].clone()
    }
}

/// Löst den Alias so auf, wie es der Finder tut.
fn resolve(alias: &Path) -> PathBuf {
    use objc2_foundation::{NSString, NSURLBookmarkResolutionOptions, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(alias.to_str().unwrap()));
    let target = NSURL::URLByResolvingAliasFileAtURL_options_error(&url, NSURLBookmarkResolutionOptions::WithoutUI).unwrap();
    PathBuf::from(target.path().unwrap().to_string()).canonicalize().unwrap()
}

/// Ablegen mit Alias und wieder zurück: Inhalt, Änderungszeit und Notiz bleiben.
fn round_trip(lab: &Lab, name: &str, archive: &Path) {
    let old = lab.base.join("Dokumente").join(name);
    let before = old.metadata().unwrap().modified().unwrap();
    let id = lab.rows()[0]["id"].as_i64().unwrap();
    lab.call("assign", json!({"ids": [id], "note": "wichtig"}));
    lab.call("filing_setup", json!({"path": archive}));
    let done = lab.file(id);
    assert_eq!((&done["ok"], &done["copy"], &done["note"]), (&json!(true), &json!(false), &json!("")), "{done}");
    let new = PathBuf::from(done["to"].as_str().unwrap());
    assert!(new.starts_with(archive));
    let unchanged = |path: &Path| { assert_eq!(std::fs::read(path).unwrap(), TEXT.as_bytes()); assert_eq!(path.metadata().unwrap().modified().unwrap(), before); };
    unchanged(&new);

    assert!(old.symlink_metadata().unwrap().is_file(), "ein Finder-Alias, keine symbolische Verknüpfung");
    assert!(native::is_alias(&old) && !native::is_alias(&new));
    assert_eq!(resolve(&old), new.canonicalize().unwrap());
    lab.index();
    let rows = lab.rows();
    assert_eq!(rows.iter().map(|r| r["path"].as_str().unwrap()).collect::<Vec<_>>(), [new.to_str().unwrap()], "der Alias zählt nicht als Dokument");
    assert_eq!(lab.call("item", json!({"id": id}))["note"], "wichtig");

    let back = lab.back();
    assert_eq!(back["ok"], true, "{back}");
    assert!(!native::is_alias(&old) && !new.exists());
    unchanged(&old);
    lab.index();
    assert_eq!(lab.rows().len(), 1);
    assert_eq!(lab.call("item", json!({"id": id}))["note"], "wichtig");
}

#[test]
fn alias_und_ablage() {
    let temp = tempfile::tempdir().unwrap();
    let lab = Lab::new(temp.path(), "Strom.txt");
    round_trip(&lab, "Strom.txt", &lab.base.join("Ablage"));
}

/// Braucht ein eigenes Image und benutzt den echten Papierkorb, läuft deshalb nur auf Wunsch:
/// DOCZILLA_TEST_IMAGE ist die Image-Datei, DOCZILLA_TEST_ORDNER ein neuer, leerer Ordner.
#[test]
fn echtes_laufwerk() {
    let (Some(image), Some(base)) = (std::env::var_os("DOCZILLA_TEST_IMAGE"), std::env::var_os("DOCZILLA_TEST_ORDNER")) else { return };
    let base = PathBuf::from(base);
    let attach = || {
        let out = Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse"]).arg(&image).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        PathBuf::from(text.lines().find_map(|line| line.split('\t').map(str::trim).find(|part| part.starts_with("/Volumes/"))).unwrap_or_else(|| panic!("{text}")))
    };
    // Spotlight kann ein frisch eingehängtes Laufwerk kurz festhalten. Erzwungen wird nichts.
    let detach = |volume: &Path| {
        let tries: Vec<String> = (0..20).map_while(|n| {
            if n > 0 { std::thread::sleep(std::time::Duration::from_millis(500)); }
            let out = Command::new("/usr/bin/hdiutil").arg("detach").arg(volume).output().unwrap();
            (!out.status.success() && volume.exists()).then(|| String::from_utf8_lossy(&out.stderr).into_owned())
        }).collect();
        if !tries.is_empty() { println!("Aushängen brauchte weitere Versuche: {tries:?}"); }
        assert!(!volume.exists(), "{tries:?}");
    };
    let volume = attach();
    let name = format!("DocZilla-Wegwerfdatei-{}.txt", std::process::id());
    let lab = Lab::new(&base, &name);
    assert_ne!(volume.metadata().unwrap().dev(), lab.base.metadata().unwrap().dev());
    let archive = volume.join("Ablage");
    round_trip(&lab, &name, &archive);
    // Das zweite Mal bleibt die Datei auf dem Laufwerk, dann wird es ausgehängt.
    let id = lab.rows()[0]["id"].as_i64().unwrap();
    assert_eq!(lab.file(id)["ok"], true);
    std::fs::write(lab.base.join("Dokumente/Zweite.txt"), "zwei").unwrap();
    lab.index();
    let second = lab.rows().iter().find(|r| r["name"] == "Zweite.txt").unwrap()["id"].as_i64().unwrap();
    detach(&volume);
    assert!(!volume.exists());
    let refused = lab.engine.call("filing_plan", &json!({"entries": [{"id": second}]})).unwrap_err().to_string();
    let back = lab.back();
    assert!(refused.contains("Ist das Laufwerk angeschlossen?"), "{refused}");
    assert_eq!((&back["ok"], &back["note"]), (&json!(false), &json!("Das Laufwerk mit der Datei ist nicht angeschlossen.")));
    assert!(!volume.exists(), "unter /Volumes darf nichts entstehen");
    assert!(lab.base.join("Dokumente/Zweite.txt").exists());
    assert_eq!(attach(), volume);
    let back = lab.back();
    assert_eq!(back["ok"], true, "{back}");
    assert_eq!(std::fs::read(lab.base.join("Dokumente").join(&name)).unwrap(), TEXT.as_bytes());
    detach(&volume);
}
