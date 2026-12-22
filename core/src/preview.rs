use crate::{extract, kind, mail, native};
use serde_json::{json, Value};
use std::io::Cursor;
use std::path::Path;

const TEXT_LIMIT: usize = 1_000_000;
const ROWS: usize = 2_000;

/// Beschreibt, wie die Oberfläche eine Datei zeigen soll. `url` liefert die Rohdaten.
pub fn describe(path: Option<&Path>, ext: &str, url: &str, load: &dyn Fn() -> std::io::Result<Vec<u8>>) -> Value {
    let read = || load().map_err(|error| json!({"type": "none", "reason": format!("Die Datei lässt sich nicht lesen: {error}")}));
    macro_rules! data { () => { match read() { Ok(data) => data, Err(value) => return value } } }
    match ext {
        "pdf" => json!({"type": "pdf", "url": url}),
        "eml" | "emlx" => match match path {
            Some(path) => mail::Letter::read(path).ok().and_then(|letter| letter.parse()),
            None => mail::parse(&data!()),
        } {
            Some(mail) => json!({"type": "mail", "subject": mail.subject, "from": mail.from, "to": mail.to, "cc": mail.cc,
                "date": mail.date, "html": mail.html, "text": mail.text, "attachments": mail.attachments}),
            None => json!({"type": "none", "reason": "Die E-Mail ist beschädigt oder leer."}),
        },
        "docx" => json!({"type": "docx", "url": url}),
        "doc" | "rtf" | "rtfd" | "odt" => {
            if let Some(html) = path.and_then(|path| native::textutil(path, "html")) {
                return json!({"type": "html", "html": html});
            }
            if ext == "rtfd" || ext == "doc" { return image_fallback(path); }
            text(extract::Extractor { helper: None, ocr: None, temp: std::env::temp_dir() }.bytes(&data!(), ext, 9).text.unwrap_or_default(), "", false)
        }
        "md" | "markdown" => {
            let data = data!();
            let source = extract::decode(&data[..data.len().min(TEXT_LIMIT)]);
            json!({"type": "markdown", "html": markdown(&source), "text": source})
        }
        "csv" | "tsv" => json!({"type": "table", "sheets": [extract::csv(&extract::decode(&data!()), ROWS)]}),
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => match extract::sheets(&data!(), ROWS) {
            Some(sheets) => json!({"type": "table", "sheets": sheets}),
            None => json!({"type": "none", "reason": "Die Tabelle ist geschützt oder beschädigt."}),
        },
        "pptx" | "odp" => {
            let slides = extract::zip_parts(&data!(), |name| name.starts_with("ppt/slides/slide") || name == "content.xml").unwrap_or_default();
            json!({"type": "slides", "image": path.is_some(), "slides": slides.into_iter().map(|(_, text)| text).collect::<Vec<_>>()})
        }
        "zip" => match entries(data!()) {
            Some(entries) => json!({"type": "archive", "entries": entries}),
            None => json!({"type": "none", "reason": "Das Archiv ist beschädigt."}),
        },
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "svg" | "bmp" | "avif" => json!({"type": "image", "url": url}),
        // Kann nur die Safari-Technik von macOS direkt zeigen.
        "heic" | "heif" | "tif" | "tiff" if cfg!(target_os = "macos") => json!({"type": "image", "url": url}),
        "txt" | "log" | "tex" => { let data = data!(); let cut = data.len() > TEXT_LIMIT; text(extract::decode(&data[..data.len().min(TEXT_LIMIT)]), "", cut) }
        _ if kind::CODE.contains(&ext) => { let data = data!(); let cut = data.len() > TEXT_LIMIT; text(extract::decode(&data[..data.len().min(TEXT_LIMIT)]), ext, cut) }
        _ => match kind::kind_of(ext) {
            kind @ ("video" | "audio") => json!({"type": kind, "url": url}),
            _ => image_fallback(path),
        },
    }
}

fn text(text: String, lang: &str, cut: bool) -> Value {
    json!({"type": "text", "text": text, "lang": lang, "cut": cut})
}

fn image_fallback(path: Option<&Path>) -> Value {
    if path.is_some() { json!({"type": "quicklook"}) } else { json!({"type": "none", "reason": "Für diesen Dateityp gibt es keine Vorschau."}) }
}

/// Eingebettetes HTML wird als Text gezeigt, Links verlieren gefährliche Ziele.
fn markdown(source: &str) -> String {
    use pulldown_cmark::{html, Event, Options, Parser, Tag};
    let events = Parser::new_ext(source, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            let safe = ["https://", "http://", "mailto:", "#"].iter().any(|p| dest_url.starts_with(p));
            Event::Start(Tag::Link { link_type, dest_url: if safe { dest_url } else { "#".into() }, title, id })
        }
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

fn entries(data: Vec<u8>) -> Option<Vec<Value>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    Some((0..archive.len().min(5_000)).filter_map(|index| {
        let entry = archive.by_index_raw(index).ok()?;
        let name = entry.name().ok()?.to_string();
        Some(json!({"name": name, "size": entry.size()}))
    }).collect())
}
