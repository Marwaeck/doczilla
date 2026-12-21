use crate::kind::ext_of;
use mail_parser::{Address, MessageParser, MimeHeaders};
use serde::Serialize;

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
