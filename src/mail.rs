//! Reads the local mail store of Apple Mail, Thunderbird or exported mail
//! folders (.eml, .emlx, .mbox) strictly read-only. No login, no server,
//! nothing is marked as read, moved or changed.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use mailparse::{DispositionType, MailHeaderMap, ParsedMail};

use crate::extract::{strip_markup, tidy};
use crate::model::{Location, MailEntry};

const MAX_BODY: usize = 60_000;
const MAX_MSG_BYTES: usize = 3 * 1024 * 1024;

pub fn detect_sources() -> Vec<Location> {
    let mut out = Vec::new();
    let Some(home) = dirs::home_dir() else {
        return out;
    };
    let apple = home.join("Library/Mail");
    if apple.exists() {
        out.push(Location {
            path: apple.to_string_lossy().into_owned(),
            enabled: true,
            label: "Apple Mail".into(),
        });
    }
    let mut tb_roots: Vec<PathBuf> = vec![
        home.join("Library/Thunderbird/Profiles"),
        home.join(".thunderbird"),
    ];
    if let Some(ad) = dirs::config_dir() {
        tb_roots.push(ad.join("Thunderbird/Profiles"));
    }
    for root in tb_roots {
        if let Ok(rd) = std::fs::read_dir(&root) {
            for p in rd.flatten() {
                let p = p.path();
                if p.is_dir() && (p.join("Mail").is_dir() || p.join("ImapMail").is_dir()) {
                    out.push(Location {
                        path: p.to_string_lossy().into_owned(),
                        enabled: true,
                        label: "Thunderbird".into(),
                    });
                }
            }
        }
    }
    out
}

pub fn source_label(loc: &Location) -> String {
    if !loc.label.is_empty() {
        return loc.label.clone();
    }
    Path::new(&loc.path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| loc.path.clone())
}

pub enum MailFile {
    Single { emlx: bool },
    Mbox,
}

pub fn classify(path: &Path) -> Option<MailFile> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name.ends_with(".emlx") {
        return Some(MailFile::Single { emlx: true });
    }
    if name.ends_with(".eml") {
        return Some(MailFile::Single { emlx: false });
    }
    if name.ends_with(".mbox") || name == "mbox" {
        return Some(MailFile::Mbox);
    }
    // Thunderbird keeps each folder as a file without extension next to a .msf file.
    if !name.contains('.') {
        let mut msf = path.as_os_str().to_owned();
        msf.push(".msf");
        if Path::new(&msf).exists() {
            return Some(MailFile::Mbox);
        }
    }
    None
}

/// The folder name ("INBOX", "Gesendet" …) a message belongs to.
pub fn mailbox_name(path: &Path, root: &Path) -> String {
    for anc in path.ancestors() {
        if anc == root {
            break;
        }
        if let Some(n) = anc.file_name().map(|n| n.to_string_lossy()) {
            if let Some(stem) = n.strip_suffix(".mbox") {
                return stem.to_string();
            }
            if let Some(stem) = n.strip_suffix(".imapmbox") {
                return stem.to_string();
            }
        }
    }
    let single = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("eml") || e.eq_ignore_ascii_case("emlx"));
    let named = if single { path.parent().and_then(|p| p.file_name()) } else { path.file_stem() };
    named.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

pub struct Parsed {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: i64,
    pub attachments: Vec<String>,
    pub body: String,
}

pub fn parse_message(raw: &[u8]) -> Option<Parsed> {
    let m = mailparse::parse_mail(raw).ok()?;
    let h = &m.headers;
    let subject = h.get_first_value("Subject").unwrap_or_default();
    let from = h.get_first_value("From").unwrap_or_default();
    let to = h.get_first_value("To").unwrap_or_default();
    if subject.is_empty() && from.is_empty() && to.is_empty() {
        return None;
    }
    let date = h
        .get_first_value("Date")
        .and_then(|d| mailparse::dateparse(&d).ok())
        .unwrap_or(0);
    let mut plain = String::new();
    let mut html = String::new();
    let mut atts = Vec::new();
    walk(&m, &mut plain, &mut html, &mut atts, 0);
    let body = if plain.trim().is_empty() {
        strip_markup(&html)
    } else {
        plain
    };
    let mut body = tidy(&body);
    if body.len() > MAX_BODY {
        let mut cut = MAX_BODY;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
    }
    Some(Parsed {
        from: clean(&from),
        to: clean(&to),
        subject: clean(&subject),
        date,
        attachments: atts,
        body,
    })
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn walk(p: &ParsedMail, plain: &mut String, html: &mut String, atts: &mut Vec<String>, depth: u32) {
    if depth > 12 {
        return;
    }
    let disp = p.get_content_disposition();
    let fname = disp
        .params
        .get("filename")
        .cloned()
        .or_else(|| p.ctype.params.get("name").cloned());
    if p.subparts.is_empty()
        && (disp.disposition == DispositionType::Attachment || fname.is_some())
    {
        atts.push(fname.unwrap_or_else(|| "Anhang".into()));
        return;
    }
    if !p.subparts.is_empty() {
        for s in &p.subparts {
            walk(s, plain, html, atts, depth + 1);
        }
        return;
    }
    let mt = p.ctype.mimetype.to_ascii_lowercase();
    // Without a declared charset, prefer UTF-8 (common in practice) over US-ASCII.
    let body = |p: &ParsedMail| -> Result<String, mailparse::MailParseError> {
        if p.ctype.params.contains_key("charset") {
            p.get_body()
        } else {
            p.get_body_raw().map(|b| crate::extract::decode_bytes(&b))
        }
    };
    if mt == "text/plain" && plain.len() < MAX_BODY {
        if let Ok(b) = body(p) {
            plain.push_str(&b);
            plain.push('\n');
        }
    } else if mt == "text/html" && html.len() < MAX_BODY * 4 {
        if let Ok(b) = body(p) {
            html.push_str(&b);
        }
    }
}

pub fn read_single(path: &Path, emlx: bool) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    (&mut f)
        .take((MAX_MSG_BYTES + 64) as u64)
        .read_to_end(&mut buf)?;
    if emlx {
        // First line holds the length of the message; an Apple property list follows it.
        if let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            let len: usize = std::str::from_utf8(&buf[..nl])
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(buf.len());
            let start = nl + 1;
            let end = (start + len).min(buf.len());
            return Ok(buf[start..end].to_vec());
        }
    }
    Ok(buf)
}

/// Calls `each(offset, bytes)` for every message in an mbox file.
pub fn read_mbox(
    path: &Path,
    mut each: impl FnMut(u64, &[u8]) -> bool,
) -> std::io::Result<()> {
    let f = std::fs::File::open(path)?;
    let mut r = BufReader::with_capacity(256 * 1024, f);
    let mut line = Vec::new();
    let mut msg: Vec<u8> = Vec::new();
    let mut msg_start: Option<u64> = None;
    let mut pos: u64 = 0;
    let mut prev_blank = true;
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if prev_blank && line.starts_with(b"From ") {
            if let Some(s) = msg_start {
                if !each(s, &msg) {
                    return Ok(());
                }
            }
            msg.clear();
            msg_start = Some(pos);
        } else if msg_start.is_some() && msg.len() < MAX_MSG_BYTES {
            msg.extend_from_slice(&line);
        }
        prev_blank = line == b"\n" || line == b"\r\n";
        pos += n as u64;
    }
    if let Some(s) = msg_start {
        each(s, &msg);
    }
    Ok(())
}

pub type PrevMails<'a> = HashMap<&'a str, Vec<&'a MailEntry>>;
