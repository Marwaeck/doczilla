//! Stellt aus Seiten vorhandener PDFs neue PDFs zusammen: zusammenfügen, trennen, drehen, ordnen.
//! Die Quellen werden nur gelesen. Das Ergebnis entsteht immer als neue Datei.
use anyhow::{bail, Context, Result};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

/// Eine Seite des Ergebnisses
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Page {
    /// Stelle in der Liste der Quellen
    pub source: usize,
    /// Seitennummer ab 1
    pub page: u32,
    /// Zusätzliche Drehung im Uhrzeigersinn: 0, 90, 180 oder 270
    #[serde(default)]
    pub turn: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Info {
    pub pages: usize,
    /// Trägt eine digitale Unterschrift. Sie gilt nur für das Original.
    pub signed: bool,
}

const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

pub fn open(data: &[u8]) -> Result<Document> {
    let loaded = std::panic::catch_unwind(|| Document::load_mem(data)).ok().and_then(Result::ok);
    let document = loaded.context("Dieses PDF ist beschädigt oder geschützt und lässt sich nicht bearbeiten.")?;
    if document.is_encrypted() || document.was_encrypted() { bail!("Dieses PDF ist geschützt und lässt sich nicht bearbeiten."); }
    if document.get_pages().is_empty() { bail!("Dieses PDF enthält keine Seiten."); }
    Ok(document)
}

pub fn info(document: &Document) -> Info {
    let signed = document.objects.values().any(|object| object.as_dict().is_ok_and(|dict| dict.has(b"ByteRange") && dict.has(b"Contents")));
    Info { pages: document.get_pages().len(), signed }
}

/// Wert einer Seite, notfalls von einem übergeordneten Knoten geerbt
fn inherited(document: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut at = page;
    let mut seen = HashSet::new();
    while seen.insert(at) {
        let node = document.get_dictionary(at).ok()?;
        if let Ok(value) = node.get(key) { return Some(value.clone()); }
        at = node.get(b"Parent").and_then(Object::as_reference).ok()?;
    }
    None
}

fn turned(document: &Document, page: ObjectId, turn: i64) -> i64 {
    let now = inherited(document, page, b"Rotate").and_then(|value| document.dereference(&value).ok().and_then(|(_, value)| value.as_i64().ok())).unwrap_or(0);
    (now + turn).rem_euclid(360)
}

/// Direktes oder verwiesenes Wörterbuch
fn dict_of(document: &Document, value: Option<&Object>) -> Option<Dictionary> {
    document.dereference(value?).ok()?.1.as_dict().ok().cloned()
}

fn list_of(document: &Document, value: Option<&Object>) -> Vec<Object> {
    value.and_then(|value| document.dereference(value).ok()).and_then(|(_, value)| value.as_array().ok().cloned()).unwrap_or_default()
}

/// Entfernt Formularfelder, deren Kästchen auf weggelassenen Seiten lagen. Liefert, ob vom Feld etwas übrig ist.
fn keep_field(document: &mut Document, id: ObjectId, seen: &mut HashSet<ObjectId>) -> bool {
    if !seen.insert(id) { return false; }
    let Ok(field) = document.get_dictionary(id) else { return false };
    if !field.has(b"Kids") { return true; }
    let kids: Vec<Object> = list_of(document, field.get(b"Kids").ok()).into_iter()
        .filter(|kid| kid.as_reference().is_ok_and(|kid| keep_field(document, kid, seen))).collect();
    let left = !kids.is_empty();
    if left { if let Ok(field) = document.get_dictionary_mut(id) { field.set("Kids", kids); } } else { document.objects.remove(&id); }
    left
}

/// Baut ein neues PDF aus den gewählten Seiten.
pub fn build(sources: &[Document], pages: &[Page]) -> Result<Vec<u8>> {
    if pages.is_empty() { bail!("Es ist keine Seite ausgewählt."); }
    let numbers: Vec<_> = sources.iter().map(Document::get_pages).collect();
    let mut used = HashSet::new();
    for page in pages {
        if numbers.get(page.source).is_none_or(|numbers| !numbers.contains_key(&page.page)) { bail!("Seite {} gibt es nicht.", page.page); }
        if page.turn % 90 != 0 { bail!("Seiten lassen sich nur in Schritten von 90 Grad drehen."); }
        if !used.insert((page.source, page.page)) { bail!("Seite {} kommt doppelt vor.", page.page); }
    }
    let first = pages[0].source;
    let whole = pages.len() == numbers[first].len() && pages.iter().enumerate().all(|(index, page)| page.source == first && page.page == index as u32 + 1);
    let mut result = if whole { rotated(&sources[first], pages) } else { assembled(sources, pages)? };
    result.max_id = result.objects.keys().map(|(number, _)| *number).max().unwrap_or(0);
    let mut data = Vec::new();
    result.save_to(&mut data).context("Das neue PDF lässt sich nicht erzeugen.")?;
    // Erst wenn sich das Ergebnis wieder lesen lässt, kommt es auf die Festplatte.
    if open(&data)?.get_pages().len() != pages.len() { bail!("Das neue PDF ist unvollständig. Es wurde nichts gesichert."); }
    Ok(data)
}

/// Alle Seiten in alter Reihenfolge: Nur die Drehung ändert sich, Lesezeichen und Anhänge bleiben.
fn rotated(source: &Document, pages: &[Page]) -> Document {
    let mut document = source.clone();
    let numbers = document.get_pages();
    for page in pages.iter().filter(|page| page.turn != 0) {
        let id = numbers[&page.page];
        let turn = turned(&document, id, page.turn);
        if let Ok(dict) = document.get_dictionary_mut(id) { dict.set("Rotate", turn); }
    }
    document
}

fn assembled(sources: &[Document], pages: &[Page]) -> Result<Document> {
    let mut result = Document::with_version("1.7");
    let tree = result.new_object_id();
    let mut next = tree.0 + 1;
    let mut placed: HashMap<(usize, u32), ObjectId> = HashMap::new();
    let (mut fields, mut form) = (Vec::new(), None::<Dictionary>);
    let (mut layers, mut hidden) = (Vec::new(), Vec::new());
    let mut order: Vec<usize> = Vec::new();
    for page in pages { if !order.contains(&page.source) { order.push(page.source); } }
    for index in order {
        let mut part = sources[index].clone();
        part.renumber_objects_with(next);
        next = part.objects.keys().map(|(number, _)| *number).max().unwrap_or(next) + 1;
        let numbers = part.get_pages();
        let wanted: HashMap<u32, i64> = pages.iter().filter(|page| page.source == index).map(|page| (page.page, page.turn)).collect();
        // Angaben von übergeordneten Knoten auf die Seite holen, bevor der alte Seitenbaum wegfällt
        for (number, id) in &numbers {
            let Some(turn) = wanted.get(number) else { continue };
            let turn = turned(&part, *id, *turn);
            let found: Vec<(&[u8], Object)> = INHERITED.iter().filter_map(|key| Some((*key, inherited(&part, *id, key)?))).collect();
            let page = part.get_dictionary_mut(*id).context("Eine Seite ist nicht lesbar.")?;
            for (key, value) in found { page.set(key, value); }
            page.set("Rotate", turn);
            page.set("Parent", tree);
            page.remove(b"B");
            placed.insert((index, *number), *id);
        }
        let catalog = part.catalog().cloned().unwrap_or_default();
        // Weggelassene Seiten samt Anmerkungen ganz entfernen, sonst steckte ihr Inhalt noch in der neuen Datei.
        let left_out: Vec<ObjectId> = numbers.iter().filter(|(number, _)| !wanted.contains_key(number)).map(|(_, id)| *id).collect();
        let kept: HashSet<ObjectId> = numbers.iter().filter(|(number, _)| wanted.contains_key(number))
            .flat_map(|(_, id)| list_of(&part, part.get_dictionary(*id).ok().and_then(|page| page.get(b"Annots").ok()))).filter_map(|note| note.as_reference().ok()).collect();
        for id in left_out {
            let notes = list_of(&part, part.get_dictionary(id).ok().and_then(|page| page.get(b"Annots").ok()));
            for note in notes.iter().filter_map(|note| note.as_reference().ok()).filter(|note| !kept.contains(note)) { part.objects.remove(&note); }
            part.objects.remove(&id);
        }
        if let Some(found) = dict_of(&part, catalog.get(b"AcroForm").ok()) {
            let mut seen = HashSet::new();
            for field in list_of(&part, found.get(b"Fields").ok()).into_iter().filter_map(|field| field.as_reference().ok()) {
                if keep_field(&mut part, field, &mut seen) { fields.push(Object::Reference(field)); }
            }
            form.get_or_insert(found);
        }
        if let Some(found) = dict_of(&part, catalog.get(b"OCProperties").ok()) {
            layers.extend(list_of(&part, found.get(b"OCGs").ok()));
            if let Some(shown) = dict_of(&part, found.get(b"D").ok()) { hidden.extend(list_of(&part, shown.get(b"OFF").ok())); }
        }
        result.objects.extend(part.objects);
    }
    let kids: Vec<Object> = pages.iter().map(|page| Object::Reference(placed[&(page.source, page.page)])).collect();
    result.objects.insert(tree, dictionary! { "Type" => "Pages", "Count" => pages.len() as i64, "Kids" => kids }.into());
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    if let Some(mut form) = form.filter(|_| !fields.is_empty()) {
        form.set("Fields", fields);
        for key in [&b"XFA"[..], b"SigFlags", b"CO"] { form.remove(key); }
        catalog.set("AcroForm", form);
    }
    if !layers.is_empty() { catalog.set("OCProperties", dictionary! { "OCGs" => layers, "D" => dictionary! { "OFF" => hidden } }); }
    result.max_id = next;
    let catalog = result.add_object(catalog);
    result.trailer.set("Root", catalog);
    result.prune_objects();
    Ok(result)
}

/// Macht aus fertig zugeschnittenen JPEG-Bildern ein PDF, eine Seite je Bild. Die Bilder werden unverändert eingebettet.
pub fn from_photos(photos: &[Vec<u8>]) -> Result<Vec<u8>> {
    use image::ImageDecoder;
    if photos.is_empty() { bail!("Es fehlt mindestens eine Seite."); }
    let mut document = Document::with_version("1.5");
    let tree = document.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for photo in photos {
        let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(photo)).context("Eine Seite ist kein gültiges Bild.")?;
        let (wide, high) = decoder.dimensions();
        if wide.min(high) < 16 { bail!("Eine Seite ist zu klein."); }
        let space = match decoder.original_color_type() {
            image::ExtendedColorType::L8 => "DeviceGray",
            image::ExtendedColorType::Rgb8 => "DeviceRGB",
            _ => bail!("Eine Seite hat ein Farbformat, das DocZilla nicht einbetten kann."),
        };
        // Ungefähr DIN A4 wird genau DIN A4. Alles andere, etwa ein Kassenzettel, bekommt 200 Punkte je Zoll.
        let ratio = f64::from(high) / f64::from(wide);
        let near = |want: f64| (ratio / want - 1.0).abs() < 0.05;
        let (width, height) = if near(842.0 / 595.0) { (595.0, 842.0) } else if near(595.0 / 842.0) { (842.0, 595.0) } else { (f64::from(wide) * 0.36, f64::from(high) * 0.36) };
        let picture = document.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(wide), "Height" => i64::from(high),
            "ColorSpace" => space, "BitsPerComponent" => 8, "Filter" => "DCTDecode" }, photo.clone()));
        let content = document.add_object(Stream::new(dictionary! {}, format!("q {width:.2} 0 0 {height:.2} 0 0 cm /Bild Do Q").into_bytes()));
        kids.push(document.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(width as f32), Object::Real(height as f32)],
            "Resources" => dictionary! { "XObject" => dictionary! { "Bild" => picture } } }).into());
    }
    document.objects.insert(tree, dictionary! { "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids }.into());
    let root = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    document.trailer.set("Root", root);
    let mut data = Vec::new();
    document.save_to(&mut data)?;
    Ok(data)
}

/// Schreibt eine neue Datei. Vorhandene Dateien überschreibt DocZilla nie.
pub fn write_new(target: &Path, data: &[u8]) -> Result<()> {
    let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(target) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => bail!("„{name}“ gibt es dort schon. Bitte wähle einen anderen Namen, DocZilla überschreibt keine Dokumente."),
        Err(error) => return Err(error).context(format!("„{name}“ lässt sich nicht anlegen.")),
    };
    let done = file.write_all(data).and_then(|()| file.sync_all());
    if done.is_err() { let _ = std::fs::remove_file(target); }
    done.context(format!("„{name}“ lässt sich nicht sichern."))
}
