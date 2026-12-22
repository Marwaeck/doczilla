use crate::{fold, kind::ext_of};
use mail_parser::{Address, MessageParser, MimeHeaders};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Attachment {
    pub index: usize,
    pub name: String,
    pub ext: String,
    pub size: usize,
    /// Bild, das in den Text eingebettet ist
    pub inline: bool,
}

#[derive(Debug, Default)]
pub struct Mail {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: Option<i64>,
    pub html: Option<String>,
    pub text: String,
    pub attachments: Vec<Attachment>,
}

/// Apple Mail stellt der eigentlichen Nachricht ihre Länge voran und hängt eine Plist an.
fn strip_emlx(data: &[u8]) -> &[u8] {
    let Some(line) = data.iter().position(|b| *b == b'\n') else { return data };
    let Ok(length) = std::str::from_utf8(&data[..line]).unwrap_or("").trim().parse::<usize>() else { return data };
    let body = &data[line + 1..];
    &body[..length.min(body.len())]
}

fn people(address: Option<&Address>) -> String {
    address.map(|list| {
        list.iter().map(|a| match (a.name(), a.address()) {
            (Some(name), Some(mail)) => format!("{name} <{mail}>"),
            (Some(one), None) | (None, Some(one)) => one.to_string(),
            _ => String::new(),
        }).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
    }).unwrap_or_default()
}

fn attachment_label(part: &mail_parser::MessagePart, index: usize) -> String {
    if let Some(name) = part.attachment_name() {
        // Nur der Dateiname, nie ein Pfad aus der E-Mail.
        return name.rsplit(['/', '\\']).next().unwrap_or(name).trim().to_string();
    }
    if part.is_message() { return format!("Weitergeleitete Nachricht {}.eml", index + 1); }
    let ext = part.content_type().and_then(|t| t.subtype()).map(|s| match s { "jpeg" => "jpg", "plain" => "txt", other => other });
    match ext { Some(ext) if ext.len() <= 5 => format!("Anhang {}.{ext}", index + 1), _ => format!("Anhang {}", index + 1) }
}

/// Eine E-Mail mit den Anhängen, die Apple Mail als eigene Dateien daneben ablegt.
pub struct Letter {
    data: Vec<u8>,
    stored: Vec<PathBuf>,
}

impl Letter {
    pub fn read(path: &Path) -> std::io::Result<Letter> {
        Ok(Letter { data: std::fs::read(path)?, stored: stored_parts(path) })
    }

    pub fn new(data: Vec<u8>) -> Letter { Letter { data, stored: vec![] } }

    pub fn parse(&self) -> Option<Mail> {
        let mut mail = parse(&self.data)?;
        for index in 0..mail.attachments.len() {
            if let Some(path) = self.stored_for(&mail.attachments, index) {
                mail.attachments[index].size = path.metadata().map_or(0, |m| m.len() as usize);
            }
        }
        Some(mail)
    }

    /// Name und Inhalt. Leer ist der Inhalt, wenn Apple Mail den Anhang noch nicht geladen hat.
    pub fn attachment(&self, index: usize) -> Option<(String, Vec<u8>)> {
        let (name, content) = attachment(&self.data, index)?;
        if !content.is_empty() || self.stored.is_empty() { return Some((name, content)); }
        let parts = parse(&self.data)?.attachments;
        let content = self.stored_for(&parts, index).and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
        Some((name, content))
    }

    /// Ausgelagerte Datei zu einem Anhang ohne Inhalt. Gleiche Namen zählen der Reihe nach.
    fn stored_for(&self, parts: &[Attachment], index: usize) -> Option<&PathBuf> {
        let empty: Vec<&Attachment> = parts.iter().filter(|p| p.size == 0).collect();
        let wanted = parts.get(index).filter(|p| p.size == 0)?;
        let name = fold(&wanted.name);
        let nth = parts[..index].iter().filter(|p| p.size == 0 && fold(&p.name) == name).count();
        let named = self.stored.iter().filter(|path| path.file_name().is_some_and(|n| fold(&n.to_string_lossy()) == name)).nth(nth);
        named.or_else(|| self.stored.first().filter(|_| self.stored.len() == 1 && empty.len() == 1))
    }
}

/// `…/Messages/42.partial.emlx` hat seine Anhänge in `…/Attachments/42/<Teil>/<Name>`.
fn stored_parts(path: &Path) -> Vec<PathBuf> {
    let Some(number) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".partial.emlx")) else { return vec![] };
    let Some(root) = path.parent().and_then(Path::parent) else { return vec![] };
    let mut list: Vec<PathBuf> = walkdir::WalkDir::new(root.join("Attachments").join(number)).min_depth(2).max_depth(2).into_iter().flatten()
        .filter(|e| e.file_type().is_file() && !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.into_path()).collect();
    list.sort();
    list
}

/// Die Nachricht ohne den Rahmen von Apple Mail, lesbar für jedes Mailprogramm.
pub fn plain(data: &[u8]) -> &[u8] { strip_emlx(data) }

pub fn parse(data: &[u8]) -> Option<Mail> {
    let message = MessageParser::default().parse(strip_emlx(data))?;
    // Reine Textnachrichten liefert die Bibliothek sonst in HTML umgewandelt.
    let has_html = message.html_part(0).is_some_and(|part| matches!(part.body, mail_parser::PartType::Html(_)));
    let mut html = has_html.then(|| message.body_html(0)).flatten().map(|h| h.into_owned());
    let mut attachments = Vec::new();
    for (index, part) in message.attachments().enumerate() {
        let name = attachment_label(part, index);
        let mut inline = false;
        if let (Some(id), Some(body)) = (part.content_id(), html.as_mut()) {
            let reference = format!("cid:{}", id.trim_matches(['<', '>']));
            if body.contains(&reference) {
                inline = true;
                *body = body.replace(&reference, &format!("{{{{anhang:{index}}}}}"));
            }
        }
        attachments.push(Attachment { index, ext: ext_of(&name), name, size: part.contents().len(), inline });
    }
    Some(Mail {
        subject: message.subject().unwrap_or("(Kein Betreff)").to_string(),
        from: people(message.from()),
        to: people(message.to()),
        cc: people(message.cc()),
        date: message.date().map(|d| d.to_timestamp() * 1000),
        text: message.body_text(0).map(|t| t.into_owned()).unwrap_or_default(),
        html,
        attachments,
    })
}

pub fn attachment(data: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    let message = MessageParser::default().parse(strip_emlx(data))?;
    let part = message.attachments().nth(index)?;
    Some((attachment_label(part, index), part.contents().to_vec()))
}
