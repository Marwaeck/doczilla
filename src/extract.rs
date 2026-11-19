//! Reads the words out of a document, read-only. Nothing is written back.

use std::io::Read;
use std::path::Path;

pub const MAX_TEXT: usize = 200_000;
const MAX_PLAIN_READ: u64 = 6 * 1024 * 1024;
const MAX_PDF: u64 = 60 * 1024 * 1024;
const MAX_LEGACY: u64 = 30 * 1024 * 1024;

/// Returns the readable text and, if useful, a short note for the person.
pub fn extract(path: &Path, ext: &str, size: u64) -> (String, Option<String>) {
    let res: Result<(String, Option<String>), String> = match ext {
        "txt" | "md" | "markdown" | "log" | "json" | "yaml" | "yml" | "ini" | "rst" | "org"
        | "nfo" | "tex" | "csv" | "tsv" | "vcf" | "ics" => read_plain(path).map(|t| (t, None)),
        "html" | "htm" | "xml" => read_plain(path).map(|t| (strip_markup(&t), None)),
        "rtf" => read_plain(path).map(|t| (strip_rtf(&t), None)),
        "docx" | "docm" | "dotx" => zip_text(path, |n| {
            n == "word/document.xml"
                || n.starts_with("word/header")
                || n.starts_with("word/footer")
                || n == "word/footnotes.xml"
        })
        .map(|t| (t, None)),
        "xlsx" | "xlsm" => zip_text(path, |n| {
            n == "xl/sharedStrings.xml" || (n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
        })
        .map(|t| (t, None)),
        "pptx" | "ppsx" => zip_text(path, |n| {
            (n.starts_with("ppt/slides/slide") || n.starts_with("ppt/notesSlides/"))
                && n.ends_with(".xml")
        })
        .map(|t| (t, None)),
        "odt" | "ods" | "odp" => zip_text(path, |n| n == "content.xml").map(|t| (t, None)),
        "epub" => zip_text(path, |n| {
            n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm")
        })
        .map(|t| (t, None)),
        "pdf" => {
            if size > MAX_PDF {
                Ok((String::new(), Some("Sehr große PDF – nur Dateiname durchsuchbar".into())))
            } else {
                read_pdf(path)
            }
        }
        "doc" | "dot" | "xls" | "ppt" | "pps" | "wps" | "msg" | "xlsb" => {
            if size > MAX_LEGACY {
                Ok((String::new(), Some("Sehr große Datei – nur Dateiname durchsuchbar".into())))
            } else {
                legacy_strings(path).map(|t| {
                    (t, Some("Älteres Office-Format – Text wurde grob gelesen".into()))
                })
            }
        }
        "pages" | "numbers" | "key" => Ok((
            String::new(),
            Some("Apple-iWork-Format – nur Dateiname durchsuchbar".into()),
        )),
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "tif" | "tiff" | "gif" | "bmp" | "webp" => Ok((
            String::new(),
            Some("Bild – nur Dateiname durchsuchbar".into()),
        )),
        _ => Ok((String::new(), Some("Nur Dateiname durchsuchbar".into()))),
    };
    match res {
        Ok((t, note)) => {
            let t = tidy(&t);
            let note = if t.trim().is_empty() && note.is_none() {
                Some("Kein lesbarer Text gefunden – nur Dateiname durchsuchbar".into())
            } else {
                note
            };
            (t, note)
        }
        Err(e) => (String::new(), Some(format!("Konnte nicht gelesen werden ({e})"))),
    }
}

fn read_plain(path: &Path) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| short_err(&e))?;
    let mut buf = Vec::new();
    f.take(MAX_PLAIN_READ)
        .read_to_end(&mut buf)
        .map_err(|e| short_err(&e))?;
    Ok(decode_bytes(&buf))
}

pub fn decode_bytes(buf: &[u8]) -> String {
    let buf = buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(buf);
    match std::str::from_utf8(buf) {
        Ok(s) => s.to_owned(),
        Err(e) if e.valid_up_to() + 4 >= buf.len() => {
            String::from_utf8_lossy(buf).into_owned()
        }
        // Not UTF-8: treat as Latin-1 / Windows-1252, the usual older default.
        Err(_) => buf.iter().map(|&b| b as char).collect(),
    }
}

fn short_err(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "keine Berechtigung".into(),
        std::io::ErrorKind::NotFound => "nicht gefunden".into(),
        _ => e.to_string(),
    }
}

fn zip_text(path: &Path, want: impl Fn(&str) -> bool) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| short_err(&e))?;
    let mut z = zip::ZipArchive::new(f).map_err(|_| "kein gültiges Dokument".to_string())?;
    let mut names: Vec<String> = z.file_names().filter(|n| want(n)).map(String::from).collect();
    names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
    let mut out = String::new();
    for n in names {
        if out.len() > MAX_TEXT {
            break;
        }
        if let Ok(mut e) = z.by_name(&n) {
            let mut s = String::new();
            if (&mut e).take(20 * 1024 * 1024).read_to_string(&mut s).is_ok() {
                out.push_str(&strip_markup(&s));
                out.push('\n');
            }
        }
    }
    Ok(out)
}

fn natural_key(s: &str) -> (String, u64) {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let prefix: String = s.chars().filter(|c| !c.is_ascii_digit()).collect();
    (prefix, digits.parse().unwrap_or(0))
}

fn read_pdf(path: &Path) -> Result<(String, Option<String>), String> {
    let bytes = std::fs::read(path).map_err(|e| short_err(&e))?;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem(&bytes)
    }));
    match r {
        Ok(Ok(t)) if !t.trim().is_empty() => Ok((t, None)),
        Ok(Ok(_)) => Ok((
            String::new(),
            Some("PDF ohne Textebene (z. B. Scan) – nur Dateiname durchsuchbar".into()),
        )),
        _ => Ok((
            String::new(),
            Some("PDF-Text nicht lesbar (geschützt oder beschädigt)".into()),
        )),
    }
}

/// Older binary Office files: pull out runs of readable characters
/// (both single-byte and UTF-16 text).
fn legacy_strings(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| short_err(&e))?;
    let mut out = String::new();
    let readable = |c: u32| {
        (0x20..0x7F).contains(&c)
            || matches!(c, 0xC4 | 0xD6 | 0xDC | 0xE4 | 0xF6 | 0xFC | 0xDF | 0xE9 | 0xE8 | 0x80)
    };
    // UTF-16LE runs
    let mut run = String::new();
    for ch in bytes.chunks_exact(2) {
        let c = u16::from_le_bytes([ch[0], ch[1]]) as u32;
        if readable(c) || (c == 0x0D && !run.is_empty()) {
            run.push(char::from_u32(c).unwrap_or(' '));
        } else {
            if run.trim().len() >= 6 {
                out.push_str(&run);
                out.push('\n');
            }
            run.clear();
        }
        if out.len() > MAX_TEXT {
            break;
        }
    }
    // single-byte runs
    let mut run = String::new();
    for &b in &bytes {
        let c = if b == 0x80 { 0x20AC } else { b as u32 };
        if readable(b as u32) {
            run.push(char::from_u32(c).unwrap_or(' '));
        } else {
            let letters = run.chars().filter(|c| c.is_alphabetic()).count();
            if run.len() >= 8 && letters * 2 > run.len() {
                out.push_str(&run);
                out.push('\n');
            }
            run.clear();
        }
        if out.len() > MAX_TEXT * 2 {
            break;
        }
    }
    Ok(out)
}

/// Removes XML/HTML tags, keeps paragraph breaks, decodes entities.
pub fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len() / 2);
    let mut chars = s.char_indices().peekable();
    let mut skip_until: Option<&'static str> = None;
    while let Some((i, c)) = chars.next() {
        if c == '<' {
            let rest = &s[i..];
            let Some(end) = rest.find('>') else {
                break;
            };
            let tag = &rest[1..end];
            let lower = tag.to_ascii_lowercase();
            let name = lower
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if let Some(stop) = skip_until {
                if lower.starts_with('/') && name == stop {
                    skip_until = None;
                }
            } else if !lower.starts_with('/') && (name == "script" || name == "style") {
                skip_until = Some(if name == "script" { "script" } else { "style" });
            } else {
                match name {
                    "w:p" | "a:p" | "text:p" | "text:h" | "p" | "br" | "div" | "li" | "tr"
                    | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "row" | "w:br" | "si"
                    | "table:table-row" | "text:line-break" => {
                        if lower.starts_with('/') || name.ends_with("br") || lower.ends_with('/') {
                            out.push('\n')
                        }
                    }
                    "w:tab" | "td" | "th" | "c" | "table:table-cell" | "text:tab" | "text:s"
                    | "v" => out.push(' '),
                    _ => {}
                }
            }
            // advance past the tag
            let stop_at = i + end;
            while let Some(&(j, _)) = chars.peek() {
                if j > stop_at {
                    break;
                }
                chars.next();
            }
            continue;
        }
        if skip_until.is_some() {
            continue;
        }
        if c == '&' {
            let rest = &s[i..];
            if let Some((semi, _)) = rest.char_indices().take(12).find(|(_, c)| *c == ';') {
                let ent = &rest[1..semi];
                let rep = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    "auml" => Some('ä'),
                    "ouml" => Some('ö'),
                    "uuml" => Some('ü'),
                    "Auml" => Some('Ä'),
                    "Ouml" => Some('Ö'),
                    "Uuml" => Some('Ü'),
                    "szlig" => Some('ß'),
                    "euro" => Some('€'),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(r) = rep {
                    out.push(r);
                    for _ in 0..ent.chars().count() + 1 {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

fn strip_rtf(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    let mut depth_skip: Vec<bool> = vec![false];
    while let Some(c) = chars.next() {
        let skipping = *depth_skip.last().unwrap_or(&false);
        match c {
            '{' => {
                let mut sk = skipping;
                if chars.peek() == Some(&'\\') {
                    let ahead: String = chars.clone().take(12).collect();
                    if ahead.starts_with("\\*")
                        || ahead.starts_with("\\fonttbl")
                        || ahead.starts_with("\\colortbl")
                        || ahead.starts_with("\\stylesheet")
                        || ahead.starts_with("\\info")
                        || ahead.starts_with("\\pict")
                    {
                        sk = true;
                    }
                }
                depth_skip.push(sk);
            }
            '}' => {
                if depth_skip.len() > 1 {
                    depth_skip.pop();
                }
            }
            '\\' => {
                let mut word = String::new();
                if let Some(&n) = chars.peek() {
                    if !n.is_ascii_alphabetic() {
                        chars.next();
                        if n == '\'' {
                            let hex: String = chars.by_ref().take(2).collect();
                            if !skipping {
                                if let Ok(b) = u8::from_str_radix(&hex, 16) {
                                    out.push(b as char);
                                }
                            }
                        } else if !skipping && (n == '\\' || n == '{' || n == '}') {
                            out.push(n);
                        }
                        continue;
                    }
                }
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphabetic() {
                        word.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let mut num = String::new();
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_digit() || (n == '-' && num.is_empty()) {
                        num.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if chars.peek() == Some(&' ') {
                    chars.next();
                }
                if !skipping {
                    match word.as_str() {
                        "par" | "line" => out.push('\n'),
                        "tab" | "cell" => out.push(' '),
                        "u" => {
                            if let Ok(v) = num.parse::<i32>() {
                                let v = if v < 0 { v + 65536 } else { v } as u32;
                                if let Some(ch) = char::from_u32(v) {
                                    out.push(ch);
                                }
                                // skip the fallback character
                                if chars.peek().is_some_and(|c| *c != '\\' && *c != '{') {
                                    chars.next();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            '\r' | '\n' => {}
            _ => {
                if !skipping {
                    out.push(c)
                }
            }
        }
    }
    out
}

/// Collapses runs of whitespace and caps the length.
pub fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(MAX_TEXT + 8));
    let mut pending_space = false;
    let mut pending_nl = 0;
    for c in s.chars() {
        if c == '\n' || c == '\r' {
            pending_nl += 1;
            continue;
        }
        if c.is_whitespace() || c == '\u{0}' || c.is_control() {
            pending_space = true;
            continue;
        }
        if !out.is_empty() {
            if pending_nl > 0 {
                out.push('\n');
            } else if pending_space {
                out.push(' ');
            }
        }
        pending_nl = 0;
        pending_space = false;
        out.push(c);
        if out.len() >= MAX_TEXT {
            break;
        }
    }
    out
}
