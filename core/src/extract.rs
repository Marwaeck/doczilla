use crate::{kind, mail, native};
use calamine::Reader;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const MAX_TEXT: usize = 1_500_000;
const MAX_FILE: u64 = 120_000_000;

#[derive(Debug, Default)]
pub struct Extracted {
    pub text: Option<String>,
    pub failed: bool,
    pub attachments: Vec<mail::Attachment>,
    /// Es gibt Seiten oder Anhänge, die nur als Bild vorliegen
    pub scans: bool,
    /// Betreff und Datum einer E-Mail
    pub title: Option<String>,
    pub dated: Option<i64>,
}

pub type Ocr = Box<dyn Fn(&Path) -> Option<String> + Send + Sync>;

/// Holt durchsuchbaren Text aus Dateien.
pub struct Extractor {
    /// PDFs werden in einem eigenen Prozess gelesen: Ein defektes PDF kann so weder abstürzen lassen noch blockieren.
    pub helper: Option<std::path::PathBuf>,
    /// Texterkennung für Scans und Fotos, falls das System sie bietet
    pub ocr: Option<Ocr>,
    pub temp: std::path::PathBuf,
}

impl Extractor {
    /// Lohnt sich für diese Datei die Texterkennung?
    pub fn wants_ocr(&self, ext: &str) -> bool {
        self.ocr.is_some() && ["pdf", "jpg", "jpeg", "png", "heic", "heif", "tif", "tiff", "webp"].contains(&ext)
    }

    /// Text aus einem Scan oder Foto, bei E-Mails aus allen gescannten Anhängen.
    pub fn recognize(&self, path: &Path, ext: &str) -> Option<String> {
        let text = if ext == "eml" || ext == "emlx" {
            let letter = mail::Letter::read(path).ok()?;
            let texts: Vec<String> = letter.parse()?.attachments.iter().filter(|part| !part.inline && self.wants_ocr(&part.ext)).filter_map(|part| {
                let (_, content) = letter.attachment(part.index).filter(|(_, content)| !content.is_empty())?;
                if self.has_text(&content, &part.ext) { return None; }
                self.with_temp(&content, &part.ext, |file| self.ocr.as_ref()?(file))?
            }).collect();
            texts.join("\n")
        } else {
            self.ocr.as_ref()?(path)?
        };
        (text.chars().filter(|c| c.is_alphanumeric()).count() > 8).then(|| cut(text))
    }

    fn has_text(&self, content: &[u8], ext: &str) -> bool {
        supported(ext) && self.bytes(content, ext, 2).text.is_some()
    }

    /// Legt einen Anhang kurz im Arbeitsordner der App ab, weil manche Leser eine Datei brauchen.
    fn with_temp<T>(&self, data: &[u8], ext: &str, work: impl FnOnce(&Path) -> T) -> Option<T> {
        std::fs::create_dir_all(&self.temp).ok()?;
        let file = self.temp.join(format!("anhang-{}-{:?}.{ext}", std::process::id(), std::thread::current().id()));
        let result = std::fs::write(&file, data).ok().map(|_| work(&file));
        let _ = std::fs::remove_file(&file);
        result
    }

    pub fn file(&self, path: &Path, ext: &str) -> Extracted {
        let Ok(meta) = path.metadata() else { return Extracted { failed: true, ..Default::default() } };
        if meta.len() > MAX_FILE || !supported(ext) {
            return Extracted { scans: meta.len() <= MAX_FILE && self.wants_ocr(ext), ..Default::default() };
        }
        if meta.is_dir() {
            // Pakete wie .rtfd
            return Extracted { text: native::textutil(path, "txt"), ..Default::default() };
        }
        if ext == "pdf" {
            return self.pdf(path);
        }
        if ["doc", "rtf", "odt"].contains(&ext) {
            if let Some(text) = native::textutil(path, "txt") {
                return Extracted { text: Some(cut(text)), ..Default::default() };
            }
        }
        if ext == "eml" || ext == "emlx" {
            return mail::Letter::read(path).map_or(Extracted { failed: true, ..Default::default() }, |letter| self.mail(&letter, 0));
        }
        match std::fs::read(path) {
            Ok(data) => self.bytes(&data, ext, 0),
            Err(_) => Extracted { failed: true, ..Default::default() },
        }
    }

    fn pdf(&self, path: &Path) -> Extracted {
        let text = match &self.helper {
            Some(helper) => {
                let mut command = Command::new(helper);
                command.arg("--extract-pdf").arg(path);
                native::run(&mut command, Duration::from_secs(45)).map(|d| String::from_utf8_lossy(&d).into_owned())
            }
            None => pdf_text(path),
        };
        match text {
            Some(text) if text.chars().filter(|c| c.is_alphanumeric()).count() > 8 => Extracted { text: Some(cut(text)), ..Default::default() },
            Some(_) => Extracted { scans: self.wants_ocr("pdf"), ..Default::default() }, // gescannt, ohne Textebene
            None => Extracted { failed: true, ..Default::default() },
        }
    }

    pub fn bytes(&self, data: &[u8], ext: &str, depth: u32) -> Extracted {
        if ext == "eml" || ext == "emlx" {
            return self.mail(&mail::Letter::new(data.to_vec()), depth);
        }
        let text = match ext {
            "pdf" => {
                return self.with_temp(data, "pdf", |file| self.pdf(file)).unwrap_or(Extracted { failed: true, ..Default::default() });
            }
            "docx" => zip_text(data, |name| name == "word/document.xml" || name.starts_with("word/footnotes") || name.starts_with("word/header")),
            "pptx" => zip_text(data, |name| name.starts_with("ppt/slides/slide") || name.starts_with("ppt/notesSlides/notes")),
            "odt" | "odp" => zip_text(data, |name| name == "content.xml"),
            "epub" => zip_text(data, |name| name.ends_with("html") || name.ends_with(".htm")),
            "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => sheets(data, 20_000).map(|sheets| {
                sheets.iter().flat_map(|s| s.rows.iter().map(|row| row.join(" "))).collect::<Vec<_>>().join("\n")
            }),
            "html" | "htm" => Some(strip_markup(&decode(data))),
            "rtf" => Some(strip_rtf(&decode(data))),
            _ => Some(decode(&data[..data.len().min(MAX_TEXT * 2)])),
        };
        match text {
            Some(text) => Extracted { text: Some(cut(text)), ..Default::default() },
            None => Extracted { failed: true, ..Default::default() },
        }
    }

    /// E-Mail samt Inhalt der Anhänge, damit die Suche auch PDFs in E-Mails findet.
    fn mail(&self, letter: &mail::Letter, depth: u32) -> Extracted {
        let Some(message) = letter.parse() else { return Extracted { failed: true, ..Default::default() } };
        let mut text = [&message.subject, &message.from, &message.to, &message.cc, &message.text].map(String::as_str).join("\n");
        let mut scans = false;
        for part in &message.attachments {
            text.push('\n');
            text.push_str(&part.name);
            if part.inline || part.size == 0 || depth >= 2 { continue; }
            if !supported(&part.ext) {
                scans |= depth == 0 && self.wants_ocr(&part.ext);
                continue;
            }
            if let Some((_, content)) = letter.attachment(part.index) {
                let inner = self.bytes(&content, &part.ext, depth + 1);
                scans |= depth == 0 && inner.scans;
                if let Some(inner) = inner.text {
                    text.push('\n');
                    text.push_str(&inner);
                }
            }
        }
        Extracted { text: Some(cut(text)), failed: false, attachments: message.attachments, scans, title: Some(message.subject), dated: message.date }
    }
}

pub fn supported(ext: &str) -> bool {
    ["pdf", "eml", "emlx", "docx", "doc", "rtf", "rtfd", "odt", "odp", "pptx", "epub", "xlsx", "xls", "xlsm", "xlsb", "ods",
        "txt", "md", "markdown", "tex", "log", "csv", "tsv"].contains(&ext) || kind::CODE.contains(&ext)
}

pub fn pdf_text(path: &Path) -> Option<String> {
    std::panic::catch_unwind(|| pdf_extract::extract_text(path).ok()).ok().flatten()
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) { end -= 1; }
        text.truncate(end);
    }
    text
}

/// UTF-8, UTF-16 mit Kennung, sonst Windows-1252 (ältere deutsche Texte).
pub fn decode(data: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(data) {
        return encoding.decode(data).0.into_owned();
    }
    match std::str::from_utf8(data) {
        Ok(text) => text.to_string(),
        // Am Ende abgeschnittenes Zeichen
        Err(error) if error.error_len().is_none() => String::from_utf8_lossy(&data[..error.valid_up_to()]).into_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(data).0.into_owned(),
    }
}

/// Texte passender Einträge eines Office-Archivs, in natürlicher Reihenfolge (Folie 2 vor Folie 10).
pub fn zip_parts(data: &[u8], wanted: impl Fn(&str) -> bool) -> Option<Vec<(String, String)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    let mut parts = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else { continue };
        let Ok(name) = entry.name().map(|name| name.to_string()) else { continue };
        if !wanted(&name) { continue; }
        let mut raw = Vec::new();
        if entry.take(60_000_000).read_to_end(&mut raw).is_ok() {
            parts.push((name, strip_markup(&decode(&raw))));
        }
    }
    parts.sort_by(|a, b| crate::query::natural(&a.0, &b.0));
    Some(parts)
}

fn zip_text(data: &[u8], wanted: impl Fn(&str) -> bool) -> Option<String> {
    zip_parts(data, wanted).map(|parts| parts.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join("\n\n"))
}

/// Entfernt HTML- und XML-Auszeichnung, Absätze werden zu Zeilen.
pub fn strip_markup(source: &str) -> String {
    let mut out = String::with_capacity(source.len() / 3);
    let mut rest = source;
    while let Some(start) = rest.find('<') {
        push_decoded(&mut out, &rest[..start]);
        rest = &rest[start..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else { rest = ""; break };
        let tag = rest[1..end].to_ascii_lowercase();
        rest = &rest[end + 1..];
        let name = tag.trim_start_matches('/').split([' ', '/', '\n', '\t']).next().unwrap_or("");
        if !tag.starts_with('/') && !tag.ends_with('/') && (name == "script" || name == "style") {
            let close = format!("</{name}");
            let found = rest.char_indices().find(|(at, c)| *c == '<' && rest[*at..].len() >= close.len()
                && rest.as_bytes()[*at..*at + close.len()].eq_ignore_ascii_case(close.as_bytes()));
            rest = found.map_or("", |(at, _)| &rest[at..]);
            continue;
        }
        let local = name.rsplit(':').next().unwrap_or(name);
        if ["p", "br", "div", "tr", "li", "h", "h1", "h2", "h3", "h4", "h5", "h6", "row"].contains(&local) {
            if !out.ends_with('\n') && !out.is_empty() { out.push('\n'); }
        } else if ["tab", "td", "th", "tc", "cell"].contains(&local) && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
    }
    push_decoded(&mut out, rest);
    out.trim().to_string()
}

fn push_decoded(out: &mut String, text: &str) {
    if text.trim().is_empty() {
        if !text.is_empty() && !out.ends_with([' ', '\n']) && !text.contains('\n') { out.push(' '); }
        return;
    }
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(end, _)| end);
        let decoded = entity.and_then(|end| {
            let name = &rest[1..end];
            Some(match name {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ',
                "auml" => 'ä', "ouml" => 'ö', "uuml" => 'ü', "Auml" => 'Ä', "Ouml" => 'Ö', "Uuml" => 'Ü',
                "szlig" => 'ß', "euro" => '€', "ndash" => '–', "mdash" => '—',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let value = match code.strip_prefix(['x', 'X']) { Some(hex) => u32::from_str_radix(hex, 16), None => code.parse() };
                    char::from_u32(value.ok()?)?
                }
            })
        });
        match (decoded, entity) {
            (Some(c), Some(end)) => { out.push(c); rest = &rest[end + 1..]; }
            _ => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out.push_str(rest);
}

fn strip_rtf(source: &str) -> String {
    let mut out = String::new();
    let mut chars = source.chars().peekable();
    let (mut depth, mut skip) = (0i32, None::<i32>);
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                depth += 1;
                let head: String = chars.clone().take(12).collect();
                if skip.is_none() && ["\\*", "\\fonttbl", "\\colortbl", "\\stylesheet", "\\info", "\\pict"].iter().any(|h| head.starts_with(h)) {
                    skip = Some(depth);
                }
            }
            '}' => { if skip == Some(depth) { skip = None; } depth -= 1; }
            '\\' => match chars.next() {
                Some('\'') => {
                    let hex: String = chars.by_ref().take(2).collect();
                    if let (Ok(byte), None) = (u8::from_str_radix(&hex, 16), skip) {
                        out.push_str(&encoding_rs::WINDOWS_1252.decode(&[byte]).0);
                    }
                }
                Some(first) if first.is_ascii_alphabetic() => {
                    let mut word = String::from(first);
                    while let Some(n) = chars.next_if(|n| n.is_ascii_alphanumeric() || *n == '-') { word.push(n); }
                    chars.next_if_eq(&' ');
                    if skip.is_none() {
                        if word == "par" || word == "line" { out.push('\n'); }
                        if let Some(code) = word.strip_prefix('u').and_then(|n| n.parse::<i32>().ok()) {
                            if let Some(c) = char::from_u32(if code < 0 { code + 65536 } else { code } as u32) { out.push(c); }
                            chars.next_if_eq(&'?');
                        }
                    }
                }
                Some(other) if skip.is_none() && "\\{}".contains(other) => out.push(other),
                _ => {}
            },
            '\r' | '\n' => {}
            c if skip.is_none() => out.push(c),
            _ => {}
        }
    }
    out
}

#[derive(serde::Serialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub total: usize,
}

pub fn sheets(data: &[u8], limit: usize) -> Option<Vec<Sheet>> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(data.to_vec())).ok()?;
    Some(book.sheet_names().to_vec().into_iter().filter_map(|name| {
        let range = book.worksheet_range(&name).ok()?;
        let rows = range.rows().take(limit).map(|row| row.iter().take(200).map(cell).collect()).collect();
        Some(Sheet { name, rows, total: range.height() })
    }).collect())
}

fn cell(value: &calamine::Data) -> String {
    use calamine::Data;
    match value {
        Data::Empty => String::new(),
        Data::Float(number) => {
            let text = format!("{number:.10}");
            text.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
        }
        Data::Bool(value) => if *value { "Wahr" } else { "Falsch" }.to_string(),
        Data::DateTime(date) => date.as_datetime().map_or_else(|| value.to_string(), |d| {
            let format = if d.time() == chrono::NaiveTime::MIN { "%d.%m.%Y" } else { "%d.%m.%Y %H:%M" };
            d.format(format).to_string()
        }),
        other => other.to_string(),
    }
}

/// CSV mit Trennzeichen-Erkennung und Anführungszeichen.
pub fn csv(text: &str, limit: usize) -> Sheet {
    let head = text.lines().next().unwrap_or("");
    let separator = [';', '\t', ',', '|'].into_iter().max_by_key(|s| (head.matches(*s).count(), *s == ';')).unwrap_or(';');
    let (mut rows, mut row, mut field, mut quoted, mut total) = (Vec::new(), Vec::new(), String::new(), false, 0);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut finish = |row: &mut Vec<String>, field: &mut String| {
        row.push(std::mem::take(field));
        total += 1;
        let done = std::mem::take(row);
        if rows.len() < limit { rows.push(done); }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => { chars.next(); field.push('"'); }
            '"' if quoted || field.is_empty() => quoted = !quoted,
            c if c == separator && !quoted => row.push(std::mem::take(&mut field)),
            '\r' if !quoted => {}
            '\n' if !quoted => finish(&mut row, &mut field),
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() { finish(&mut row, &mut field); }
    Sheet { name: String::new(), rows, total }
}
