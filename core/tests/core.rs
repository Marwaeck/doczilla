use doczilla_core::scan::Reach;
use doczilla_core::{check, extract, fold, kind, mail, query, Engine};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, docs: std::path::PathBuf, engine: Arc<Engine> }

/// Kleines gültiges PDF mit einer Textzeile.
fn pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 18 Tf 60 700 Td ({text}) Tj ET");
    let objects = ["<< /Type /Catalog /Pages 2 0 R >>".to_string(), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into()];
    let (mut out, mut offsets) = (String::from("%PDF-1.4\n"), vec![]);
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let start = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets { out += &format!("{offset:010} 00000 n \n"); }
    out += &format!("trailer << /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF", objects.len() + 1);
    out.into_bytes()
}

fn base64(data: &[u8]) -> String {
    const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    data.chunks(3).map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(|i| if i <= c.len() { SET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }).collect::<String>()
    }).collect::<Vec<_>>().chunks(19).map(|l| l.concat()).collect::<Vec<_>>().join("\r\n")
}

fn eml() -> Vec<u8> {
    format!("From: Stadtwerke <service@stadtwerke.example>\r\nTo: marcel@example.org\r\nSubject: =?UTF-8?Q?Ihre_Jahresabrechnung_f=C3=BCr_2026?=\r\nDate: Mon, 2 Nov 2026 09:30:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"X\"\r\n\r\n--X\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Guten Tag, <b>anbei</b> die Abrechnung.</p>\r\n--X\r\nContent-Type: application/pdf; name=\"Abrechnung.pdf\"\r\nContent-Disposition: attachment; filename=\"../../Abrechnung.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--X--\r\n",
        base64(&pdf("Nachzahlung Fernwaerme 84 Euro"))).into_bytes()
}

fn lab() -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let docs = base.join("Dokumente");
    let write = |name: &str, data: &[u8]| {
        let path = docs.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    };
    write("Rechnung Müller 2026.pdf", &pdf("Mietvertrag Kaution Zahnarzt"));
    write("Vertrag.txt", "Kündigungsfrist drei Monate".as_bytes());
    write("Fotos/urlaub.jpg", &vec![7; 3_000_000]);
    write("Fotos/logo.PNG", b"kein echtes Bild");
    write("Post/Abrechnung.eml", &eml());
    write("Fotos/scan.png", b"Bild");
    write("projekt/node_modules/paket/index.js", b"nein");
    write(".versteckt", b"nein");
    let engine = Engine::open(&base.join("Daten"), None, Some(Box::new(|path: &Path| {
        if path.extension()? == "tiff" { return Some("Heizkostenabrechnung Nebenkosten".into()); }
        path.ends_with("scan.png").then(|| "Quittung Baumarkt Schrauben".to_string())
    })), Box::new(|_, _| {})).unwrap();
    engine.add_source(docs.to_str().unwrap()).unwrap();
    while engine.index_batch().unwrap() > 0 {}
    engine.refresh().unwrap();
    Lab { _temp: temp, docs, engine }
}

impl Lab {
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn query(&self, query: Value) -> Vec<String> {
        let mut full = json!({"sort": "name"});
        full.as_object_mut().unwrap().extend(query.as_object().unwrap().clone());
        self.call("query", json!({"query": full, "limit": 100}))["rows"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()
    }
    fn id(&self, name: &str) -> i64 {
        let result = self.call("query", json!({"query": {}, "limit": 100}));
        result["rows"].as_array().unwrap().iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("{name}"))["id"].as_i64().unwrap()
    }
    fn item(&self, name: &str) -> Value { self.call("item", json!({"id": self.id(name)})) }
    fn new(&self, what: &str, name: &str) -> i64 { self.call(what, json!({"name": name, "color": "teal"})).as_i64().unwrap() }
    fn rule(&self, conditions: Value, actions: Value) -> i64 {
        self.call("rule_save", json!({"rule": {"name": "Test", "conditions": conditions, "actions": actions}})).as_i64().unwrap()
    }
    fn codes(&self, deep: bool) -> Vec<String> {
        self.call("validate", json!({"deep": deep}))["problems"].as_array().unwrap().iter().map(|p| p["code"].as_str().unwrap().to_string()).collect()
    }
    fn database(&self) -> rusqlite::Connection { rusqlite::Connection::open(self.engine.dir.join("doczilla.sqlite")).unwrap() }
}

/// Pfad, Inode, Rechte, Größe, Änderungszeit und Inhalt jeder Datei.
fn fingerprint(dir: &Path) -> BTreeMap<String, String> {
    walkdir::WalkDir::new(dir).into_iter().map(|e| {
        let e = e.unwrap();
        let m = e.path().symlink_metadata().unwrap();
        (e.path().display().to_string(), format!("{} {} {} {}.{} {:?}", m.ino(), m.mode(), m.len(), m.mtime(), m.mtime_nsec(), check::hash_file(e.path())))
    }).collect()
}

#[test]
fn liest_dateien_und_ueberspringt_verstecktes() {
    let lab = lab();
    assert_eq!(lab.query(json!({})), ["Abrechnung.eml", "logo.PNG", "Rechnung Müller 2026.pdf", "scan.png", "urlaub.jpg", "Vertrag.txt"]);
    assert_eq!(lab.query(json!({"kinds": ["image"]})), ["logo.PNG", "scan.png", "urlaub.jpg"]);
}

#[test]
fn suche_findet_name_inhalt_und_mailanhang() {
    let lab = lab();
    assert_eq!(lab.query(json!({"text": "muller rech"})), ["Rechnung Müller 2026.pdf"]);
    assert_eq!(lab.query(json!({"text": "kundigung"})), ["Vertrag.txt"]);
    assert_eq!(lab.query(json!({"text": "zahnarzt"})), ["Rechnung Müller 2026.pdf"], "Text im PDF");
    assert_eq!(lab.query(json!({"text": "fernwaerme"})), ["Abrechnung.eml"], "Text im PDF-Anhang der E-Mail");
    assert_eq!(lab.query(json!({"text": "art:bild -logo"})), ["scan.png", "urlaub.jpg"]);
    assert_eq!(lab.query(json!({"text": "endung:pdf"})), ["Rechnung Müller 2026.pdf"]);
    assert_eq!(lab.query(json!({"text": "schrauben"})), ["scan.png"], "erkannter Text im Bild");
    assert_eq!((&lab.item("scan.png")["text_state"], &lab.item("logo.PNG")["text_state"]), (&json!(1), &json!(2)));
    assert!(lab.query(json!({"text": "\"' OR 1=1 --"})).is_empty());
}

#[test]
fn mail_zeigt_pdf_anhang() {
    let lab = lab();
    let item = lab.item("Abrechnung.eml");
    assert_eq!(item["attachments"][0]["name"], "Abrechnung.pdf", "Pfadangaben im Anhangnamen werden verworfen");
    let id = item["id"].as_i64().unwrap();
    let view = lab.call("preview", json!({"id": id}));
    assert_eq!((view["type"].as_str(), view["subject"].as_str()), (Some("mail"), Some("Ihre Jahresabrechnung für 2026")));
    assert_eq!(lab.call("preview", json!({"id": id, "attachment": 0}))["type"], "pdf");
    assert!(lab.engine.attachment(id, 0).unwrap().1.starts_with(b"%PDF"));
    assert_eq!(lab.call("attachments", json!({"text": "abrech"})).as_array().unwrap().len(), 1);
    // Apple-Mail-Format: Länge voran, Plist hinterher
    let message = eml();
    let emlx = [format!("{}\n", message.len()).as_bytes(), &message, b"<?xml version=\"1.0\"?><plist/>"].concat();
    assert_eq!(mail::parse(&emlx).unwrap().attachments.len(), 1);
}

#[test]
fn regeln_und_manuelle_ausnahmen() {
    let lab = lab();
    let (bill, other) = (lab.new("category_save", "Belege"), lab.new("category_save", "Andere"));
    let (tax, big) = (lab.new("tag_save", "Steuer"), lab.new("tag_save", "Groß"));
    let parent = lab.new("folder_save", "Finanzen");
    let child = lab.call("folder_save", json!({"name": "2026", "parent": parent})).as_i64().unwrap();
    lab.rule(json!([{"field": "name", "op": "contains", "value": "MULLER"}, {"field": "ext", "op": "is", "value": ".pdf, docx"}]),
        json!([{"kind": "category", "target": bill}, {"kind": "tag", "target": tax}, {"kind": "folder", "target": child}]));
    lab.rule(json!([{"field": "size", "op": "greater", "value": "2,5"}]), json!([{"kind": "tag", "target": big}, {"kind": "favorite"}]));
    lab.rule(json!([{"field": "kind", "op": "is", "value": "pdf"}]), json!([{"kind": "category", "target": other}]));
    lab.rule(json!([{"field": "name", "op": "not_contains", "value": ""}]), json!([{"kind": "tag", "target": big}]));
    lab.rule(json!([]), json!([{"kind": "tag", "target": big}]));
    let by_content = lab.rule(json!([{"field": "content", "op": "contains", "value": "Kündigungsfrist"}]), json!([{"kind": "tag", "target": tax}]));

    let bill_file = lab.item("Rechnung Müller 2026.pdf");
    assert_eq!((&bill_file["category"], &bill_file["tags"]), (&json!(bill), &json!([tax])), "oberste passende Regel gewinnt");
    assert_eq!((&lab.item("urlaub.jpg")["tags"], &lab.item("urlaub.jpg")["favorite"]), (&json!([big]), &json!(true)));
    assert_eq!(lab.item("logo.PNG")["tags"], json!([]), "leere Regeln erfassen nichts");
    assert_eq!(lab.item("Vertrag.txt")["tags"], json!([tax]), "Regel auf Inhalt");
    assert_eq!(lab.query(json!({"scope": "folder", "id": parent})), ["Rechnung Müller 2026.pdf"], "Oberordner zeigt Unterordner");

    let id = bill_file["id"].as_i64().unwrap();
    lab.call("assign", json!({"ids": [id], "remove_tags": [tax], "category": null}));
    assert_eq!((&lab.item("Rechnung Müller 2026.pdf")["tags"], &lab.item("Rechnung Müller 2026.pdf")["category"]), (&json!([]), &Value::Null));
    lab.call("undo", json!({}));
    assert_eq!(lab.item("Rechnung Müller 2026.pdf")["tags"], json!([tax]), "Rückgängig stellt Regel wieder her");
    lab.call("assign", json!({"ids": [id], "category": other}));
    lab.call("assign", json!({"ids": [id], "category": "auto"}));
    assert_eq!(lab.item("Rechnung Müller 2026.pdf")["category"], json!(bill));

    lab.call("rule_delete", json!({"id": by_content}));
    assert_eq!(lab.item("Vertrag.txt")["tags"], json!([]), "gelöschte Regel wirkt nicht nach");
    lab.call("tag_delete", json!({"id": tax}));
    let rules = lab.call("state", json!({}))["rules"].clone();
    assert_eq!(rules[0]["actions"].as_array().unwrap().len(), 2, "gelöschter Tag verschwindet aus Regeln");
    assert!(lab.engine.call("folder_save", &json!({"id": parent, "name": "x", "parent": child})).is_err(), "kein Ordner in sich selbst");
}

#[test]
fn originale_bleiben_unberuehrt() {
    let lab = lab();
    let before = fingerprint(&lab.docs);
    let (tag, folder) = (lab.new("tag_save", "Steuer"), lab.new("folder_save", "Ablage"));
    lab.rule(json!([{"field": "size", "op": "greater", "value": "0"}]), json!([{"kind": "tag", "target": tag}, {"kind": "folder", "target": folder}]));
    let ids = lab.call("ids", json!({}));
    lab.call("query", json!({"query": {}, "limit": 10}));
    lab.call("assign", json!({"ids": lab.call("ids", json!({})), "add_tags": [tag], "favorite": true, "note": "geprüft", "due": "2027-01-31"}));
    for id in lab.call("ids", json!({})).as_array().unwrap() {
        lab.call("preview", json!({"id": id}));
        lab.engine.thumbnail(id.as_i64().unwrap(), 300);
    }
    let _ = ids;
    lab.call("scan", json!({}));
    lab.call("duplicates", json!({}));
    lab.call("validate", json!({"deep": true}));
    for code in ["references", "folder_loop", "index", "missing", "detached", "silent", "changed"] {
        lab.call("repair", json!({"code": code, "ids": lab.call("ids", json!({}))}));
    }
    while lab.engine.index_batch().unwrap() > 0 {}
    lab.call("folder_delete", json!({"id": folder}));
    lab.call("source_remove", json!({"id": lab.call("state", json!({}))["sources"][0]["id"]}));
    assert_eq!(fingerprint(&lab.docs), before);
}

#[test]
fn zuordnungen_folgen_verschobenen_dateien() {
    let lab = lab();
    let id = lab.id("Vertrag.txt");
    lab.call("assign", json!({"ids": [id], "note": "wichtig"}));
    std::fs::create_dir(lab.docs.join("Neu")).unwrap();
    std::fs::rename(lab.docs.join("Vertrag.txt"), lab.docs.join("Neu/Mietvertrag.txt")).unwrap();
    assert!(lab.codes(false).contains(&"moved".to_string()));
    lab.call("scan", json!({}));
    assert_eq!((lab.id("Mietvertrag.txt"), &lab.item("Mietvertrag.txt")["note"]), (id, &json!("wichtig")));
    std::fs::remove_file(lab.docs.join("Neu/Mietvertrag.txt")).unwrap();
    lab.call("scan", json!({}));
    assert_eq!(lab.item("Mietvertrag.txt")["missing"], true, "Angaben fehlender Dateien bleiben");
    // Speicherort entfernen und wieder hinzufügen
    let other = lab.id("logo.PNG");
    lab.call("assign", json!({"ids": [other], "favorite": true}));
    lab.call("source_remove", json!({"id": lab.call("state", json!({}))["sources"][0]["id"]}));
    assert!(lab.query(json!({})).is_empty());
    lab.engine.add_source(lab.docs.to_str().unwrap()).unwrap();
    assert_eq!(lab.item("logo.PNG")["favorite"], true);
}

#[test]
fn pruefung_findet_und_repariert_fehler() {
    let lab = lab();
    assert!(lab.codes(true).is_empty(), "frische Datenbank ist in Ordnung");
    let (a, b) = (lab.new("folder_save", "A"), lab.new("folder_save", "B"));
    let db = lab.database();
    db.execute_batch(&format!("PRAGMA foreign_keys=OFF; INSERT INTO file_tags VALUES (99999, 88888, 1);
        UPDATE folders SET parent={b} WHERE id={a}; UPDATE folders SET parent={a} WHERE id={b};
        DELETE FROM fts WHERE rowid={}; UPDATE files SET size=1 WHERE id={};", lab.id("Vertrag.txt"), lab.id("logo.PNG"))).unwrap();
    lab.engine.refresh().unwrap();
    lab.rule(json!([{"field": "size", "op": "greater", "value": "viel"}]), json!([{"kind": "tag", "target": 777}]));
    let gone = lab.id("urlaub.jpg");
    std::fs::remove_file(lab.docs.join("Fotos/urlaub.jpg")).unwrap();
    std::fs::write(lab.docs.join("neu.txt"), "neu").unwrap();
    let codes = lab.codes(false);
    for code in ["references", "folder_loop", "index", "changed", "missing", "new", "rule"] { assert!(codes.contains(&code.to_string()), "{code} fehlt in {codes:?}"); }
    for code in ["references", "folder_loop", "index", "changed", "missing"] { lab.call("repair", json!({"code": code, "ids": [gone]})); }
    while lab.engine.index_batch().unwrap() > 0 {}
    assert_eq!(lab.codes(false), ["rule", "rule"]);
    assert!(lab.engine.dir.join("sicherungen").read_dir().unwrap().count() >= 5, "Sicherung vor jeder Reparatur");
}

#[test]
fn tiefe_pruefung_erkennt_stille_aenderung() {
    let lab = lab();
    lab.codes(true);
    let path = lab.docs.join("Vertrag.txt");
    let time = path.metadata().unwrap().modified().unwrap();
    std::fs::write(&path, "Kündigungsfrist fünf Monat".as_bytes()).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    let length = path.metadata().unwrap().len();
    lab.database().execute("UPDATE files SET size=?1 WHERE path=?2", (length as i64, path.to_str().unwrap())).unwrap();
    assert_eq!(lab.codes(true), ["silent"]);
}

#[test]
fn dubletten_und_verschieben_ohne_ueberschreiben() {
    let lab = lab();
    std::fs::write(lab.docs.join("kopie.txt"), "Kündigungsfrist drei Monate").unwrap();
    lab.call("scan", json!({}));
    assert_eq!(lab.call("duplicates", json!({}))["groups"], 1);
    assert_eq!(lab.query(json!({"scope": "duplicates"})), ["Vertrag.txt", "kopie.txt"]);
    std::fs::write(lab.docs.join("Fotos/kopie.txt"), "anderes").unwrap();
    let id = lab.id("kopie.txt");
    assert!(lab.engine.move_original(id, &lab.docs.join("Fotos"), false).is_err());
    assert_eq!(std::fs::read_to_string(lab.docs.join("Fotos/kopie.txt")).unwrap(), "anderes");
    lab.engine.move_original(id, &lab.docs.join("Post"), false).unwrap();
    assert_eq!(lab.engine.path_of(id).unwrap(), lab.docs.join("Post/kopie.txt"));
}

#[test]
fn bausteine() {
    assert_eq!(fold("Größe ÄÖÜ é"), "grosse aou e");
    assert_eq!(kind::kind_of("eml"), "mail");
    assert_eq!(query::natural("rechnung 9", "rechnung 10"), std::cmp::Ordering::Less);
    let terms = query::parse("miete \"zweite mahnung\" -entwurf tag:steuer");
    assert_eq!((terms.words, terms.not, terms.fields), (vec!["miete".into(), "zweite mahnung".into()], vec!["entwurf".into()], vec![("tag".into(), "steuer".into())]));
    let sheet = extract::csv("Name;Betrag\n\"Müller; Söhne\";\"1,50\"\n", 10);
    assert_eq!(sheet.rows[1], ["Müller; Söhne", "1,50"]);
    assert_eq!(extract::strip_markup("<style>x</style><p>A &amp; B</p><p>&#252;ber</p>"), "A & B\nüber");
    assert_eq!(extract::decode(&[0x4d, 0xfc, 0x6c, 0x6c]), "Müll");
}

#[test]
fn texterkennung_laesst_sich_abschalten_und_nachholen() {
    let lab = lab();
    let state = |name: &str| lab.item(name)["text_state"].as_i64().unwrap();
    lab.call("setting", json!({"key": "ocr", "value": false}));
    let db = lab.database();
    db.execute("DELETE FROM fts WHERE rowid=?1", [lab.id("scan.png")]).unwrap();
    db.execute("UPDATE files SET indexed=0 WHERE id=?1", [lab.id("scan.png")]).unwrap();
    while lab.engine.index_batch().unwrap() > 0 {}
    assert_eq!(state("scan.png"), 2, "abgeschaltet wird nichts erkannt");
    assert!(lab.query(json!({"text": "schrauben"})).is_empty());

    lab.call("setting", json!({"key": "ocr", "value": true}));
    assert_eq!((state("scan.png"), state("Vertrag.txt")), (4, 1));
    while lab.engine.index_batch().unwrap() > 0 {}
    assert_eq!(lab.query(json!({"text": "schrauben"})), ["scan.png"]);
    assert!(lab.codes(false).is_empty());
}

#[test]
fn texterkennung_liest_gescannte_mailanhaenge() {
    let lab = lab();
    let message = String::from_utf8(eml()).unwrap().replace("Abrechnung.pdf", "scan.tiff").replace("application/pdf", "image/tiff");
    std::fs::write(lab.docs.join("Post/Scan.eml"), message).unwrap();
    lab.engine.scan().unwrap();
    assert_eq!(lab.engine.index_batch().unwrap(), 1);
    assert_eq!(lab.item("Scan.eml")["text_state"], 4);
    assert_eq!(lab.query(json!({"text": "anbei"})).len(), 2, "Nachrichtentext ist sofort durchsuchbar");
    while lab.engine.index_batch().unwrap() > 0 {}
    assert_eq!(lab.query(json!({"text": "nebenkosten anbei"})), ["Scan.eml"]);
    assert_eq!(lab.item("Scan.eml")["text_state"], 1);

    lab.call("setting", json!({"key": "ocr", "value": false}));
    lab.call("setting", json!({"key": "ocr", "value": true}));
    while lab.engine.index_batch().unwrap() > 0 {}
    assert_eq!(lab.query(json!({"text": "nebenkosten"})), ["Scan.eml"]);
    assert_eq!(std::fs::read_dir(lab.engine.dir.join("tmp")).map_or(0, |d| d.count()), 0, "keine Reste im Arbeitsordner");
}

#[test]
fn verschieben_nach_ausserhalb_behaelt_die_datei() {
    let lab = lab();
    let outside = lab.docs.parent().unwrap().join("Woanders");
    std::fs::create_dir_all(outside.join(".geheim")).unwrap();
    assert_eq!(lab.engine.reach(&outside).unwrap(), Reach::Outside);
    assert_eq!(lab.engine.reach(&lab.docs.join("Post")).unwrap(), Reach::Visible);
    assert_eq!(lab.engine.reach(&lab.docs.join("projekt/node_modules/paket")).unwrap(), Reach::Skipped);

    let id = lab.id("Vertrag.txt");
    lab.engine.move_original(id, &outside, true).unwrap();
    lab.engine.scan().unwrap();
    assert_eq!(lab.id("Vertrag.txt"), id, "gleicher Eintrag, neuer Ort");
    assert_eq!(lab.engine.path_of(id).unwrap(), outside.join("Vertrag.txt"));
    assert_eq!(lab.engine.reach(&outside).unwrap(), Reach::Visible);
    assert_eq!(lab.engine.reach(&outside.join(".geheim")).unwrap(), Reach::Skipped);
    assert!(lab.codes(false).is_empty());
}

#[test]
fn vorschaubild_fehlschlag_wird_gemerkt() {
    let lab = lab();
    let cache = lab.engine.dir.join("vorschau-2");
    let count = || std::fs::read_dir(&cache).map_or(0, |d| d.count());
    assert!(lab.engine.thumbnail(lab.id("Abrechnung.eml"), 320).is_none());
    assert_eq!(count(), 0, "E-Mails werden gar nicht erst versucht");
    let start = std::time::Instant::now();
    assert!(lab.engine.thumbnail(lab.id("urlaub.jpg"), 320).is_none());
    assert_eq!(count(), 1);
    let first = start.elapsed();
    let start = std::time::Instant::now();
    assert!(lab.engine.thumbnail(lab.id("urlaub.jpg"), 320).is_none());
    assert!(start.elapsed() < std::time::Duration::from_millis(200), "zweiter Versuch ohne Wartezeit, der erste dauerte {first:?}");
}
