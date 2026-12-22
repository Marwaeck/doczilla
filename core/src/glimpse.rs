//! Auszug aus einer Datei für die Galerie, wenn es kein Bild von ihr gibt: erste Zeilen, Tabellenkopf, Betreff, Archivinhalt.
use crate::extract::{self, Extractor};
use crate::{kind, mail, native};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const LINES: usize = 34;
const WIDTH: usize = 90;
/// Größere Dokumente ganz zu öffnen, nur um eine Kachel zu füllen, lohnt sich nicht.
const MAX_FILE: u64 = 40_000_000;

/// Gibt es nichts Lesbares, zeichnet die Oberfläche ein Blatt mit der Dateiendung ("sheet").
pub fn glimpse(path: &Path, ext: &str, extractor: &Extractor) -> Value {
    content(path, ext, extractor).unwrap_or_else(|| json!({"type": "sheet"}))
}

fn content(path: &Path, ext: &str, extractor: &Extractor) -> Option<Value> {
    let small = path.metadata().ok()?.len() <= MAX_FILE;
    match ext {
        "eml" | "emlx" if small => {
            let mail = mail::Letter::read(path).ok()?.parse()?;
            let files: Vec<&str> = mail.attachments.iter().filter(|part| !part.inline).map(|part| part.name.as_str()).take(3).collect();
            Some(json!({"type": "mail", "from": short(&mail.from), "subject": short(&mail.subject), "lines": lines(&mail.text), "files": files}))
        }
        "csv" | "tsv" => table(extract::csv(&head(path)?, 16)),
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" if small =>
            extract::sheets(&std::fs::read(path).ok()?, 16)?.into_iter().find(|sheet| !sheet.rows.is_empty()).and_then(table),
        "txt" | "md" | "markdown" | "tex" | "log" => text(&head(path)?, false),
        _ if kind::CODE.contains(&ext) => text(&head(path)?, true),
        _ => match kind::kind_of(ext) {
            "archive" => archive(path, ext),
            "audio" => sound(path),
            "video" | "image" => None,
            "other" => text(&head(path)?, false),
            _ if small && extract::supported(ext) => text(&extractor.file(path, ext).text.filter(|text| readable(text))?, false),
            _ => None,
        },
    }
}

/// Anfang einer Textdatei. Binäres erkennt man an Nullbytes und ungültigen Zeichen.
fn head(path: &Path) -> Option<String> {
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(24_000).read_to_end(&mut data).ok()?;
    let wide = data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]);
    if !wide {
        if data.contains(&0) { return None; }
        // Der Schnitt kann mitten in einem Zeichen liegen.
        if let Err(error) = std::str::from_utf8(&data) {
            if error.error_len().is_none() { let end = error.valid_up_to(); data.truncate(end); }
        }
    }
    Some(extract::decode(&data)).filter(|text| readable(text))
}

/// Aus beschädigten Dokumenten kommt sonst Zeichensalat.
fn readable(text: &str) -> bool {
    let odd = text.chars().filter(|c| (c.is_control() && !c.is_whitespace()) || *c == '\u{fffd}').count();
    odd * 50 <= text.chars().count()
}

fn short(line: &str) -> String { line.trim_end().chars().take(WIDTH).map(|c| if c == '\t' { ' ' } else { c }).collect() }

fn lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(short) {
        if line.trim().is_empty() && out.last().is_none_or(String::is_empty) { continue; }
        out.push(if line.trim().is_empty() { String::new() } else { line });
        if out.len() == LINES { break; }
    }
    out
}

fn text(text: &str, code: bool) -> Option<Value> {
    let lines = lines(text);
    (!lines.is_empty()).then(|| json!({"type": "text", "lines": lines, "code": code}))
}

fn table(sheet: extract::Sheet) -> Option<Value> {
    let rows: Vec<Vec<String>> = sheet.rows.iter().take(16).map(|row| row.iter().take(5).map(|cell| cell.chars().take(24).collect()).collect()).collect();
    (!rows.is_empty()).then(|| json!({"type": "table", "rows": rows}))
}

fn archive(path: &Path, ext: &str) -> Option<Value> {
    let (names, total) = if ext == "zip" {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
        let names = (0..archive.len().min(LINES)).filter_map(|index| Some(archive.by_index_raw(index).ok()?.name().ok()?.to_string())).collect::<Vec<_>>();
        (names, archive.len())
    } else {
        // Das tar von macOS liest auch 7z, RAR, ISO und PKG.
        let mut command = Command::new("/usr/bin/tar");
        command.arg("-tf").arg(path);
        let list = String::from_utf8_lossy(&native::run(&mut command, Duration::from_secs(8))?).into_owned();
        (list.lines().take(LINES).map(str::to_string).collect(), list.lines().count())
    };
    (total > 0).then(|| json!({"type": "list", "total": total, "names": names.iter().map(|name| short(name)).collect::<Vec<_>>()}))
}

fn sound(path: &Path) -> Option<Value> {
    use lofty::prelude::*;
    let owned = path.to_path_buf();
    std::panic::catch_unwind(move || {
        let file = lofty::read_from_path(owned).ok()?;
        let tag = file.primary_tag().or_else(|| file.first_tag());
        let get = |key| tag.and_then(|tag| tag.get_string(key)).map(short);
        Some(json!({"type": "sound", "title": get(ItemKey::TrackTitle), "artist": get(ItemKey::TrackArtist), "seconds": file.properties().duration().as_secs()}))
    }).ok().flatten()
}
