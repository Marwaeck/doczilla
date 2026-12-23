//! Absender, Dokumentdatum, eigene Felder, Verknüpfungen, ähnliche Dokumente und PDF-Seiten.
use doczilla_core::engine::binder::PdfPart;
use doczilla_core::pages::{self, Page};
use doczilla_core::{extract, letter, now_ms, Engine};
use lopdf::{dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct Lab { _temp: tempfile::TempDir, docs: PathBuf, engine: Arc<Engine> }

/// PDF mit einer Zeile je Seite. Größe und Schrift erben die Seiten, jede trägt ein Formularfeld.
fn pdf(texts: &[&str]) -> Vec<u8> {
    let mut document = Document::with_version("1.5");
    let tree = document.new_object_id();
    let font = document.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let (mut kids, mut fields) = (vec![], vec![]);
    for (number, text) in texts.iter().enumerate() {
        let content = document.add_object(Stream::new(dictionary! {}, format!("BT /F1 18 Tf 60 700 Td ({text}) Tj ET").into_bytes()));
        let field = document.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => Object::string_literal(format!("Feld{number}")),
            "V" => Object::string_literal(format!("Wert {text}")), "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()] });
        kids.push(document.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content, "Annots" => vec![field.into()] }).into());
        fields.push(field.into());
    }
    document.objects.insert(tree, dictionary! { "Type" => "Pages", "Count" => texts.len() as i64, "Kids" => kids, "Rotate" => 90,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } }.into());
    let root = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree, "AcroForm" => dictionary! { "Fields" => fields } });
    document.trailer.set("Root", root);
    let mut data = vec![];
    document.save_to(&mut data).unwrap();
    data
}

fn lab() -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let docs = base.join("Dokumente");
    std::fs::create_dir_all(docs.join("Bilder")).unwrap();
    let write = |name: &str, data: &[u8]| std::fs::write(docs.join(name), data).unwrap();
    write("bescheid.txt", "Musterkasse Krankenkasse\nErika Beispiel\nMusterstadt, den 3. März 2025\nMitgliedsbescheinigung und Zusatzbeitrag zur Pflegeversicherung".as_bytes());
    write("beitrag.txt", "Musterkasse Krankenkasse\nErika Beispiel\nDatum: 14.11.2025\nZusatzbeitrag und Pflegeversicherung ändern sich, Mitgliedsbescheinigung anbei".as_bytes());
    write("alt.txt", "Musterkasse Krankenkasse\nDatum: 05.02.2023\nWillkommen".as_bytes());
    write("Vertrag 2024-06-01.txt", "Mobilfunkvertrag Laufzeit Tarif".as_bytes());
    write("strom.txt", "Stromwerk Beispiel GmbH\nRechnung\nRechnungsnummer: 77\nRechnungsdatum: 10.01.2025\nRechnungsbetrag 80,00 EUR".as_bytes());
    write("verein.txt", "Turnverein Musterstadt 1899\nBeitrag für das Jahr".as_bytes());
    write("verein2.txt", "Einladung\nTurnverein Musterstadt 1899".as_bytes());
    write("post.eml", "From: Erika Beispiel <erika@post.example>\r\nSubject: Hallo\r\nDate: Mon, 2 Nov 2026 09:30:00 +0100\r\nContent-Type: text/plain\r\n\r\nTreffen am 01.02.2025".as_bytes());
    write("a.pdf", &pdf(&["Alpha Eins", "Alpha Zwei", "Alpha Drei"]));
    write("b.pdf", &pdf(&["Beta Eins"]));
    let engine = Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap();
    engine.add_source(docs.to_str().unwrap()).unwrap();
    let lab = Lab { _temp: temp, docs, engine };
    lab.settle();
    lab
}

impl Lab {
    fn settle(&self) { while self.engine.index_batch().unwrap() > 0 {} self.engine.refresh().unwrap(); }
    fn call(&self, command: &str, args: Value) -> Value { self.engine.call(command, &args).unwrap() }
    fn fails(&self, command: &str, args: Value) -> String { format!("{:#}", self.engine.call(command, &args).unwrap_err()) }
    fn rows(&self, query: Value) -> Vec<Value> {
        let mut full = json!({"sort": "name"});
        full.as_object_mut().unwrap().extend(query.as_object().unwrap().clone());
        self.call("query", json!({"query": full, "limit": 100}))["rows"].as_array().unwrap().clone()
    }
    fn names(&self, query: Value) -> Vec<String> { self.rows(query).iter().map(|row| row["name"].as_str().unwrap().to_string()).collect() }
    fn text(&self, text: &str) -> Vec<String> { self.names(json!({"text": text})) }
    fn id(&self, name: &str) -> i64 { self.rows(json!({})).iter().find(|row| row["name"] == name).unwrap_or_else(|| panic!("{name}"))["id"].as_i64().unwrap() }
    fn item(&self, name: &str) -> Value { self.call("item", json!({"id": self.id(name)})) }
    fn assign(&self, name: &str, change: Value) {
        let mut args = json!({"ids": [self.id(name)]});
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        self.call("assign", args);
    }
    fn rule(&self, field: &str, op: &str, value: &str) -> usize {
        self.call("rule_preview", json!({"rule": {"name": "x", "conditions": [{"field": field, "op": op, "value": value}]}}))["total"].as_u64().unwrap() as usize
    }
}

#[test]
fn absender_und_datum_fuer_alle() {
    let lab = lab();
    let facts = |name: &str| { let item = lab.item(name); (item["sender"].as_str().unwrap_or("").to_string(), item["day"].as_str().unwrap().to_string(), item["day_from"].as_str().unwrap().to_string()) };
    let want = |sender: &str, day: &str, from: &str| (sender.to_string(), day.to_string(), from.to_string());
    assert_eq!(facts("bescheid.txt"), want("Musterkasse Krankenkasse", "2025-03-03", "text"));
    assert_eq!(facts("Vertrag 2024-06-01.txt"), want("", "2024-06-01", "name"));
    assert_eq!(facts("strom.txt"), want("Stromwerk Beispiel GmbH", "2025-01-10", "invoice"));
    assert_eq!(facts("post.eml"), want("Erika Beispiel", "2026-11-02", "mail"));
    assert_eq!(facts("verein.txt"), want("", &letter::day_of(now_ms()), "file"));

    // „Alles von der Krankenkasse aus 2025“
    assert_eq!(lab.names(json!({"senders": ["musterkasse krankenkasse"], "day_from": "2025-01-01", "day_to": "2025-12-31"})), ["beitrag.txt", "bescheid.txt"]);
    assert_eq!(lab.text("krankenkasse datum:2025"), ["beitrag.txt", "bescheid.txt"]);
    assert_eq!(lab.text("absender:musterkasse jahr:<2025"), ["alt.txt"]);
    assert_eq!(lab.text("absender:musterkasse datum:01.2023-03.2025"), ["alt.txt", "bescheid.txt"]);
    assert_eq!(lab.names(json!({"senders": ["Musterkasse Krankenkasse"], "sort": "day", "desc": true})), ["beitrag.txt", "bescheid.txt", "alt.txt"]);
    let facets = lab.call("facets", json!({}));
    assert_eq!(facets["senders"][0], json!({"name": "Musterkasse Krankenkasse", "count": 3}));
    assert!(facets["years"].as_array().unwrap().contains(&json!({"year": "2025", "count": 3})));

    assert_eq!((lab.rule("from", "contains", "krankenkasse"), lab.rule("sender", "contains", "krankenkasse")), (3, 0));
    assert_eq!((lab.rule("day", "year", "2025"), lab.rule("day", "from", "2025-03-03"), lab.rule("day", "until", "2024-12-31"), lab.rule("day", "within", "5")), (3, 7, 2, 4));

    // Nur ein Jahr im Namen: Es zählt für Filter und Suche, erfunden wird kein Tag.
    std::fs::write(lab.docs.join("Quittung 2021.txt"), "Danke für den Einkauf").unwrap();
    lab.call("scan", json!({}));
    lab.settle();
    assert_eq!(facts("Quittung 2021.txt"), want("", "2021", "year"));
    assert_eq!(lab.text("jahr:2021"), ["Quittung 2021.txt"]);
    assert_eq!(lab.names(json!({"day_from": "2021-01-01", "day_to": "2021-12-31"})), ["Quittung 2021.txt"]);
}

#[test]
fn eigene_angaben_gehen_vor_und_lernen() {
    let lab = lab();
    lab.assign("verein.txt", json!({"sender": " Turnverein  Musterstadt ", "day": "2022-05-04"}));
    lab.settle();
    let item = lab.item("verein.txt");
    assert_eq!((&item["sender"], &item["day"], &item["day_from"], &item["sender_from"]), (&json!("Turnverein Musterstadt"), &json!("2022-05-04"), &json!("manual"), &json!("manual")));
    // Der eingetragene Name wird in anderen Dokumenten wiedererkannt.
    assert_eq!(lab.item("verein2.txt")["sender"], "Turnverein Musterstadt");
    // Bei Rechnungen gilt die Angabe auch für die Rechnungsdaten.
    lab.assign("strom.txt", json!({"sender": null, "day": "2025-01-11"}));
    let item = lab.item("strom.txt");
    assert_eq!((&item["sender"], &item["invoice"]["sender"], &item["invoice"]["date"], &item["invoice"]["cents"]), (&json!(null), &json!(null), &json!("2025-01-11"), &json!(8000)));
    lab.call("undo", json!({}));
    assert_eq!(lab.item("strom.txt")["day"], "2025-01-10");
    lab.assign("verein.txt", json!({"sender": "auto", "day": null}));
    assert_eq!(lab.item("verein.txt")["day_from"], "file");
    assert!(lab.fails("assign", json!({"ids": [lab.id("alt.txt")], "day": "2025-02-31"})).contains("Datum"));
}

#[test]
fn eigene_felder() {
    let lab = lab();
    let field = |name: &str, kind: &str| lab.call("field_save", json!({"id": null, "name": name, "kind": kind})).as_i64().unwrap();
    let (number, until, price) = (field("Vertragsnummer", "text"), field("Garantie bis", "date"), field("Kaufpreis", "money"));
    assert!(lab.fails("field_save", json!({"id": null, "name": "garantie-bis", "kind": "text"})).contains("schon"));
    assert!(lab.fails("field_save", json!({"id": null, "name": "Absender", "kind": "text"})).contains("Suche"));
    let set = |name: &str, field: i64, value: &str| lab.assign(name, json!({"fields": {field.to_string(): value}}));
    set("Vertrag 2024-06-01.txt", number, "MV-4711/a");
    set("Vertrag 2024-06-01.txt", until, "31.12.2027");
    set("a.pdf", until, "2025-02-01");
    set("a.pdf", price, "1.234,5 €");
    set("b.pdf", price, "99");
    assert_eq!(lab.item("a.pdf")["fields"], json!({until.to_string(): "2025-02-01", price.to_string(): "1234.50"}));
    assert!(lab.fails("assign", json!({"ids": [lab.id("a.pdf")], "fields": {price.to_string(): "viel"}})).contains("Kaufpreis"));

    assert_eq!(lab.text("4711"), ["Vertrag 2024-06-01.txt"]);
    assert_eq!(lab.text("vertragsnummer:mv-47"), ["Vertrag 2024-06-01.txt"]);
    assert_eq!(lab.text("garantiebis:2027"), ["Vertrag 2024-06-01.txt"]);
    assert_eq!(lab.text("\"garantie bis:<2026\""), ["a.pdf"]);
    assert_eq!(lab.text("kaufpreis:>100"), ["a.pdf"]);
    // Leere Felder stehen immer hinten.
    assert_eq!(lab.names(json!({"sort": format!("field:{price}"), "desc": true}))[..2], ["a.pdf", "b.pdf"]);
    assert_eq!(lab.names(json!({"sort": format!("field:{price}")}))[..2], ["b.pdf", "a.pdf"]);

    let key = |id: i64| format!("field:{id}");
    assert_eq!((lab.rule(&key(number), "starts", "mv"), lab.rule(&key(number), "set", ""), lab.rule(&key(number), "unset", "")), (1, 1, 9));
    assert_eq!((lab.rule(&key(until), "past", ""), lab.rule(&key(until), "from", "01.01.2027"), lab.rule(&key(until), "soon", "3")), (1, 1, 0));
    assert_eq!((lab.rule(&key(price), "greater", "99"), lab.rule(&key(price), "is", "99")), (1, 1));

    let csv = lab.docs.parent().unwrap().join("liste.csv");
    lab.names(json!({"text": "kaufpreis:>100"}));
    lab.call("export", json!({"path": csv}));
    let csv = std::fs::read_to_string(csv).unwrap();
    assert!(csv.lines().next().unwrap().ends_with("Währung;\"Garantie bis\";\"Kaufpreis\";\"Vertragsnummer\""), "{csv}");
    assert!(csv.lines().nth(1).unwrap().ends_with(";01.02.2025;1234,50;"), "{csv}");

    lab.assign("a.pdf", json!({"fields": {price.to_string(): null}}));
    assert_eq!(lab.item("a.pdf")["fields"], json!({until.to_string(): "2025-02-01"}));
    lab.call("undo", json!({}));
    assert_eq!(lab.item("a.pdf")["fields"][price.to_string()], "1234.50");

    // Eine Regel mit gelöschtem Feld darf nicht plötzlich alles treffen.
    lab.call("rule_save", json!({"rule": {"name": "Ohne Preis", "conditions": [{"field": key(price), "op": "unset", "value": ""}], "actions": [{"kind": "favorite"}]}}));
    assert_eq!(lab.names(json!({"scope": "favorites"})).len(), 8);
    lab.call("field_delete", json!({"id": price}));
    assert!(lab.names(json!({"scope": "favorites"})).is_empty());
    assert!(lab.call("validate", json!({"deep": false})).to_string().contains("gelöschtes Feld"));
}

#[test]
fn verknuepfen_und_aehnliche() {
    let lab = lab();
    let linked = |name: &str| lab.item(name)["linked"].as_array().unwrap().iter().map(|other| other["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let alike = |name: &str| lab.call("similar", json!({"id": lab.id(name)})).as_array().unwrap().iter().map(|other| other["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(alike("bescheid.txt")[0], "beitrag.txt");
    assert!(!alike("bescheid.txt").contains(&"strom.txt".to_string()));
    lab.assign("strom.txt", json!({"link": [lab.id("bescheid.txt"), lab.id("beitrag.txt"), lab.id("strom.txt")]}));
    assert_eq!(linked("strom.txt").len(), 2);
    assert_eq!(linked("bescheid.txt"), ["strom.txt"]);
    lab.assign("bescheid.txt", json!({"unlink": [lab.id("strom.txt")]}));
    assert_eq!((linked("strom.txt"), linked("bescheid.txt").len()), (vec!["beitrag.txt".to_string()], 0));
    lab.call("undo", json!({}));
    assert_eq!(linked("bescheid.txt"), ["strom.txt"]);
    // Verknüpftes taucht nicht noch einmal als ähnlich auf.
    lab.assign("bescheid.txt", json!({"link": [lab.id("beitrag.txt")]}));
    assert!(!alike("bescheid.txt").contains(&"beitrag.txt".to_string()));
}

fn text(data: &[u8]) -> String {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), data).unwrap();
    extract::pdf_text(file.path()).unwrap().split_whitespace().collect()
}

fn turns(data: &[u8]) -> Vec<i64> {
    let document = pages::open(data).unwrap();
    document.get_pages().values().map(|id| document.get_dictionary(*id).unwrap().get(b"Rotate").map_or(-1, |turn| turn.as_i64().unwrap())).collect()
}

#[test]
fn seiten_zusammenfuegen_trennen_drehen() {
    let page = |source, page, turn| Page { source, page, turn };
    let sources = [pages::open(&pdf(&["Alpha Eins", "Alpha Zwei", "Alpha Drei"])).unwrap(), pages::open(&pdf(&["Beta Eins"])).unwrap()];
    let joined = pages::build(&sources, &[page(1, 1, 0), page(0, 3, 90), page(0, 1, 270)]).unwrap();
    assert_eq!(text(&joined), "BetaEinsAlphaDreiAlphaEins");
    // Die Quelle erbt 90 Grad.
    assert_eq!(turns(&joined), [90, 180, 0]);
    // Von der weggelassenen Seite bleibt nichts zurück, auch kein Formularwert.
    let document = pages::open(&joined).unwrap();
    let dump = format!("{:?}", document.objects);
    let content: String = document.objects.values().filter_map(|object| object.as_stream().ok()).map(|stream| String::from_utf8_lossy(&stream.get_plain_content().unwrap()).into_owned()).collect();
    assert!(!dump.contains("Zwei") && !content.contains("Zwei") && content.contains("Drei"));
    let form = document.catalog().unwrap().get(b"AcroForm").unwrap().as_dict().unwrap();
    assert_eq!(form.get(b"Fields").unwrap().as_array().unwrap().len(), 3);

    // Nur gedreht: alles andere bleibt.
    let turned = pages::build(&sources, &[page(0, 1, 0), page(0, 2, 180), page(0, 3, 0)]).unwrap();
    assert_eq!((text(&turned), turns(&turned)), ("AlphaEinsAlphaZweiAlphaDrei".into(), vec![-1, 270, -1]));

    for wrong in [vec![], vec![page(0, 4, 0)], vec![page(2, 1, 0)], vec![page(0, 1, 45)], vec![page(0, 1, 0), page(0, 1, 0)]] { assert!(pages::build(&sources, &wrong).is_err()); }
    assert!(pages::open(b"%PDF-1.4 kaputt").is_err());
}

#[test]
fn pdf_entsteht_immer_neu() {
    let lab = lab();
    let before: Vec<Vec<u8>> = ["a.pdf", "b.pdf"].iter().map(|name| std::fs::read(lab.docs.join(name)).unwrap()).collect();
    let sources = [PdfPart { id: lab.id("a.pdf"), index: None }, PdfPart { id: lab.id("b.pdf"), index: None }];
    let all = |source, count| (1..=count).map(|page| Page { source, page, turn: 0 }).collect::<Vec<_>>();
    assert_eq!(lab.call("pdf_info", json!({"sources": [{"id": sources[0].id}, {"id": lab.id("alt.txt")}]}))[0], json!({"pages": 3, "signed": false}));
    let target = lab.docs.join("Neu.pdf");
    let done = lab.engine.pdf_build(&sources, &[[all(0, 3), all(1, 1)].concat()], &[target.clone()]).unwrap();
    assert_eq!(done["ids"].as_array().unwrap().len(), 1);
    assert_eq!(text(&std::fs::read(&target).unwrap()), "AlphaEinsAlphaZweiAlphaDreiBetaEins");
    // Weder das Original noch eine andere Datei lässt sich überschreiben, und es bleibt nichts Halbes liegen.
    for taken in ["a.pdf", "Neu.pdf"] {
        let fresh = lab.docs.join("Teil 1.pdf");
        let error = lab.engine.pdf_build(&sources, &[all(0, 3), all(1, 1)], &[fresh.clone(), lab.docs.join(taken)]).unwrap_err();
        assert!(error.to_string().contains("gibt es dort schon") && !fresh.exists());
    }
    let after: Vec<Vec<u8>> = ["a.pdf", "b.pdf"].iter().map(|name| std::fs::read(lab.docs.join(name)).unwrap()).collect();
    assert_eq!(before, after);
}
