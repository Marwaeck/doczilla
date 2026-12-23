use crate::{fold, is_inside, rules::Item};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Query {
    /// all, favorites, recent, unsorted, mail, invoices, filing, due, missing, category, tag, folder, source, rule, duplicates
    pub scope: String,
    pub id: Option<i64>,
    pub text: String,
    pub kinds: Vec<String>,
    pub categories: Vec<i64>,
    /// Alle gewählten Tags müssen zutreffen.
    pub tags: Vec<i64>,
    /// Geändert in den letzten n Tagen
    pub days: Option<i64>,
    pub sort: String,
    pub desc: bool,
}

/// Zerlegter Suchtext. Beispiel: `miete "zweite mahnung" -entwurf tag:steuer art:pdf`
#[derive(Debug, Default, PartialEq)]
pub struct Terms {
    pub words: Vec<String>,
    pub not: Vec<String>,
    pub fields: Vec<(String, String)>,
}

const FIELDS: &[(&str, &str)] = &[("tag", "tag"), ("kategorie", "category"), ("kat", "category"), ("art", "kind"),
    ("endung", "ext"), ("ordner", "folder"), ("pfad", "path"), ("notiz", "note"),
    ("absender", "sender"), ("rechnung", "number"), ("betrag", "amount")];

pub fn parse(text: &str) -> Terms {
    let mut parts: Vec<String> = Vec::new();
    let (mut part, mut quoted) = (String::new(), false);
    for c in text.chars() {
        match c {
            '"' | '„' | '“' | '”' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => parts.push(std::mem::take(&mut part)),
            c => part.push(c),
        }
    }
    parts.push(part);
    let mut terms = Terms::default();
    for part in parts.iter().map(|p| fold(p.trim())).filter(|p| !p.is_empty()) {
        if let Some((key, value)) = part.split_once(':') {
            if let Some((_, field)) = FIELDS.iter().find(|(name, _)| *name == key) {
                if !value.is_empty() {
                    terms.fields.push((field.to_string(), value.to_string()));
                }
                continue;
            }
        }
        match part.strip_prefix('-') {
            Some(word) if !word.is_empty() => terms.not.push(word.to_string()),
            _ => terms.words.push(part),
        }
    }
    terms
}

/// Ausdruck für den Volltextindex. Jedes Wort als Wortanfang, alle müssen vorkommen.
pub fn fts_expression(words: &[String]) -> Option<String> {
    let parts: Vec<String> = words.iter()
        .map(|word| word.replace('"', " "))
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.trim()))
        .collect();
    (!parts.is_empty() && parts.len() == words.len()).then(|| parts.join(" AND "))
}

pub struct Context<'a> {
    pub now: i64,
    pub categories: &'a HashMap<i64, String>,
    pub tags: &'a HashMap<i64, String>,
    pub folder_names: &'a HashMap<i64, String>,
    /// Ordner samt Unterordnern für den Bereich "folder"
    pub folder_tree: HashSet<i64>,
    pub source: Option<String>,
    pub content_hits: HashSet<i64>,
    pub duplicates: HashMap<i64, String>,
}

pub fn run(items: &[Item], query: &Query, terms: &Terms, ctx: &Context) -> Vec<usize> {
    let folded = |names: &HashMap<i64, String>| -> HashMap<i64, String> {
        names.iter().map(|(id, name)| (*id, fold(name))).collect()
    };
    let (tags, categories, folders) = (folded(ctx.tags), folded(ctx.categories), folded(ctx.folder_names));
    let any_named = |ids: &BTreeSet<i64>, names: &HashMap<i64, String>, value: &str| {
        ids.iter().filter_map(|id| names.get(id)).any(|name| name.contains(value))
    };
    let field_matches = |item: &Item, field: &str, value: &str| match field {
        "tag" => any_named(&item.tags, &tags, value),
        "folder" => any_named(&item.folders, &folders, value),
        "category" => item.category.and_then(|id| categories.get(&id)).is_some_and(|name| name.contains(value)),
        "kind" => item.file.kind == value || kind_alias(value) == Some(item.file.kind.as_str()),
        "ext" => item.file.ext == value.trim_start_matches('.'),
        "path" => item.file.fold_dir.contains(value),
        "sender" => item.file.fold_sender.contains(value),
        "number" => item.file.invoice.as_ref().and_then(|bill| bill.number.as_ref()).is_some_and(|number| fold(number).contains(value)),
        "amount" => item.file.invoice.as_ref().and_then(|bill| bill.cents).is_some_and(|cents| amount_matches(cents, value)),
        "note" => fold(&item.note).contains(value),
        _ => false,
    };
    // Das Postfach drängt sich beim Blättern nicht zwischen die Dateien. Suche und Filter finden es trotzdem.
    let browsing = ["", "all", "recent", "unsorted"].contains(&query.scope.as_str()) && query.text.trim().is_empty()
        && query.kinds.is_empty() && query.categories.is_empty() && query.tags.is_empty();
    let in_scope = |item: &Item| match query.scope.as_str() {
        _ if browsing && item.file.mailbox => false,
        "mail" => item.file.mailbox,
        "invoices" => item.file.invoice.is_some(),
        "filing" => item.propose,
        "favorites" => item.favorite,
        "recent" => ctx.now - item.file.modified <= 30 * 86_400_000,
        "unsorted" => item.unsorted(),
        "due" => item.due.is_some() && !item.due_done,
        "missing" => item.file.missing,
        "category" => item.category == query.id,
        "tag" => query.id.is_some_and(|id| item.tags.contains(&id)),
        "folder" => item.folders.iter().any(|id| ctx.folder_tree.contains(id)),
        "source" => ctx.source.as_deref().is_some_and(|dir| is_inside(&item.file.path, dir)),
        "rule" => query.id.is_some_and(|id| item.rules.contains(&id)),
        "duplicates" => ctx.duplicates.contains_key(&item.file.id),
        _ => true,
    };
    let mut hits: Vec<usize> = items.iter().enumerate().filter(|(_, item)| {
        in_scope(item)
            && (query.kinds.is_empty() || query.kinds.contains(&item.file.kind))
            && (query.categories.is_empty() || item.category.is_some_and(|id| query.categories.contains(&id)))
            && query.tags.iter().all(|id| item.tags.contains(id))
            && query.days.is_none_or(|days| ctx.now - item.file.modified <= days * 86_400_000)
            && terms.fields.iter().all(|(field, value)| field_matches(item, field, value))
            && !terms.not.iter().any(|word| item.haystack.contains(word.as_str()))
            && (terms.words.iter().all(|word| item.haystack.contains(word.as_str())) || ctx.content_hits.contains(&item.file.id))
    }).map(|(index, _)| index).collect();

    let category = |item: &Item| item.category.and_then(|id| categories.get(&id)).map_or("\u{10FFFF}", String::as_str).to_string();
    let amount = |item: &Item| item.file.invoice.as_ref().and_then(|bill| bill.cents);
    let billed = |item: &Item| item.file.invoice.as_ref().and_then(|bill| bill.date.clone());
    fn sender(item: &Item) -> &str { if item.file.fold_sender.is_empty() { "\u{10FFFF}" } else { &item.file.fold_sender } }
    let compare = |a: &Item, b: &Item| -> Ordering {
        match query.sort.as_str() {
            _ if query.scope == "duplicates" => ctx.duplicates.get(&a.file.id).cmp(&ctx.duplicates.get(&b.file.id)),
            "name" => natural(&a.file.fold_name, &b.file.fold_name),
            "category" => category(a).cmp(&category(b)),
            "kind" => a.file.kind.cmp(&b.file.kind).then_with(|| a.file.ext.cmp(&b.file.ext)),
            "size" => a.file.size.cmp(&b.file.size),
            "path" => a.file.fold_dir.cmp(&b.file.fold_dir),
            "amount" => amount(a).cmp(&amount(b)),
            "billed" => billed(a).cmp(&billed(b)),
            "sender" => sender(a).cmp(sender(b)),
            "due" => a.due.cmp(&b.due),
            "created" => a.file.created.cmp(&b.file.created),
            _ => a.file.modified.cmp(&b.file.modified),
        }
    };
    hits.sort_by(|&a, &b| {
        let order = compare(&items[a], &items[b]);
        let order = if query.desc && query.scope != "duplicates" { order.reverse() } else { order };
        order.then_with(|| items[a].file.path.cmp(&items[b].file.path))
    });
    hits
}

/// Beispiele: 49,90 oder >100 oder <50 oder 10-20
fn amount_matches(cents: i64, value: &str) -> bool {
    let read = |text: &str| -> Option<i64> { text.trim_matches('€').replace(',', ".").parse::<f64>().ok().map(|value| (value * 100.0).round() as i64) };
    if let Some(limit) = value.strip_prefix('>') { return read(limit).is_some_and(|limit| cents > limit); }
    if let Some(limit) = value.strip_prefix('<') { return read(limit).is_some_and(|limit| cents < limit); }
    if let Some((from, to)) = value.split_once('-') { return read(from).zip(read(to)).is_some_and(|(from, to)| (from..=to).contains(&cents)); }
    read(value) == Some(cents)
}

fn kind_alias(value: &str) -> Option<&'static str> {
    Some(match value {
        "email" | "e-mail" | "mails" => "mail",
        "tabelle" | "excel" => "table",
        "prasentation" | "folien" => "slides",
        "bild" | "foto" | "bilder" => "image",
        "archiv" | "zip" => "archive",
        "word" | "dokument" => "text",
        "sonstiges" => "other",
        _ => return None,
    })
}

/// "Rechnung 9" vor "Rechnung 10"
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = chars.next_if(char::is_ascii_digit) { digits.push(c); }
                    digits.trim_start_matches('0').to_string()
                };
                let (x, y) = (number(&mut a), number(&mut b));
                match x.len().cmp(&y.len()).then_with(|| x.cmp(&y)) {
                    Ordering::Equal => {}
                    order => return order,
                }
            }
            (Some(x), Some(y)) => match x.cmp(&y) {
                Ordering::Equal => { a.next(); b.next(); }
                order => return order,
            },
        }
    }
}
