//! Apple Mail, Vorschläge und Steuerexport
use doczilla_core::Engine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, base: PathBuf, engine: Arc<Engine> }

fn lab(files: &[(&str, &[u8])]) -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("Dokumente")).unwrap();
    for (name, data) in files { write(&base, name, data); }
    let engine = Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap();
    engine.add_source(base.join("Dokumente").to_str().unwrap()).unwrap();
    let lab = Lab { _temp: temp, base, engine };
    lab.index();
    lab
}

fn write(base: &Path, name: &str, data: &[u8]) {
    let path = base.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

impl Lab {
    fn index(&self) { while self.engine.index_batch().unwrap() > 0 {} self.engine.refresh().unwrap(); }
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn rows(&self, scope: &str, text: &str) -> Vec<Value> {
        self.call("query", json!({"query": {"scope": scope, "text": text, "sort": "name"}, "limit": 100}))["rows"].as_array().unwrap().clone()
    }
    fn names(&self, scope: &str, text: &str) -> Vec<String> { self.rows(scope, text).iter().map(|r| r["name"].as_str().unwrap().into()).collect() }
    fn id(&self, name: &str) -> i64 { self.rows("all", "").iter().chain(&self.rows("mail", "")).find(|r| r["name"] == name).unwrap_or_else(|| panic!("{name} fehlt"))["id"].as_i64().unwrap() }
}

fn emlx(subject: &str, part: Option<(&str, &str)>, external: bool) -> Vec<u8> {
    let attachment = part.map_or(String::new(), |(name, text)| format!("--X\r\nContent-Type: text/plain; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n{}\r\n{}\r\n",
        if external { "X-Apple-Content-Length: 40\r\n" } else { "" }, if external { "" } else { text }));
    let mail = format!("From: Stadtwerke <service@stadtwerke.example>\r\nTo: ich@example.org\r\nSubject: {subject}\r\nDate: Mon, 2 Nov 2020 09:30:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"X\"\r\n\r\n--X\r\nContent-Type: text/plain\r\n\r\nGuten Tag, Fernwaerme.\r\n{attachment}--X--\r\n");
    format!("{}\n{mail}<?xml version=\"1.0\"?><plist></plist>", mail.len()).into_bytes()
}

const BOX: &str = "Benutzer/Library/Mail/V10/KONTO/INBOX.mbox/ABC/Data";

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| (e.path().to_path_buf(), std::fs::read(e.path()).unwrap())).collect()
}

#[test]
fn apple_mail_zeigt_nur_nachrichten_mit_anhang() {
    let lab = lab(&[("Dokumente/Brief.txt", b"Hallo")]);
    let put = |name: &str, data: &[u8]| write(&lab.base, &format!("{BOX}/{name}"), data);
    put("Messages/1.emlx", &emlx("Jahresabrechnung", Some(("Abrechnung.txt", "Nachzahlung 84 Euro")), false));
    put("Messages/2.emlx", &emlx("Nur Text", None, false));
    put("3/Messages/3.partial.emlx", &emlx("Grosse Mail", Some(("Vertrag.txt", "")), true));
    put("3/Attachments/3/2/Vertrag.txt", b"Kuendigungsfrist drei Monate");
    put("3/Messages/4.partial.emlx", &emlx("Nicht geladen", Some(("Fehlt.txt", "")), true));
    put("Messages/notiz.txt", b"keine Nachricht");
    write(&lab.base, "Benutzer/Library/Mail/V10/KONTO/Junk.mbox/ABC/Data/Messages/9.emlx", &emlx("Gewinn", Some(("Los.txt", "x")), false));
    write(&lab.base, "Benutzer/Library/Mail/V10/MailData/Envelope.emlx", b"nein");
    let mailbox = lab.base.join("Benutzer/Library/Mail");
    let before = tree(&mailbox);
    lab.engine.add_source(mailbox.to_str().unwrap()).unwrap();
    lab.index();

    assert_eq!(lab.names("mail", ""), ["Grosse Mail", "Jahresabrechnung", "Nicht geladen"]);
    // Beim Blättern bleibt das Postfach unter sich, die Suche findet es, auch im Anhang neben der Nachricht.
    assert_eq!(lab.names("all", ""), ["Brief.txt"]);
    assert_eq!(lab.names("unsorted", ""), ["Brief.txt"]);
    assert_eq!(lab.names("all", "kuendigungsfrist"), ["Grosse Mail"]);
    assert_eq!(lab.names("all", "jahresabrechnung"), ["Jahresabrechnung"]);
    let state = lab.call("state", json!({}));
    assert_eq!((&state["counts"]["all"], &state["counts"]["mail"], &state["counts"]["unsorted"]), (&json!(1), &json!(3), &json!(1)));
    assert!(state["sources"].as_array().unwrap().iter().any(|s| s["name"] == "Apple Mail" && s["mailbox"] == true));
    assert_eq!(lab.rows("mail", "jahresabrechnung")[0]["modified"], json!(1604305800000i64), "Datum der E-Mail, nicht der Datei");

    let (big, open) = (lab.id("Grosse Mail"), lab.id("Nicht geladen"));
    assert_eq!(lab.engine.attachment(big, 0).unwrap(), ("Vertrag.txt".into(), b"Kuendigungsfrist drei Monate".to_vec()));
    assert_eq!(lab.call("preview", json!({"id": big, "attachment": null}))["attachments"][0]["size"], json!(28));
    assert!(lab.engine.attachment(open, 0).is_err());
    assert!(lab.call("preview", json!({"id": open, "attachment": 0}))["reason"].as_str().unwrap().contains("noch nicht geladen"));

    // Das Postfach gehört Apple Mail: kein Verschieben, keine Ablage.
    assert!(lab.engine.move_original(big, &lab.base.join("Dokumente"), false).is_err());
    lab.call("filing_setup", json!({"path": lab.base.join("Ablage")}));
    assert!(lab.call("filing_plan", json!({"entries": [{"id": big}]}))[0]["blocked"].is_string());
    assert_eq!(tree(&mailbox), before);
    assert_eq!(lab.call("validate", json!({"deep": true}))["problems"], json!([]));
}

fn letters() -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for n in 0..5 {
        files.push((format!("Dokumente/a/strom{n}.txt"), format!("Stadtwerke Rechnung Strom Verbrauch Kilowattstunden Zählerstand Abschlag {n}").into_bytes()));
        files.push((format!("Dokumente/b/miete{n}.txt"), format!("Mietvertrag Wohnung Vermieter Kaution Hausordnung Kündigungsfrist {n}").into_bytes()));
    }
    files.push(("Dokumente/c/Urlaub.txt".into(), "Wanderung Alpen Hütte Gipfel Rucksack".as_bytes().to_vec()));
    files
}

#[test]
fn vorschlaege_lernen_aus_der_eigenen_ordnung() {
    let files = letters();
    let lab = lab(&files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect::<Vec<_>>());
    assert_eq!(lab.call("suggest_all", json!({}))["files"], json!([]), "ohne Vorbilder keine Vorschläge");
    let categories = lab.call("state", json!({}))["categories"].clone();
    let category = |name: &str| categories.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].clone();
    let tag = lab.call("tag_save", json!({"id": null, "name": "Energie", "color": "teal"}));
    for n in 0..3 {
        lab.call("assign", json!({"ids": [lab.id(&format!("strom{n}.txt"))], "category": category("Rechnungen"), "add_tags": [tag]}));
        lab.call("assign", json!({"ids": [lab.id(&format!("miete{n}.txt"))], "category": category("Verträge")}));
    }
    let hint = lab.call("suggest", json!({"id": lab.id("strom3.txt")}));
    assert_eq!((&hint["category"], &hint["tags"]), (&category("Rechnungen"), &json!([tag])));
    assert!(hint["like"][0].as_str().unwrap().starts_with("strom"));
    assert_eq!(lab.call("suggest", json!({"id": lab.id("miete4.txt")}))["category"], category("Verträge"));
    assert_eq!(lab.call("suggest", json!({"id": lab.id("Urlaub.txt")})), json!({"category": null, "tags": [], "like": []}), "Unbekanntes bleibt ohne Vorschlag");
    let all = lab.call("suggest_all", json!({}));
    assert_eq!(all["files"].as_array().unwrap().len(), 4);

    // Abgelehntes kommt nicht wieder, und Rückgängig holt es zurück.
    let id = lab.id("strom3.txt");
    lab.call("assign", json!({"ids": [id], "refuse_tags": [tag]}));
    assert_eq!(lab.call("suggest", json!({"id": id}))["tags"], json!([]));
    lab.call("undo", json!({}));
    assert_eq!(lab.call("suggest", json!({"id": id}))["tags"], json!([tag]));
    lab.call("assign", json!({"ids": [id], "category": null}));
    assert_eq!(lab.call("suggest", json!({"id": id}))["category"], json!(null));
}

#[test]
fn steuerexport_packt_belege_und_tabelle() {
    let lab = lab(&[("Dokumente/a/Rechnung 2020.txt", b"eins"), ("Dokumente/b/Rechnung 2020.txt", b"zwei"), ("Dokumente/=SUMME(1)_2020-03-01.txt", b"drei"),
        ("Dokumente/Rechnung 2019.txt", b"alt"), ("Dokumente/Foto 2020.txt", b"privat"), ("Dokumente/weg 2020.txt", b"weg"), ("Dokumente/Post.eml", &emlx("x", Some(("Beleg.txt", "Inhalt des Belegs")), false)[4..])]);
    let state = lab.call("state", json!({}));
    let category = state["categories"].as_array().unwrap().iter().find(|c| c["name"] == "Rechnungen").unwrap()["id"].clone();
    let tag = lab.call("tag_save", json!({"id": null, "name": "Steuer", "color": "teal"}));
    let ids: Vec<i64> = lab.rows("all", "").iter().filter(|r| !["Foto 2020.txt", "Post.eml"].contains(&r["name"].as_str().unwrap())).map(|r| r["id"].as_i64().unwrap()).collect();
    lab.call("assign", json!({"ids": ids, "category": category}));
    lab.call("assign", json!({"ids": [lab.id("Post.eml")], "add_tags": [tag], "note": "Zeile 1\nmit \"Zitat\"; Ende"}));
    let plan = lab.call("tax_plan", json!({"year": 2020, "categories": [category], "tags": []}));
    let chosen: Vec<i64> = plan["files"].as_array().unwrap().iter().map(|f| f["id"].as_i64().unwrap()).collect();
    assert_eq!(chosen.len(), 4);
    assert!(plan["years"].as_array().unwrap().contains(&json!({"year": 2019, "count": 1})));

    std::fs::remove_file(lab.base.join("Dokumente/weg 2020.txt")).unwrap();
    let before = tree(&lab.base.join("Dokumente"));
    let target = lab.base.join("Belege.zip");
    let ids: Vec<i64> = chosen.into_iter().chain([lab.id("Post.eml")]).collect();
    let result = lab.engine.tax_export(&target, 2020, &ids).unwrap();
    assert_eq!((&result["done"], result["skipped"].as_array().unwrap().len()), (&json!(4), 1));
    assert_eq!(tree(&lab.base.join("Dokumente")), before, "Originale unberührt");
    assert!(!lab.base.join("Belege.zip.teil").exists());

    let mut zip = zip::ZipArchive::new(std::fs::File::open(&target).unwrap()).unwrap();
    let mut content = BTreeMap::new();
    for i in 0..zip.len() { let mut file = zip.by_index(i).unwrap(); let mut data = Vec::new(); file.read_to_end(&mut data).unwrap(); content.insert(file.name().unwrap().to_string(), String::from_utf8_lossy(&data).into_owned()); }
    assert!(content["Belege 2020/Übersicht 2020.pdf"].starts_with("%PDF"));
    let mut same = [content["Belege 2020/Rechnungen/Rechnung 2020.txt"].as_str(), content["Belege 2020/Rechnungen/Rechnung 2020 (2).txt"].as_str()];
    same.sort();
    assert_eq!(same, ["eins", "zwei"]);
    assert_eq!(content["Belege 2020/Ohne Kategorie/Post - Beleg.txt"].trim(), "Inhalt des Belegs");
    assert!(content["Belege 2020/Ohne Kategorie/Post.eml"].contains("From: Stadtwerke"));
    assert!(!content.keys().any(|k| k.contains("Foto") || k.contains("2019") || k.contains("weg")));
    let table = &content["Belege 2020/Übersicht 2020.csv"];
    assert!(table.contains("\"'=SUMME(1)_2020-03-01.txt\""), "keine Formel aus Dateinamen");
    assert!(table.contains("mit \"\"Zitat\"\"; Ende"));
    assert!(table.lines().any(|l| l.contains("weg 2020") && !l.ends_with("\"\"")), "Fehlendes steht mit Grund da");
}

#[test]
fn steuerexport_setzt_umlaute_zusammen() {
    // "u" und "ü" als zwei Zeichen, wie macOS sie oft speichert
    let lab = lab(&[("Dokumente/a/Gebu\u{308}hr 2020.txt", b"eins"), ("Dokumente/b/Geb\u{fc}hr 2020.txt", b"zwei")]);
    let ids: Vec<i64> = lab.rows("all", "").iter().map(|r| r["id"].as_i64().unwrap()).collect();
    let target = lab.base.join("Belege.zip");
    lab.engine.tax_export(&target, 2020, &ids).unwrap();
    let zip = zip::ZipArchive::new(std::fs::File::open(&target).unwrap()).unwrap();
    let mut names: Vec<String> = zip.file_names().map(|name| name.unwrap().to_string()).filter(|name| name.ends_with(".txt")).collect();
    names.sort();
    assert_eq!(names, ["Belege 2020/Ohne Kategorie/Geb\u{fc}hr 2020 (2).txt", "Belege 2020/Ohne Kategorie/Geb\u{fc}hr 2020.txt"]);
}
