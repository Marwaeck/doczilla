//! Übersicht eines Steuerjahrs als PDF. Entsteht vollständig auf diesem Mac, mit den Schriften, die jedes PDF-Programm mitbringt.
use crate::invoice::money;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

pub struct Row {
    pub index: usize,
    /// TT.MM.JJJJ
    pub day: String,
    /// Kein Rechnungsdatum gefunden, der Tag ist das Dateidatum.
    pub from_file: bool,
    pub name: String,
    pub sender: String,
    pub number: String,
    pub cents: Option<i64>,
    pub currency: String,
}

const W: f32 = 595.28;
const H: f32 = 841.89;
const LEFT: f32 = 50.0;
const RIGHT: f32 = W - 50.0;
const BOTTOM: f32 = 64.0;
/// Linke Kanten der Spalten: Nr., Datum, Absender und Datei, Rechnungsnummer. Der Betrag steht rechtsbündig.
const COLUMNS: [f32; 4] = [LEFT, 74.0, 134.0, 350.0];

/// Breiten der Schrift Helvetica für die Zeichen 32 bis 126, in Tausendsteln
const WIDTHS: [u16; 95] = [278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015,
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333,
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584];
/// Dasselbe für Helvetica Bold
const BOLD: [u16; 95] = [278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975,
    722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333,
    556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584];

/// Zeichen in der Kodierung WinAnsi. Was sie nicht kennt, verliert höchstens seinen Akzent.
fn encode(text: &str) -> Vec<u8> {
    let single = |c: char| -> Option<u8> {
        Some(match c {
            ' '..='~' | '\u{a1}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80, '‚' => 0x82, '„' => 0x84, '…' => 0x85, '‘' => 0x91, '’' => 0x92, '“' => 0x93, '”' => 0x94, '•' => 0x95, '–' => 0x96, '—' => 0x97,
            'Š' => 0x8a, 'š' => 0x9a, 'Ž' => 0x8e, 'ž' => 0x9e, 'Œ' => 0x8c, 'œ' => 0x9c, 'Ÿ' => 0x9f, '™' => 0x99,
            '\u{a0}' | '\u{202f}' | '\t' => b' ',
            _ => return None,
        })
    };
    text.nfc().filter(|c| !c.is_control() || *c == '\t').map(|c| single(c).or_else(|| match c {
        'ł' => Some(b'l'), 'Ł' => Some(b'L'), 'ı' => Some(b'i'), 'đ' => Some(b'd'), 'Đ' => Some(b'D'),
        _ => std::iter::once(c).nfd().next().filter(|base| *base != c).and_then(single),
    }).unwrap_or(b'?')).collect()
}

fn width(text: &[u8], bold: bool, size: f32) -> f32 {
    let table = if bold { &BOLD } else { &WIDTHS };
    let total: u32 = text.iter().map(|byte| match byte {
        32..=126 => table[(*byte - 32) as usize] as u32,
        0x80 => 556, 0x84 | 0x93 | 0x94 => if bold { 500 } else { 333 }, 0x85 | 0x97 | 0x99 => 1000, 0x82 | 0x91 | 0x92 => 278,
        0xc0..=0xff => {
            // Buchstaben mit Akzent sind so breit wie ohne.
            let base = std::iter::once(*byte as char).nfd().next().filter(char::is_ascii).map(|c| table[(c as u8 - 32) as usize] as u32);
            base.unwrap_or(if bold { 611 } else { 611 })
        }
        _ => 556,
    }).sum();
    total as f32 * size / 1000.0
}

struct Page { content: Content, y: f32 }
struct Writer { pages: Vec<Page>, year: i32 }

impl Writer {
    fn new(year: i32) -> Writer { let mut writer = Writer { pages: vec![], year }; writer.turn(); writer }
    fn page(&mut self) -> &mut Page { self.pages.last_mut().unwrap() }
    fn y(&self) -> f32 { self.pages.last().unwrap().y }
    fn down(&mut self, by: f32) { self.page().y -= by; }

    /// Beginnt eine neue Seite.
    fn turn(&mut self) {
        self.pages.push(Page { content: Content::new(), y: H - 62.0 });
        if self.pages.len() > 1 {
            let title = format!("Steuerübersicht {}", self.year);
            self.text(LEFT, &title, 8.5, false, 0.4);
            self.down(26.0);
        }
    }

    fn text(&mut self, x: f32, text: &str, size: f32, bold: bool, gray: f32) { self.raw(x, &encode(text), size, bold, gray); }

    fn raw(&mut self, x: f32, text: &[u8], size: f32, bold: bool, gray: f32) {
        let page = self.page();
        let y = page.y;
        page.content.save_state().set_fill_gray(gray);
        page.content.begin_text().set_font(Name(if bold { b"B" } else { b"R" }), size).next_line(x, y).show(Str(text)).end_text();
        page.content.restore_state();
    }

    fn right(&mut self, edge: f32, text: &str, size: f32, bold: bool, gray: f32) {
        let text = encode(text);
        self.raw(edge - width(&text, bold, size), &text, size, bold, gray);
    }

    /// Kürzt mit Auslassungspunkten, damit keine Spalte in die nächste läuft.
    fn fit(&mut self, x: f32, room: f32, text: &str, size: f32, gray: f32) {
        let mut text = encode(text);
        if width(&text, false, size) > room {
            while !text.is_empty() && width(&text, false, size) + width(&[0x85], false, size) > room { text.pop(); }
            text.push(0x85);
        }
        self.raw(x, &text, size, false, gray);
    }

    fn rule(&mut self, thickness: f32, gray: f32) {
        let page = self.page();
        let y = page.y;
        page.content.save_state().set_stroke_gray(gray).set_line_width(thickness).move_to(LEFT, y).line_to(RIGHT, y).stroke().restore_state();
    }

    fn head(&mut self) {
        for (x, label) in COLUMNS.iter().zip(["Nr.", "Datum", "Absender und Datei", "Rechnungsnummer"]) { self.text(*x, label, 8.0, false, 0.4); }
        self.right(RIGHT, "Betrag", 8.0, false, 0.4);
        self.down(6.0);
        self.rule(0.5, 0.6);
        self.down(13.0);
    }

    fn finish(mut self) -> Vec<u8> {
        let (count, year) = (self.pages.len(), self.year);
        let made = format!("Erstellt am {} mit DocZilla", chrono::Local::now().format("%d.%m.%Y"));
        for index in 0..count {
            let mut page = std::mem::replace(&mut self.pages[index], Page { content: Content::new(), y: 0.0 });
            page.y = 36.0;
            let mut writer = Writer { pages: vec![page], year };
            writer.text(LEFT, &made, 8.0, false, 0.4);
            writer.right(RIGHT, &format!("Seite {} von {count}", index + 1), 8.0, false, 0.4);
            self.pages[index] = writer.pages.pop().unwrap();
        }
        let mut pdf = Pdf::new();
        let (catalog, tree, regular, bold, info) = (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4), Ref::new(5));
        let page_ref = |index: usize| Ref::new(6 + index as i32 * 2);
        pdf.catalog(catalog).pages(tree).lang(TextStr("de-DE"));
        pdf.document_info(info).title(TextStr(&format!("Steuerübersicht {year}"))).creator(TextStr("DocZilla"));
        pdf.pages(tree).kids((0..count).map(page_ref)).count(count as i32);
        for (id, base) in [(regular, &b"Helvetica"[..]), (bold, b"Helvetica-Bold")] { pdf.type1_font(id).base_font(Name(base)).encoding_predefined(Name(b"WinAnsiEncoding")); }
        for (index, page) in self.pages.into_iter().enumerate() {
            let content = Ref::new(page_ref(index).get() + 1);
            let mut entry = pdf.page(page_ref(index));
            entry.media_box(Rect::new(0.0, 0.0, W, H)).parent(tree).contents(content);
            entry.resources().fonts().pair(Name(b"R"), regular).pair(Name(b"B"), bold);
            entry.finish();
            pdf.stream(content, &page.content.finish());
        }
        pdf.finish()
    }
}

fn amount(cents: i64, currency: &str) -> String {
    format!("{} {}", money(cents), match currency { "EUR" => "€", other => other }).trim_end().to_string()
}

fn sums<'a>(rows: impl Iterator<Item = &'a Row>) -> Vec<String> {
    let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
    for row in rows { if let Some(cents) = row.cents { *sums.entry(&row.currency).or_default() += cents; } }
    sums.into_iter().map(|(currency, cents)| amount(cents, currency)).collect()
}

pub fn render(year: i32, groups: Vec<(String, Vec<Row>)>) -> Vec<u8> {
    let count = |n: usize| if n == 1 { "1 Beleg".to_string() } else { format!("{n} Belege") };
    let all = || groups.iter().flat_map(|(_, rows)| rows);
    let missing = all().filter(|row| row.cents.is_none()).count();
    let mut w = Writer::new(year);
    w.down(6.0);
    w.text(LEFT, &format!("Steuerübersicht {year}"), 22.0, true, 0.0);
    w.down(30.0);
    // Zusammenfassung nach Kategorie
    for (name, rows) in &groups {
        if w.y() < BOTTOM + 40.0 { w.turn(); }
        let values = sums(rows.iter());
        w.fit(LEFT, 280.0, name, 10.0, 0.0);
        w.right(390.0, &count(rows.len()), 10.0, false, 0.4);
        for (index, value) in values.iter().enumerate() { if index > 0 { w.down(14.0); } w.right(RIGHT, value, 10.0, false, 0.0); }
        if values.is_empty() { w.right(RIGHT, "ohne Betrag", 10.0, false, 0.4); }
        w.down(6.0);
        w.rule(0.4, 0.8);
        w.down(14.0);
    }
    w.text(LEFT, "Summe der erkannten Beträge", 10.0, true, 0.0);
    w.right(390.0, &count(all().count()), 10.0, false, 0.4);
    for (index, value) in sums(all()).iter().enumerate() { if index > 0 { w.down(14.0); } w.right(RIGHT, value, 10.0, true, 0.0); }
    w.down(24.0);
    w.text(LEFT, "Beträge und Daten hat DocZilla aus den Belegen ausgelesen. Bitte prüfe sie, bevor du sie weitergibst.", 8.5, false, 0.4);
    if missing > 0 {
        w.down(12.0);
        w.text(LEFT, &(if missing == 1 { "Bei 1 Beleg wurde kein Betrag gefunden. Er fehlt in der Summe.".to_string() } else { format!("Bei {missing} Belegen wurde kein Betrag gefunden. Sie fehlen in der Summe.") }), 8.5, false, 0.4);
    }
    if all().any(|row| row.from_file) {
        w.down(12.0);
        w.text(LEFT, "* Kein Rechnungsdatum gefunden, angegeben ist das Datum der Datei.", 8.5, false, 0.4);
    }
    w.down(34.0);
    for (name, rows) in &groups {
        // Überschrift, Spaltenkopf und die ersten Zeilen bleiben zusammen.
        if w.y() < BOTTOM + 110.0 { w.turn(); }
        w.text(LEFT, name, 12.0, true, 0.0);
        w.down(20.0);
        w.head();
        for row in rows {
            let double = !row.sender.is_empty();
            let height = if double { 27.0 } else { 17.0 };
            if w.y() - height < BOTTOM - 10.0 { w.turn(); w.head(); }
            w.text(COLUMNS[0], &row.index.to_string(), 9.0, false, 0.4);
            w.text(COLUMNS[1], &format!("{}{}", row.day, if row.from_file { "*" } else { "" }), 9.0, false, 0.0);
            w.fit(COLUMNS[2], 206.0, if double { &row.sender } else { &row.name }, 9.0, 0.0);
            w.fit(COLUMNS[3], 110.0, &row.number, 9.0, 0.0);
            match row.cents { Some(cents) => w.right(RIGHT, &amount(cents, &row.currency), 9.0, false, 0.0), None => w.right(RIGHT, "kein Betrag", 9.0, false, 0.4) }
            if double { w.down(10.0); w.fit(COLUMNS[2], 206.0, &row.name, 7.5, 0.4); }
            w.down(5.0);
            w.rule(0.3, 0.85);
            w.down(12.0);
        }
        for value in sums(rows.iter()) {
            if w.y() < BOTTOM { w.turn(); }
            w.text(COLUMNS[2], &format!("Summe {name}").chars().take(48).collect::<String>(), 9.0, true, 0.0);
            w.right(RIGHT, &value, 9.0, true, 0.0);
            w.down(14.0);
        }
        w.down(18.0);
    }
    w.finish()
}
