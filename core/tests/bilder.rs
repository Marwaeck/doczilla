//! Vorschaubilder und Auszüge für die Galerie
use doczilla_core::{extract::Extractor, glimpse::glimpse, kind::ext_of, thumbs::thumbnail};
use serde_json::Value;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

fn look(dir: &Path, name: &str, data: &[u8]) -> Value {
    let path = put(dir, name, data);
    glimpse(&path, &ext_of(name), &Extractor { helper: None, ocr: None, temp: dir.join("tmp") })
}

fn put(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn packed(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn jpeg(wide: u32, high: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(wide, high).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[test]
fn auszuege_zeigen_den_inhalt() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // Der Schnitt nach 24.000 Byte darf Umlaute nicht zerstören.
    let long = look(dir, "lang.txt", "ä".repeat(20_000).as_bytes());
    assert_eq!(long["lines"][0], "ä".repeat(90));
    assert_eq!(look(dir, "a.py", b"import os\n")["code"], true);
    assert_eq!(look(dir, "k.csv", b"Datum;Betrag\n1.1.;5\n")["rows"][1][1], "5");
    let mail = look(dir, "m.eml", b"From: a@b.example\r\nSubject: Hallo\r\n\r\nText\r\n");
    assert_eq!((&mail["type"], &mail["subject"]), (&"mail".into(), &"Hallo".into()));
    let list = look(dir, "z.zip", &packed(&[("eins.txt", b"1"), ("zwei.txt", b"2")]));
    assert_eq!((&list["total"], &list["names"][1]), (&2.into(), &"zwei.txt".into()));
    assert_eq!(look(dir, "k.vcf", b"BEGIN:VCARD\n")["type"], "text");
    // Unlesbares, Leeres und Beschädigtes bekommt ein Blatt mit der Endung.
    for (name, data) in [("b.xyz", &b"\0\x01\x02"[..]), ("leer.txt", b""), ("kaputt.zip", b"PK"), ("x.dmg", b"\0"), ("kaputt.mp3", b"\0"), ("kaputt.xlsx", b"PK"), ("kaputt.odt", &(0..=255).collect::<Vec<u8>>()), ("kaputt.doc", &(0..=255).collect::<Vec<u8>>()), ("kaputt.eml", b"")] {
        assert_eq!(look(dir, name, data)["type"], "sheet", "{name}");
    }
}

#[test]
fn mitgelieferte_bilder_werden_genutzt() {
    let temp = tempfile::tempdir().unwrap();
    let (dir, cache) = (temp.path(), temp.path().join("vorschau"));
    let mut raw = b"II*\0rohdaten".to_vec();
    raw.extend(jpeg(80, 80));
    raw.extend(jpeg(200, 100));
    let files = [("b.epub", packed(&[("innen.jpg", &jpeg(64, 64)), ("OEBPS/Cover.jpg", &jpeg(100, 200))]), (160, 320)),
        ("p.pages", packed(&[("preview.jpg", &jpeg(100, 200))]), (160, 320)), ("f.nef", raw, (320, 160))];
    for (id, (name, data, wanted)) in files.iter().enumerate() {
        let path = put(dir, name, data);
        let made = thumbnail(&cache, id as i64, &path, 1, 320).unwrap_or_else(|| panic!("{name} ohne Bild"));
        assert_eq!(image::image_dimensions(made).unwrap(), *wanted, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), *data, "Original verändert");
    }
    // Im dunklen Design zeichnet macOS RTF unlesbar, hier zählt der Auszug.
    let letter = put(dir, "brief.rtf", b"{\\rtf1\\ansi Guten Tag}");
    assert!(thumbnail(&cache, 8, &letter, 1, 320).is_none());
    assert_eq!(look(dir, "brief.rtf", b"{\\rtf1\\ansi Guten Tag}")["lines"][0], "Guten Tag");
    assert!(thumbnail(&cache, 9, &put(dir, "kaputt.jpg", b"\xff\xd8\xffx"), 1, 320).is_none());
}
