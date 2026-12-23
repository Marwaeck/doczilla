//! Liest Absender, Nummer, Datum und Betrag aus dem Text einer Rechnung. Alles läuft auf diesem Mac.
//! Lieber eine Angabe weglassen als raten: Was unklar ist, bleibt leer und lässt sich von Hand ergänzen.
use crate::fold;
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Invoice {
    pub sender: Option<String>,
    pub number: Option<String>,
    /// JJJJ-MM-TT
    pub date: Option<String>,
    /// Gesamtbetrag in Cent
    pub cents: Option<i64>,
    /// Währung, zum Beispiel EUR
    pub currency: Option<String>,
    /// „Zahlbar bis“, als Vorschlag für eine Frist
    pub payable: Option<String>,
}

/// Woher der Text stammt.
#[derive(Debug, Default)]
pub struct Source<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    /// Absender einer E-Mail
    pub from: Option<&'a str>,
    /// Absender, die der Nutzer schon einmal selbst eingetragen hat
    pub known: &'a [String],
}

macro_rules! pattern { ($name:ident, $text:expr) => { pub(crate) static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap()); } }
pub(crate) use pattern;

pattern!(STRONG, r"(?i)rechnungs?[- ]?(nummer|nr\b|datum|betrag)|invoice (number|no\b|date|total)|\bquittung\b|kassenbon|kassenbeleg|\bbeleg[- ]?(nummer|nr\b)|\bihre (\w+ )?rechnung\b|\byour (\w+ )?(invoice|receipt)\b|bestellung.{0,40}rechnung");
pattern!(TITLE, r"(?im)^\s*(\w{0,20}rechnung|jahresabrechnung|\w{0,20}abrechnung|gutschrift|invoice|tax invoice|receipt)\b[^.!?]{0,60}$");
pattern!(SALARY, r"(?i)(lohn|gehalts|entgelt|bez[üu]ge)-?\s?abrechnung|verdienstabrechnung|kontoauszug");
pattern!(NAMED, r"(?i)rechnung|invoice|quittung|receipt|kassenbon|(^|[^a-z])beleg");
pattern!(NUMBER, r"(?i)(?:rechnungs?[- ]?(?:nummer|nr\.?|no\.?)|rechnung\s+(?:nr\.?|nummer|no\.?)|invoice\s*(?:number|no\.?|nr\.?|#)|beleg[- ]?(?:nummer|nr\.?)|quittungs?[- ]?(?:nummer|nr\.?)|receipt\s*(?:number|no\.?|#))[ \t]*[:.#]*\s*([A-Za-z0-9][A-Za-z0-9\-/_.]*)");
pattern!(TITLED_NUMBER, r"(?im)^\s*(?:rechnung|invoice)[ \t]+#?([A-Za-z]{0,6}[\-/]?\d[A-Za-z0-9\-/_.]{3,})\s*$");
pattern!(AMOUNT, r"(?i)(?:(€|\$|£|\b(?:EUR|CHF|USD|GBP)\b)[ \u{a0}]*)?([-−–]?[ ]?)(\d{1,3}(?:[.,'’\u{a0}\u{202f}]\d{3})+[.,]\d{2}|\d+[.,]\d{2})(?:[ \u{a0}\u{202f}]*(€|\$|£|EUR\b|Euro\b|CHF\b|USD\b|GBP\b))?");
pattern!(BEST, r"(?i)rechnungs(gesamt)?betrag|rechnungssumme|gesamt[- ]?(betrag|summe|preis)|end(betrag|summe)|brutto(betrag|summe)|(gesamt|summe|total)[ :]*\(?(brutto|inkl)|zu zahlen|zahlbetrag|zahlungsbetrag|grand total|total due|amount due|amount paid|invoice total|total amount|order total");
pattern!(GOOD, r"(?i)\b(gesamt|summe|total|betrag|brutto|endpreis)\b");
pattern!(PARTIAL, r"(?i)netto|zwischensumme|subtotal|sub-total|\bmwst|\bust\b|umsatzsteuer|mehrwertsteuer|\bvat\b|\btax\b|rabatt|discount|versand|shipping|guthaben|bisher|abschlag|vorauszahlung|skonto|ersparnis|gespart");
pattern!(WHOLE, r"(?i)brutto|inkl|incl|einschl|enthalten");
pattern!(DATED, r"(?i)rechnungsdatum|belegdatum|invoice date|date of issue|ausstellungsdatum|ausgestellt am|rechnung vom|issued on");
pattern!(PLAIN_DATE, r"(?i)\b(datum|date|vom|den)\b");
pattern!(PAYABLE, r"(?i)zahlbar (bis|zum)|f[äa]llig(keit)?( ist)?( am| zum|sdatum|keitsdatum)?\b|bis (sp[äa]testens )?(zum )?|due (date|by|on)|zahlungsziel");
pattern!(PAYABLE_ONLY, r"(?i)zahlbar|f[äa]llig|zahlungsziel|due date|due by|due on|[üu]berweis|zahlen\b.{0,40}\bbis\b");
pattern!(DATE, r"(?i)\b(\d{4})-(\d{2})-(\d{2})\b|\b(\d{1,2})[./](\d{1,2})[./](\d{4}|\d{2})\b|\b(\d{1,2})\.?\s+([a-zäé]{3,9})\.?,?\s+(\d{4})\b|\b([a-z]{3,9})\.?\s+(\d{1,2}),?\s+(\d{4})\b");
pattern!(COMPANY, r"\b(GmbH|gGmbH|mbH|AG|UG|KG|KGaA|OHG|GbR|SE|eG|e\.\s?K\.|e\.\s?V\.|AöR|Ltd\.?|Limited|Inc\.?|LLC|B\.V\.|S\.[àa] ?r\.l\.|S\.A\.|SARL|Stadtwerke)(\W|$)");

/// Alle Beträge einer Zeile. Datumsangaben und Prozentsätze zählen nicht.
fn amounts(line: &str) -> Vec<(i64, Option<&'static str>)> {
    AMOUNT.captures_iter(line).filter_map(|found| {
        let number = found.get(3)?;
        let before = line[..number.start()].chars().next_back();
        let mut after = line[number.end()..].chars();
        let next = after.next();
        let joined = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if joined(before) || joined(next) || (matches!(before, Some('.' | ',' | '/')) && line[..number.start() - 1].ends_with(|c: char| c.is_ascii_digit())) { return None; }
        if matches!(next, Some('.' | ',' | '/' | '-')) && joined(after.clone().next()) { return None; }
        if line[number.end()..].trim_start_matches([' ', '\u{a0}', '\u{202f}']).starts_with('%') { return None; }
        let digits: String = number.as_str().chars().filter(char::is_ascii_digit).collect();
        let value: i64 = digits.parse().ok().filter(|value| *value < 100_000_000_00)?;
        let minus = found.get(2).is_some_and(|sign| !sign.as_str().trim().is_empty() && (sign.start() == 0 || line[..sign.start()].ends_with([' ', '\t', ':', '€', '$', '£'])));
        let currency = found.get(1).or(found.get(4)).map(|sign| match sign.as_str().to_uppercase().as_str() { "$" | "USD" => "USD", "£" | "GBP" => "GBP", "CHF" => "CHF", _ => "EUR" });
        Some((if minus { -value } else { value }, currency))
    }).collect()
}

fn total(lines: &[&str]) -> Option<(i64, Option<&'static str>)> {
    for label in [&*BEST, &*GOOD] {
        let mut found = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let Some(at) = label.find(line) else { continue };
            if PARTIAL.is_match(line) && !WHOLE.is_match(line) { continue; }
            let here = amounts(&line[at.start()..]);
            if !here.is_empty() { found.extend(here); continue; }
            // In vielen PDFs steht der Betrag erst in der nächsten Zeile.
            if let Some(next) = lines[index + 1..].iter().take(2).find(|next| !next.trim().is_empty()) {
                if !PARTIAL.is_match(next) { found.extend(amounts(next)); }
            }
        }
        if let Some(best) = found.into_iter().max_by_key(|(value, currency)| (value.abs(), currency.is_some())) { return Some(best); }
    }
    None
}

fn month(name: &str) -> Option<u32> {
    let name = fold(name);
    const NAMES: &[(&str, u32)] = &[("jan", 1), ("feb", 2), ("mar", 3), ("mrz", 3), ("apr", 4), ("mai", 5), ("may", 5), ("jun", 6), ("jul", 7), ("aug", 8), ("sep", 9), ("okt", 10), ("oct", 10), ("nov", 11), ("dez", 12), ("dec", 12)];
    NAMES.iter().find(|(start, _)| name.starts_with(start)).map(|(_, number)| *number)
}

pub(crate) fn dates(text: &str) -> Vec<NaiveDate> {
    let latest = chrono::Local::now().year() + 2;
    DATE.captures_iter(text).filter_map(|found| {
        let part = |index: usize| found.get(index).map(|m| m.as_str());
        let number = |index: usize| part(index).and_then(|text| text.parse::<u32>().ok());
        let (year, month, day) = if let Some(year) = number(1) { (year, number(2)?, number(3)?) }
            else if let Some(day) = number(4) { let year = number(6)?; (if year < 100 { year + 2000 } else { year }, number(5)?, day) }
            else if let Some(day) = number(7) { (number(9)?, month(part(8)?)?, day) }
            else { (number(12)?, month(part(10)?)?, number(11)?) };
        NaiveDate::from_ymd_opt(year as i32, month, day).filter(|date| (1990..=latest).contains(&date.year()))
    }).collect()
}

/// Datum hinter einer Beschriftung, in derselben oder der nächsten Zeile.
pub(crate) fn date_after(lines: &[&str], label: &Regex) -> Option<NaiveDate> {
    lines.iter().enumerate().find_map(|(index, line)| {
        let at = label.find(line)?;
        let near: String = line[at.start()..].chars().take(70).collect();
        dates(&near).first().copied().or_else(|| dates(lines[index + 1..].iter().find(|next| !next.trim().is_empty())?).first().copied())
    })
}

/// Der Text ohne Zahlungsfristen. Sie sollen nie als Rechnungsdatum gelten.
pub(crate) fn without_deadlines(lines: &[&str]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(lines.len());
    let mut skip = false;
    for line in lines {
        // Steht die Beschriftung allein, folgt ihr Datum in der nächsten Zeile.
        if skip && !line.trim().is_empty() { skip = false; if !DATED.is_match(line) { kept.push(String::new()); continue; } }
        match PAYABLE_ONLY.find(line) {
            Some(label) => {
                skip = line[..label.start()].trim().is_empty() && dates(line).is_empty();
                kept.push(line[..label.start()].to_string());
            }
            None => kept.push(line.to_string()),
        }
    }
    kept
}

fn number(text: &str, lines: &[&str]) -> Option<String> {
    let good = |value: &str| {
        let value = value.trim_end_matches(['.', '-', '/', '_']);
        (value.len() <= 40 && value.chars().any(|c| c.is_ascii_digit()) && DATE.find(value).is_none_or(|date| date.len() != value.len())).then(|| value.to_string())
    };
    if let Some(value) = NUMBER.captures_iter(text).find_map(|found| good(&found[1])) { return Some(value); }
    // Überschriften nebeneinander, Werte darunter
    for (index, line) in lines.iter().enumerate() {
        if NUMBER.find(line).is_some_and(|label| line[..label.start()].trim().is_empty()) {
            if let Some(value) = lines.get(index + 1).and_then(|next| next.split_whitespace().next()).and_then(good) { return Some(value); }
        }
    }
    TITLED_NUMBER.captures_iter(text).find_map(|found| good(&found[1]))
}

fn sender(source: &Source, text: &str, lines: &[&str]) -> Option<String> {
    let plain = fold(text);
    if let Some(known) = source.known.iter().filter(|name| name.chars().count() >= 4 && plain.contains(&fold(name))).max_by_key(|name| name.len()) { return Some(known.clone()); }
    if let Some(from) = source.from { return from_header(from); }
    lines.iter().take(400).find_map(|line| {
        line.split(['·', '|', '•', ',', ';', '\t']).flat_map(|part| part.split(" - ")).flat_map(|part| part.split("   ")).map(str::trim).find(|part| {
            let length = part.chars().count();
            (4..=70).contains(&length) && COMPANY.is_match(part) && !part.contains(':') && !part.contains('@') && part.split_whitespace().count() <= 9
        }).map(tidy)
    })
}

/// Absender aus der Kopfzeile einer E-Mail
pub(crate) fn from_header(from: &str) -> Option<String> {
    let (name, address) = from.split_once('<').map_or(("", from), |(name, address)| (name.trim().trim_matches('"'), address.trim_end_matches('>')));
    if !name.is_empty() { return Some(tidy(name)); }
    // service@rechnung.stadtwerke.de -> stadtwerke.de
    let host = address.rsplit('@').next()?.trim();
    let parts: Vec<&str> = host.split('.').collect();
    (parts.len() >= 2).then(|| parts[parts.len() - 2..].join("."))
}

pub(crate) fn tidy(name: &str) -> String { name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect() }

/// Inhalt des ersten passenden XML-Elements, gleich welcher Namensraum.
fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = xml;
    loop {
        let start = rest.find('<')?;
        let end = start + rest[start..].find('>')?;
        let tag = rest[start + 1..end].split_whitespace().next().unwrap_or("");
        if tag.rsplit(':').next() == Some(name) && !tag.starts_with('/') && !rest[..end].ends_with('/') {
            let inner = &rest[end + 1..];
            return Some(&inner[..inner.find(&format!("</{tag}"))?]);
        }
        rest = &rest[end + 1..];
    }
}

/// Elektronische Rechnung (XRechnung) in den Formaten UBL und CII.
fn electronic(xml: &str) -> Option<Invoice> {
    let text = |value: Option<&str>| value.map(|value| tidy(&crate::extract::strip_markup(value))).filter(|value| !value.is_empty());
    let cents = |value: Option<String>| value?.parse::<f64>().ok().map(|value| (value * 100.0).round() as i64);
    let currency = |value: Option<String>| value.filter(|code| code.len() == 3);
    if xml.contains("CrossIndustryInvoice") {
        let compact = |part: Option<&str>| text(part.and_then(|part| element(part, "DateTimeString"))).and_then(|day| NaiveDate::parse_from_str(&day, "%Y%m%d").ok()).map(|day| day.to_string());
        let document = element(xml, "ExchangedDocument");
        return Some(Invoice {
            sender: text(element(xml, "SellerTradeParty").and_then(|party| element(party, "Name"))),
            number: text(document.and_then(|part| element(part, "ID"))),
            date: compact(document.and_then(|part| element(part, "IssueDateTime"))),
            cents: cents(text(element(xml, "GrandTotalAmount"))),
            currency: currency(text(element(xml, "InvoiceCurrencyCode"))),
            payable: compact(element(xml, "DueDateDateTime")),
        });
    }
    if !(xml.contains("oasis:names:specification:ubl") && xml.contains("Invoice-2")) { return None; }
    let party = element(xml, "AccountingSupplierParty");
    let day = |name| text(element(xml, name)).filter(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok());
    Some(Invoice {
        sender: text(party.and_then(|part| element(part, "RegistrationName"))).or(text(party.and_then(|part| element(part, "Name")))),
        number: text(element(xml, "ID")),
        date: day("IssueDate"),
        cents: cents(text(element(xml, "TaxInclusiveAmount"))),
        currency: currency(text(element(xml, "DocumentCurrencyCode"))),
        payable: day("DueDate"),
    })
}

/// Liefert nur dann etwas, wenn der Text wirklich nach einer Rechnung aussieht.
pub fn read(source: &Source, text: &str) -> Option<Invoice> {
    if source.kind == "code" { return source.name.to_lowercase().ends_with(".xml").then(|| electronic(text)).flatten(); }
    if !["pdf", "image", "mail", "text"].contains(&source.kind) { return None; }
    let end = text.char_indices().nth(60_000).map_or(text.len(), |(at, _)| at);
    let text = &text[..end];
    let head = &text[..text.char_indices().nth(6_000).map_or(text.len(), |(at, _)| at)];
    let named = NAMED.is_match(source.name);
    if SALARY.is_match(head) { return None; }
    if !(named || STRONG.is_match(text) || TITLE.is_match(head)) { return None; }
    let lines: Vec<&str> = text.lines().collect();
    let (sum, number) = (total(&lines), number(text, &lines));
    // Ein Betrag ohne Währung und ohne Rechnungsnummer kann alles Mögliche sein.
    let sure = match (&sum, &number) { (Some((_, currency)), number) => number.is_some() || currency.is_some(), (None, Some(_)) => named || TITLE.is_match(head), _ => false };
    if !sure { return None; }
    let euro = || text.contains('€') || text.contains("EUR") || text.contains("Euro");
    let rest = without_deadlines(&lines);
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let date = date_after(&lines, &DATED).or_else(|| date_after(&rest, &PLAIN_DATE)).or_else(|| dates(&rest.join("\n").chars().take(6_000).collect::<String>()).first().copied())
        .filter(|date| *date <= chrono::Local::now().date_naive() + chrono::Days::new(62));
    let payable = lines.iter().enumerate().filter(|(_, line)| PAYABLE_ONLY.is_match(line)).find_map(|(index, line)| {
        let at = PAYABLE.find(line)?;
        dates(&line[at.start()..]).last().copied().or_else(|| dates(lines.get(index + 1)?).first().copied())
    }).filter(|day| date.is_none_or(|date| *day >= date));
    Some(Invoice {
        sender: sender(source, text, &lines),
        number,
        date: date.map(|date| date.to_string()),
        currency: sum.map(|(_, currency)| currency.map_or(if euro() { "EUR" } else { "" }, |currency| currency).to_string()).filter(|currency| !currency.is_empty()),
        cents: sum.map(|(value, _)| value),
        payable: payable.map(|day| day.to_string()),
    })
}

/// 123456 -> "1.234,56"
pub fn money(cents: i64) -> String {
    let whole = (cents.unsigned_abs() / 100).to_string();
    let mut out = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 { out.push('.'); }
        out.push(digit);
    }
    format!("{}{out},{:02}", if cents < 0 { "-" } else { "" }, cents.unsigned_abs() % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(text: &str) -> Option<Invoice> { read(&Source { name: "scan.pdf", kind: "pdf", ..Default::default() }, text) }
    fn some(text: &str) -> Option<String> { Some(text.to_string()) }

    #[test]
    fn typische_rechnung() {
        let found = pdf("Stadtwerke Musterstadt GmbH · Hauptstr. 1 · 12345 Musterstadt\nErika Beispiel\nRechnung\nRechnungsnummer: SW-2026/0815\nLieferdatum: 01.10.2026\nRechnungsdatum: 02.11.2026\n\
            Arbeitspreis 1.200 kWh 0,32 EUR 384,00 EUR\nNettobetrag 1.000,00 EUR\nzzgl. 19,00 % MwSt. 190,00 EUR\nRechnungsbetrag 1.190,00 EUR\nZahlbar bis 16.11.2026 ohne Abzug.").unwrap();
        assert_eq!(found, Invoice { sender: some("Stadtwerke Musterstadt GmbH"), number: some("SW-2026/0815"), date: some("2026-11-02"), cents: Some(119_000), currency: some("EUR"), payable: some("2026-11-16") });
    }

    #[test]
    fn spalten_und_englisch() {
        let found = pdf("Rechnungsnummer Rechnungsdatum Kundennummer\n4711 05.03.2025 99\nGesamt inkl. MwSt.\n49,90 €\n").unwrap();
        assert_eq!((found.number, found.date, found.cents), (some("4711"), some("2025-03-05"), Some(4990)));
        let found = pdf("Example Tools Ltd\nInvoice number INV-0042\nDate of issue November 2, 2026\nSubtotal $1,000.00\nTax $80.00\nAmount due $1,080.00 USD").unwrap();
        assert_eq!((found.sender, found.number, found.date, found.cents, found.currency), (some("Example Tools Ltd"), some("INV-0042"), some("2026-11-02"), Some(108_000), some("USD")));
    }

    #[test]
    fn e_mail_ohne_anhang() {
        let source = Source { name: "Ihre Rechnung", kind: "mail", from: Some("Musikdienst <no-reply@musik.example>"), known: &[] };
        let found = read(&source, "Ihre Rechnung\nHallo, am 3. Dezember 2026 haben wir 9,99 € abgebucht.\nGesamtbetrag: 9,99 €").unwrap();
        assert_eq!((found.sender, found.cents, found.date), (some("Musikdienst"), Some(999), some("2026-12-03")));
        let host = read(&Source { from: Some("service@rechnung.strom.example"), ..source }, "Rechnungsnummer 12345\nSumme 5,00 EUR").unwrap();
        assert_eq!(host.sender, some("strom.example"));
    }

    #[test]
    fn zahlungsfrist_ist_kein_rechnungsdatum() {
        for deadline in ["Zu zahlen bis 14.01.2027", "Zahlbar bis zum 14.01.2027 ohne Abzug", "Fällig am\n14.01.2027", "Bitte zahlen Sie den Betrag bis zum 14.01.2027.", "Due date: January 14, 2027"] {
            let found = pdf(&format!("Rechnungsnummer: 12\nRechnungsbetrag 50,00 EUR\n{deadline}")).unwrap();
            assert_eq!((found.date, found.payable), (None, some("2027-01-14")), "{deadline}");
            let found = pdf(&format!("{deadline}\nMusterstadt, den 20.12.2026\nRechnungsnummer: 12\nRechnungsbetrag 50,00 EUR")).unwrap();
            assert_eq!((found.date, found.payable), (some("2026-12-20"), some("2027-01-14")), "{deadline}");
        }
    }

    #[test]
    fn keine_rechnung() {
        assert_eq!(pdf("Mietvertrag\nDie Miete beträgt 850,00 EUR. Schäden werden dem Mieter in Rechnung gestellt."), None);
        assert_eq!(pdf("Angebot der Woche: Kaffee 4,99 €\nJetzt sparen, Gesamt 3,99 €"), None);
        assert_eq!(read(&Source { name: "Rechnung.csv", kind: "table", ..Default::default() }, "Rechnungsnummer;1\nSumme;5,00 €"), None);
        // Ohne erkennbaren Betrag wird nichts geraten.
        let found = read(&Source { name: "Rechnung 7.pdf", kind: "pdf", ..Default::default() }, "Rechnungsnummer: 7\nVielen Dank, Position A 12,00 EUR").unwrap();
        assert_eq!((found.number, found.cents), (some("7"), None));
    }

    #[test]
    fn eigene_angaben_helfen_und_gutschrift_bleibt_negativ() {
        let known = ["Bäckerei Krume".to_string()];
        let found = read(&Source { name: "a.pdf", kind: "pdf", known: &known, ..Default::default() }, "BAECKEREI\nbäckerei krume\nQuittung\nSumme EUR -12,50").unwrap();
        assert_eq!((found.sender, found.cents), (some("Bäckerei Krume"), Some(-1250)));
    }

    #[test]
    fn elektronische_rechnung() {
        let source = Source { name: "x.xml", kind: "code", ..Default::default() };
        let cii = "<rsm:CrossIndustryInvoice><rsm:ExchangedDocument><ram:ID>R-1</ram:ID><ram:IssueDateTime><udt:DateTimeString format=\"102\">20261102</udt:DateTimeString></ram:IssueDateTime></rsm:ExchangedDocument>\
            <ram:SellerTradeParty><ram:Name>Muster &amp; Co</ram:Name></ram:SellerTradeParty><ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode><ram:GrandTotalAmount>119.00</ram:GrandTotalAmount></rsm:CrossIndustryInvoice>";
        let found = read(&source, cii).unwrap();
        assert_eq!((found.sender, found.number, found.date, found.cents), (some("Muster & Co"), some("R-1"), some("2026-11-02"), Some(11_900)));
        assert_eq!(read(&source, "<config><ID>1</ID></config>"), None);
    }

    #[test]
    fn betraege() {
        assert_eq!(amounts("vom 01.11.2026 mit 19,00 % sind 1.234,56 €"), vec![(123_456, Some("EUR"))]);
        assert_eq!(money(123_456_789), "1.234.567,89");
        assert_eq!(money(-5), "-0,05");
    }
}
