//! Rechnungsdaten, Steuerübersicht, Fristen und die erweiterte Ablage
use doczilla_core::{extract, native, Engine};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, base: PathBuf, engine: Arc<Engine> }

fn start(base: &Path) -> Arc<Engine> { Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap() }

fn write(base: &Path, name: &str, data: &[u8]) {
    let path = base.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

fn lab(files: &[(&str, &[u8])]) -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("Dokumente")).unwrap();
    for (name, data) in files { write(&base, name, data); }
    let engine = start(&base);
    engine.add_source(base.join("Dokumente").to_str().unwrap()).unwrap();
    if base.join("Benutzer/Library/Mail").exists() { engine.add_source(base.join("Benutzer/Library/Mail").to_str().unwrap()).unwrap(); }
    let lab = Lab { _temp: temp, base, engine };
    lab.index();
    lab
}

impl Lab {
    fn index(&self) { while self.engine.index_batch().unwrap() > 0 {} self.engine.refresh().unwrap(); }
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn query(&self, scope: &str, text: &str) -> Value { self.call("query", json!({"query": {"scope": scope, "text": text, "sort": "name"}, "limit": 100})) }
    fn names(&self, scope: &str, text: &str) -> Vec<String> { self.query(scope, text)["rows"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().into()).collect() }
    fn id(&self, name: &str) -> i64 {
        [self.query("all", ""), self.query("mail", "")].iter().flat_map(|q| q["rows"].as_array().unwrap().clone()).find(|r| r["name"] == name).unwrap_or_else(|| panic!("{name} fehlt"))["id"].as_i64().unwrap()
    }
    fn bill(&self, id: i64) -> Value { self.call("item", json!({"id": id}))["invoice"].clone() }
    fn setup(&self, path: &Path) { self.call("filing_setup", json!({"path": path})); }
    fn plan(&self, entries: Value) -> Vec<Value> { self.call("filing_plan", json!({"entries": entries})).as_array().unwrap().clone() }
    fn file(&self, entries: Value) -> Vec<Value> { self.call("filing_run", json!({"entries": self.plan(entries)})).as_array().unwrap().clone() }
    fn done(&self) -> Vec<Value> { self.call("filing_history", json!({})).as_array().unwrap().iter().flat_map(|b| b["moves"].as_array().unwrap().clone()).collect() }
    fn back(&self) -> Vec<Value> { self.call("filing_return", json!({"moves": self.done().iter().map(|m| m["id"].clone()).collect::<Vec<_>>()})).as_array().unwrap().clone() }
}

fn mail(subject: &str, body: &str, part: Option<(&str, &str)>) -> Vec<u8> {
    let attachment = part.map_or(String::new(), |(name, text)| format!("--X\r\nContent-Type: text/plain; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{text}\r\n"));
    let mail = format!("From: Musikdienst <service@musik.example>\r\nTo: ich@example.org\r\nSubject: {subject}\r\nDate: Mon, 2 Nov 2020 09:30:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"X\"\r\n\r\n--X\r\nContent-Type: text/plain\r\n\r\n{body}\r\n{attachment}--X--\r\n");
    format!("{}\n{mail}<?xml version=\"1.0\"?><plist></plist>", mail.len()).into_bytes()
}

const BOX: &str = "Benutzer/Library/Mail/V10/KONTO/INBOX.mbox/ABC/Data/Messages";
const STROM: &[u8] = "Stadtwerke Süd GmbH\nRechnung\nRechnungsnummer: SW-1\nRechnungsdatum: 02.11.2020\nRechnungsbetrag 1.190,00 EUR\nZahlbar bis 16.11.2020".as_bytes();

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| (e.path().to_path_buf(), std::fs::read(e.path()).unwrap())).collect()
}

#[test]
fn rechnungen_aus_dateien_und_allen_mails() {
    let post = |n: u8| format!("{BOX}/{n}.emlx");
    let lab = lab(&[("Dokumente/Strom.txt", STROM), ("Dokumente/Brief.txt", b"Hallo"),
        (&post(1), &mail("Ihre Rechnung", "Rechnungsnummer 77\r\nGesamtbetrag 9,99 EUR", None)),
        (&post(2), &mail("Gruss aus Rom", "Schoen hier", None)),
        (&post(3), &mail("Abrechnung", "Anbei.", Some(("Beleg.txt", "Rechnungsnummer: SW-1\nRechnungsbetrag 1.190,00 EUR"))))]);
    let before = tree(&lab.base.join("Benutzer"));
    // Eine Rechnung, die nur im Text der E-Mail steht, erscheint. Andere Post ohne Anhang bleibt verborgen.
    assert_eq!(lab.names("invoices", ""), ["Abrechnung", "Ihre Rechnung", "Strom.txt"]);
    assert_eq!(lab.names("mail", ""), ["Abrechnung", "Ihre Rechnung"]);
    let strom = lab.id("Strom.txt");
    assert_eq!(lab.bill(strom), json!({"sender": "Stadtwerke Süd GmbH", "number": "SW-1", "date": "2020-11-02", "cents": 119000, "currency": "EUR", "payable": "2020-11-16"}));
    assert_eq!(lab.bill(lab.id("Ihre Rechnung"))["sender"], "Musikdienst");
    assert_eq!(lab.names("all", "betrag:>1000"), ["Abrechnung", "Strom.txt"]);
    assert_eq!(lab.names("all", "absender:stadtwerke"), ["Strom.txt"]);
    assert_eq!(lab.query("invoices", "")["sums"], json!({"EUR": 2 * 119_000 + 999}));

    // Eigene Angaben bleiben, auch wenn sich die Datei ändert.
    lab.call("invoice_save", json!({"id": strom, "invoice": {"sender": "Strom Süd", "cents": 5000}}));
    write(&lab.base, "Dokumente/Strom.txt", &[STROM, b"\nNachtrag"].concat());
    lab.engine.scan().unwrap();
    lab.index();
    assert_eq!((&lab.bill(strom)["sender"], &lab.bill(strom)["cents"], &lab.bill(strom)["currency"]), (&json!("Strom Süd"), &json!(5000), &json!("EUR")));
    lab.call("invoice_save", json!({"id": strom, "invoice": {}}));
    assert_eq!(lab.names("invoices", ""), ["Abrechnung", "Ihre Rechnung"], "keine Rechnung");
    lab.call("invoice_reset", json!({"id": strom}));
    lab.index();
    assert_eq!(lab.bill(strom)["cents"], 119_000);
    assert!(lab.engine.call("invoice_save", &json!({"id": strom, "invoice": {"date": "2020-02-31"}})).is_err());

    // Regeln können Absender und Betrag prüfen.
    let category = lab.call("state", json!({}))["categories"][0]["id"].clone();
    let rule = |field: &str, op: &str, value: &str| json!({"name": "R", "enabled": true, "all": true, "conditions": [{"field": field, "op": op, "value": value}], "actions": [{"kind": "category", "target": category}]});
    let count = |rule: Value| lab.call("rule_preview", json!({"rule": rule}));
    assert_eq!(count(rule("amount", "greater", "1000"))["total"], 2);
    assert_eq!(count(rule("sender", "contains", "musik"))["total"], 2);

    // Steuer: Die gesicherte Datei zählt, die E-Mail mit derselben Rechnung ist als doppelt markiert.
    let plan = lab.call("tax_plan", json!({"year": 2020, "categories": [], "tags": [], "invoices": true}));
    let files = plan["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files.iter().filter(|f| !f["twin"].is_null()).map(|f| f["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Abrechnung"]);
    assert!(files.iter().all(|f| f["year_from"] == "invoice" || f["name"] != "Strom.txt"));
    let target = lab.base.join("Übersicht.pdf");
    let ids: Vec<i64> = files.iter().filter(|f| f["twin"].is_null()).map(|f| f["id"].as_i64().unwrap()).collect();
    lab.engine.tax_pdf(&target, 2020, &ids).unwrap();
    let text = extract::pdf_text(&target).unwrap();
    for wanted in ["Steuerübersicht 2020", "Stadtwerke Süd GmbH", "SW-1", "1.190,00 €", "1.199,99 €", "02.11.2020", "Seite 1 von 1"] { assert!(text.contains(wanted), "{wanted} fehlt in {text}"); }
    assert_eq!(tree(&lab.base.join("Benutzer")), before, "Postfach unberührt");
}

#[test]
fn alte_bestaende_werden_nachgelesen() {
    let lab = lab(&[("Dokumente/Strom.txt", STROM)]);
    let db = rusqlite::Connection::open(lab.base.join("Daten/doczilla.sqlite")).unwrap();
    db.execute_batch("DELETE FROM invoices; UPDATE files SET billed=0;").unwrap();
    lab.index();
    assert_eq!(lab.names("invoices", ""), ["Strom.txt"]);
}

#[test]
fn grosse_uebersicht_bricht_seiten_um() {
    let files: Vec<(String, Vec<u8>)> = (0..90).map(|n| (format!("Dokumente/R{n:02}.txt"), format!("Łódź Handel GmbH & Söhne mit einem sehr langen Namen für diese Spalte\nRechnungsnummer: N-{n}\nRechnungsdatum: 03.03.2021\nRechnungsbetrag {n},10 EUR").into_bytes())).collect();
    let lab = lab(&files.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect::<Vec<_>>());
    let ids: Vec<i64> = lab.query("all", "")["rows"].as_array().unwrap().iter().map(|r| r["id"].as_i64().unwrap()).collect();
    let target = lab.base.join("alles.pdf");
    lab.engine.tax_pdf(&target, 2021, &ids).unwrap();
    let text = extract::pdf_text(&target).unwrap();
    for n in 0..90 { assert!(text.contains(&format!("N-{n}")), "Zeile {n}"); }
    assert!(text.contains("4.014,00 €"));
    if let Ok(copy) = std::env::var("PDF_KOPIE") { std::fs::copy(&target, copy).unwrap(); }
}

#[test]
fn erinnerungen_an_offene_fristen() {
    let lab = lab(&[("Dokumente/a.txt", b"a"), ("Dokumente/b.txt", b"b")]);
    let day = |n: u64| (chrono::Local::now().date_naive() + chrono::Days::new(n)).to_string();
    lab.call("assign", json!({"ids": [lab.id("a.txt")], "due": day(10)}));
    lab.call("assign", json!({"ids": [lab.id("b.txt")], "due": day(1)}));
    let list = lab.engine.reminders();
    assert_eq!(list.iter().map(|r| (r.at[..10].to_string(), r.title.as_str())).collect::<Vec<_>>(), [(day(1), "Heute fällig"), (day(7), "Fällig in 3 Tagen"), (day(10), "Heute fällig")]);
    lab.call("setting", json!({"key": "remind", "value": 0}));
    assert_eq!(lab.engine.reminders().len(), 2);
    lab.call("setting", json!({"key": "remind", "value": false}));
    assert!(lab.engine.reminders().is_empty());
}

#[test]
fn anhang_ablegen_und_vorschlaege() {
    let lab = lab(&[("Dokumente/Strom.txt", STROM), ("Dokumente/Brief.txt", b"Hallo"),
        (&format!("{BOX}/3.emlx"), &mail("Abrechnung", "Anbei.", Some(("Beleg.txt", "Rechnungsnummer: 5\nRechnungsbetrag 5,00 EUR\nRechnungsdatum: 01.02.2019"))))]);
    let before = tree(&lab.base.join("Benutzer"));
    let category = lab.call("state", json!({}))["categories"].as_array().unwrap().iter().find(|c| c["name"] == "Rechnungen").unwrap()["id"].clone();
    let (strom, post) = (lab.id("Strom.txt"), lab.id("Abrechnung"));
    lab.call("rule_save", json!({"rule": {"name": "Ablage", "enabled": true, "all": true, "conditions": [{"field": "amount", "op": "greater", "value": "1"}], "actions": [{"kind": "category", "target": category}, {"kind": "archive", "target": null}]}}));
    assert!(lab.names("filing", "").is_empty(), "ohne Ablage keine Vorschläge");
    let archive = lab.base.join("Ablage");
    lab.setup(&archive);
    assert_eq!(lab.names("filing", ""), ["Abrechnung", "Strom.txt"]);
    assert!(lab.base.join("Dokumente/Strom.txt").exists(), "Regeln bewegen nichts");

    let entries = lab.call("filing_entries", json!({"ids": [post, strom]}));
    assert_eq!(entries, json!([{"id": post, "part": 0}, {"id": strom}]));
    let done = lab.file(json!([entries[0]]));
    assert_eq!((&done[0]["ok"], &done[0]["copy"]), (&json!(true), &json!(true)), "{done:?}");
    let filed = archive.join("Rechnungen/2019/Beleg.txt");
    assert!(std::fs::read_to_string(&filed).unwrap().contains("Rechnungsnummer: 5"));
    assert_eq!(tree(&lab.base.join("Benutzer")), before);
    assert_eq!(lab.call("item", json!({"id": lab.id("Beleg.txt")}))["from_mail"]["name"], "Abrechnung");
    assert_eq!(lab.names("filing", ""), ["Strom.txt"], "Abgelegtes wird nicht mehr vorgeschlagen");
    // Derselbe Anhang noch einmal: als Dublette abgewählt
    let again = &lab.plan(json!([entries[0]]))[0];
    assert_eq!((&again["skip"], &again["twin"]), (&json!(true), &json!(filed)));
    assert!(lab.file(json!([entries[0]])).is_empty());

    lab.call("filing_refuse", json!({"ids": [strom], "on": true}));
    assert!(lab.names("filing", "").is_empty());
    lab.call("filing_refuse", json!({"ids": [strom], "on": false}));
    assert_eq!(lab.names("filing", ""), ["Strom.txt"]);
    assert_eq!(lab.file(json!([{"id": strom}]))[0]["ok"], true);
    // Zurückgelegtes schlägt keine Regel gleich wieder vor.
    lab.back();
    assert!(lab.base.join("Dokumente/Strom.txt").exists());
    assert!(lab.names("filing", "").is_empty());

    // Umlagern, wenn die Kategorie nicht mehr zum Ordner passt
    let other = lab.call("state", json!({}))["categories"].as_array().unwrap().iter().find(|c| c["name"] != "Rechnungen").unwrap().clone();
    let beleg = lab.id("Beleg.txt");
    assert_eq!(lab.call("item", json!({"id": beleg}))["misfit"], Value::Null);
    lab.call("assign", json!({"ids": [beleg], "category": other["id"]}));
    assert_eq!(lab.call("item", json!({"id": beleg}))["misfit"], "Rechnungen");
    assert_eq!(lab.file(json!([{"id": beleg}]))[0]["ok"], true);
    assert!(archive.join(other["name"].as_str().unwrap()).join("2019/Beleg.txt").exists());
    assert_eq!(lab.call("item", json!({"id": beleg}))["misfit"], Value::Null);
}

#[test]
fn anderes_laufwerk_und_alias() {
    // /dev/shm ist unter Linux ein eigenes Dateisystem.
    let Ok(other) = tempfile::tempdir_in("/dev/shm") else { return };
    let lab = lab(&[("Dokumente/a/Strom.txt", STROM), ("Dokumente/Brief.txt", b"Hallo")]);
    if other.path().metadata().unwrap().dev() == lab.base.metadata().unwrap().dev() { return; }
    let docs = lab.base.join("Dokumente");
    let before = tree(&docs);
    let archive = other.path().canonicalize().unwrap().join("Ablage");
    lab.setup(&archive);
    let (strom, brief) = (lab.id("Strom.txt"), lab.id("Brief.txt"));
    lab.call("assign", json!({"ids": [strom], "note": "wichtig"}));

    // Ohne Papierkorb bleibt das Original liegen, und es entsteht nur eine Kopie.
    std::env::remove_var("DOCZILLA_PAPIERKORB");
    let kept = lab.file(json!([{"id": brief}]));
    assert_eq!((&kept[0]["ok"], &kept[0]["copy"]), (&json!(true), &json!(true)), "{kept:?}");
    assert_eq!(tree(&docs), before);

    let bin = lab.base.join("Papierkorb");
    std::env::set_var("DOCZILLA_PAPIERKORB", &bin);
    let plan = lab.plan(json!([{"id": strom, "alias": true}]));
    assert_eq!((&plan[0]["across"], &plan[0]["alias"]), (&json!(true), &json!(true)));
    let done = lab.file(json!([{"id": strom, "alias": true}]));
    assert_eq!((&done[0]["ok"], &done[0]["copy"], &done[0]["note"]), (&json!(true), &json!(false), &json!("")));
    let old = docs.join("a/Strom.txt");
    assert!(native::is_alias(&old));
    assert_eq!(std::fs::read(bin.join("Strom.txt")).unwrap(), STROM);
    lab.engine.scan().unwrap();
    lab.index();
    assert_eq!(lab.names("all", "").iter().filter(|n| *n == "Strom.txt").count(), 1, "der Alias zählt nicht als Datei");
    assert_eq!(lab.call("item", json!({"id": strom}))["note"], "wichtig");

    let back = lab.back();
    assert!(back.iter().all(|o| o["ok"] == true), "{back:?}");
    assert!(!native::is_alias(&old));
    assert_eq!(tree(&docs), before);
    lab.engine.scan().unwrap();
    assert_eq!(lab.call("item", json!({"id": strom}))["note"], "wichtig");

    // Absturz nach dem Kopieren, vor dem Papierkorb: Beide Dateien sind da, das Original gilt weiter.
    let target = lab.plan(json!([{"id": strom}]))[0]["to"].as_str().unwrap().to_string();
    std::fs::create_dir_all(Path::new(&target).parent().unwrap()).unwrap();
    std::fs::copy(&old, &target).unwrap();
    let db = rusqlite::Connection::open(lab.base.join("Daten/doczilla.sqlite")).unwrap();
    db.execute("INSERT INTO moves (batch, label, source, target, copy, file, inode, across, state) VALUES (9999999999999,'x',?1,?2,0,?3,1,1,'geplant')", (old.to_str().unwrap(), &target, strom)).unwrap();
    let engine = start(&lab.base);
    let last = engine.call("filing_history", &json!({})).unwrap()[0]["moves"][0].clone();
    assert_eq!((&last["state"], &last["copy"]), (&json!("erledigt"), &json!(true)), "{last}");
    // Absturz nach dem Papierkorb: Die Datei gilt als verschoben.
    db.execute("UPDATE moves SET state='geplant', copy=0 WHERE batch=9999999999999", []).unwrap();
    std::fs::remove_file(&old).unwrap();
    let engine = start(&lab.base);
    assert_eq!(engine.path_of(strom).unwrap(), Path::new(&target));
}
