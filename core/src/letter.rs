//! Absender und Datum eines beliebigen Dokuments, gelesen aus Briefkopf, Fußzeile und Dateiname.
//! Alles läuft auf diesem Mac. Was unklar ist, bleibt leer und lässt sich von Hand ergänzen.
use crate::fold;
use crate::invoice::{date_after, dates, from_header, pattern, tidy, without_deadlines, Source, COMPANY};
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Letter {
    pub sender: Option<String>,
    /// JJJJ-MM-TT
    pub day: Option<String>,
}

// Ämter, Kassen, Banken und andere ohne Rechtsform im Namen
pattern!(OFFICE, r"(?i)krankenkasse|\bAOK\b|\bBARMER\b|\bDAK\b|\bIKK\b|finanzamt|sparkasse|volksbank|raiffeisenbank|\bbank\b|\bversicherung(en)?\b|versicherungsverein|rentenversicherung|berufsgenossenschaft|landratsamt|bürgeramt|standesamt|amtsgericht|landgericht|bundesamt|landesamt|ministerium|stadtverwaltung|gemeindeverwaltung|^stadt \p{L}|^gemeinde \p{L}|agentur für arbeit|jobcenter|universität|hochschule|klinikum|krankenhaus|gemeinschaftspraxis|^praxis |kanzlei|rechtsanw[aä]lt|hausverwaltung|stadtwerke");
pattern!(NOT_A_NAME, r"(?i)^(betreff|betrifft|ihre?|unsere?|an|sehr|für|bei|zur?|zum|mit|von|diese?|die|der|das|eine?|private|neue)\b");
pattern!(SENTENCE, r"\b(zur|zum|für|von|vom|an|über|mit|bei|ist|sind|wird|und)\b.*\b\p{Lu}");
pattern!(LABEL, r"(?i)\b(datum|briefdatum|date|erstellt am|ausgestellt am|ausstellungsdatum)\b");
pattern!(OTHER_DAY, r"(?i)geb(\.|oren|urts)|\bbirth|gültig|\bvalid|ablauf|läuft|beginn|\bab (dem )?\d|\bzum \d|\bseit\b|\bstand\b|eintritt|kündigung|zeitraum|abschluss|termin");
pattern!(SPAN, r"(?i)\d\s*(bis|to|[-–])\s*(zum )?\d{1,2}\.");
pattern!(DIGITS, r"\d{8}");

/// Zeilen vom Anfang und Ende, wo Absender stehen
fn edges<'a>(lines: &[&'a str]) -> (Vec<&'a str>, Vec<&'a str>) {
    let filled: Vec<&str> = lines.iter().copied().filter(|line| !line.trim().is_empty()).collect();
    let head = filled.iter().take(30).copied().collect();
    let foot = filled.iter().skip(30.max(filled.len().saturating_sub(12))).copied().collect();
    (head, foot)
}

fn parts(line: &str) -> impl Iterator<Item = &str> {
    line.split(['·', '|', '•', ',', ';', '\t']).flat_map(|part| part.split(" - ")).flat_map(|part| part.split("   ")).map(str::trim)
}

fn name_in(line: &str, office: bool) -> Option<String> {
    parts(line).find(|part| {
        let (length, words) = (part.chars().count(), part.split_whitespace().count());
        let named = COMPANY.is_match(part) || (office && words <= 6 && OFFICE.is_match(part) && !SENTENCE.is_match(part) && !part.chars().any(|c| c.is_ascii_digit()));
        named && (3..=70).contains(&length) && words <= 9 && !part.contains([':', '@', '?', '!'])
            && part.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) && !NOT_A_NAME.is_match(part)
    }).map(tidy)
}

/// Kommt der Name als ganzes Wort vor?
fn mentions(plain: &str, name: &str) -> bool {
    let name = fold(name);
    name.chars().count() >= 3 && plain.match_indices(&name).any(|(at, _)| {
        !plain[..at].ends_with(char::is_alphanumeric) && !plain[at + name.len()..].starts_with(char::is_alphanumeric)
    })
}

fn sender(source: &Source, lines: &[&str]) -> Option<String> {
    if let Some(from) = source.from { return from_header(from); }
    let (head, foot) = edges(lines);
    let plain = fold(&[head.join("\n"), foot.join("\n")].join("\n"));
    if let Some(known) = source.known.iter().filter(|name| mentions(&plain, name)).max_by_key(|name| name.len()) { return Some(known.clone()); }
    head.iter().find_map(|line| name_in(line, true)).or_else(|| foot.iter().find_map(|line| name_in(line, false)))
}

fn day(lines: &[&str]) -> Option<NaiveDate> {
    let latest = chrono::Local::now().date_naive() + chrono::Days::new(31);
    let fits = |day: &NaiveDate| *day <= latest;
    let rest = without_deadlines(lines);
    // Geburtstage, Laufzeiten und Zeiträume sagen nichts über das Datum des Schreibens.
    let head: Vec<&str> = rest.iter().map(String::as_str).filter(|line| !line.trim().is_empty()).take(45)
        .map(|line| if OTHER_DAY.is_match(line) || SPAN.is_match(line) { "" } else { line }).collect();
    let only = |line: &str| dates(line).into_iter().find(&fits);
    date_after(&head, &LABEL).filter(fits)
        // „Musterstadt, den 3. Mai 2025“ oder das Datum allein
        .or_else(|| head.iter().filter(|line| line.trim().chars().count() <= 45).find_map(|line| only(line)))
        .or_else(|| head.iter().take(20).find_map(|line| only(line)))
}

pub fn read(source: &Source, text: &str) -> Letter {
    let ext = crate::kind::ext_of(source.name);
    if !["pdf", "image", "mail", "text"].contains(&source.kind) || ["md", "markdown", "log", "tex", "epub"].contains(&ext.as_str()) { return Letter::default(); }
    let end = text.char_indices().nth(60_000).map_or(text.len(), |(at, _)| at);
    let lines: Vec<&str> = text[..end].lines().collect();
    // Eine E-Mail trägt ihr Datum selbst.
    let day = if source.kind == "mail" { None } else { day(&lines) };
    Letter { sender: sender(source, &lines), day: day.map(|day| day.to_string()) }
}

/// Vollständiges Datum im Dateinamen: 2025-03-12, 12.03.2025, 20250312
pub fn day_in_name(name: &str) -> Option<String> {
    let latest = chrono::Local::now().date_naive() + chrono::Days::new(31);
    let plain = name.replace('_', " ");
    let compact = |digits: &str| ["%Y%m%d", "%d%m%Y"].iter().find_map(|form| NaiveDate::parse_from_str(digits, form).ok()).filter(|day| day.year() >= 1990);
    dates(&plain).into_iter().chain(DIGITS.find_iter(&plain).filter(|found| {
        let digit = |c: char| c.is_ascii_digit();
        !plain[..found.start()].ends_with(digit) && !plain[found.end()..].starts_with(digit)
    }).filter_map(|found| compact(found.as_str()))).find(|day| *day <= latest).map(|day| day.to_string())
}

pattern!(YEAR, r"\d+");
pattern!(COUNTER, r"(?i)(\b(img|dsc|dscn|dscf|pxl|mvi|gopr|nr|no|nummer|raum|zimmer)[\s.:#-]*|#)$");

/// Jahr im Dateinamen: „Quittung 2025“ oder als Teil von 20250312. Bildzähler wie IMG_2019 zählen nicht.
pub fn year_in_name(name: &str) -> Option<i32> {
    let latest = chrono::Local::now().year() + 1;
    let fits = |digits: &str| digits.parse().ok().filter(|year: &i32| (2000..=latest).contains(year));
    let plain = name.replace('_', " ");
    YEAR.find_iter(&plain).filter(|found| !COUNTER.is_match(&plain[..found.start()])).find_map(|found| match found.as_str() {
        digits if digits.len() == 4 => fits(digits),
        digits if digits.len() == 8 => fits(&digits[..4]).or_else(|| fits(&digits[4..])), // 20261031 oder 31102026
        _ => None,
    })
}

/// Tag in Ortszeit
pub fn day_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// Liest 2025, 03.2025, 12.03.2025, 2025-03 oder 2025-03-12 als Zeitraum vom ersten bis zum letzten Tag.
pub fn span(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let split: Vec<&str> = if text.contains('-') { text.split('-').collect() } else { text.split('.').rev().collect() };
    let number = |part: &str| part.parse::<u32>().ok();
    if split.first().is_none_or(|year| year.len() != 4) || split.len() > 3 { return None; }
    let year = number(split[0])? as i32;
    let month = match split.get(1) { Some(part) => Some(number(part)?), None => None };
    let first = NaiveDate::from_ymd_opt(year, month.unwrap_or(1), match split.get(2) { Some(part) => number(part)?, None => 1 })?;
    let last = match split.len() {
        1 => NaiveDate::from_ymd_opt(year, 12, 31)?,
        2 => first.checked_add_months(chrono::Months::new(1))?.pred_opt()?,
        _ => first,
    };
    Some((first.to_string(), last.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(text: &str) -> Letter { read(&Source { name: "scan.pdf", kind: "pdf", ..Default::default() }, text) }
    fn letter(sender: &str, day: &str) -> Letter {
        let some = |text: &str| (!text.is_empty()).then(|| text.to_string());
        Letter { sender: some(sender), day: some(day) }
    }

    #[test]
    fn briefe() {
        assert_eq!(pdf("Musterkasse Krankenkasse\nPostfach 1, 12345 Musterstadt\n\nErika Beispiel\nMusterstadt, den 3. März 2025\n\nIhre Mitgliedsbescheinigung\nSehr geehrte Frau Beispiel, geboren am 04.05.1980,"),
            letter("Musterkasse Krankenkasse", "2025-03-03"));
        assert_eq!(pdf("Finanzamt Musterstadt\nErika Beispiel\nSteuerbescheid für den Zeitraum 01.01.2024 bis 31.12.2024\nDatum: 17.06.2025\nZahlbar bis 20.07.2025"), letter("Finanzamt Musterstadt", "2025-06-17"));
        assert_eq!(pdf("Mietvertrag\nVertragsbeginn 01.02.2019\nzwischen Erika Beispiel und Max Beispiel"), letter("", ""));
        assert_eq!(pdf(&format!("Hallo Erika,\n{}\nBeispiel Druck GmbH · Hauptstr. 1", "ein langer Absatz\n".repeat(40))), letter("Beispiel Druck GmbH", ""));
    }

    #[test]
    fn keine_falschen_absender() {
        for text in ["Ihre Versicherung ist abgeschlossen", "Private Haftpflichtversicherung", "Bitte zahlen Sie an die Bank: 12,00 EUR", "Notizen zur Universität"] { assert_eq!(pdf(text).sender, None, "{text}"); }
        assert_eq!(read(&Source { name: "a.md", kind: "text", ..Default::default() }, "Beispiel GmbH\n01.02.2025"), Letter::default());
    }

    #[test]
    fn eigene_absender_und_e_mails() {
        let known = ["Turnverein".to_string()];
        let source = Source { name: "a.pdf", kind: "pdf", known: &known, ..Default::default() };
        assert_eq!(read(&source, "TURNVEREIN 1899\nBeitrag").sender.as_deref(), Some("Turnverein"));
        assert_eq!(read(&source, "Turnvereinsheim\nBeitrag").sender, None);
        let mail = Source { name: "Hallo", kind: "mail", from: Some("Erika Beispiel <erika@post.example>"), known: &known };
        assert_eq!(read(&mail, "Hallo\nErika Beispiel\nTreffen am 01.02.2025"), letter("Erika Beispiel", ""));
    }

    #[test]
    fn datum_im_namen_und_zeitraeume() {
        assert_eq!(day_in_name("2025-03-12 Brief.pdf").as_deref(), Some("2025-03-12"));
        assert_eq!(day_in_name("Scan_20250312_0001.pdf").as_deref(), Some("2025-03-12"));
        assert_eq!(day_in_name("Brief 12.03.2025.pdf").as_deref(), Some("2025-03-12"));
        assert_eq!(day_in_name("Kundennummer 9912345678.pdf"), None);
        for (name, year) in [("Quittung 2025.txt", Some(2025)), ("Steuer_2024_final.pdf", Some(2024)), ("Scan 31102023.pdf", Some(2023)), ("IMG_2019.jpg", None), ("DSC2019.jpg", None),
            ("Rechnung Nr. 2012.pdf", None), ("Plan 1999.pdf", None), ("Konto 120255.pdf", None)] { assert_eq!(year_in_name(name), year, "{name}"); }
        let both = |from: &str, to: &str| Some((from.to_string(), to.to_string()));
        assert_eq!(span("2025"), both("2025-01-01", "2025-12-31"));
        assert_eq!(span("02.2024"), both("2024-02-01", "2024-02-29"));
        assert_eq!(span("2024-02"), both("2024-02-01", "2024-02-29"));
        assert_eq!(span("3.5.2025"), both("2025-05-03", "2025-05-03"));
        for bad in ["", "25", "31.02.2025", "krankenkasse", "13.2025"] { assert_eq!(span(bad), None, "{bad}"); }
    }
}
