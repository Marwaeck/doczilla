//! Matching and snippets. `fold` lower-cases text while keeping every byte
//! position the same, so a hit found in folded text can be cut from the
//! original text at the same place.

use eframe::egui::{text::LayoutJob, Color32, FontId, Stroke, TextFormat};

use crate::model::{DocEntry, MailEntry};

pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mut low = c.to_lowercase();
        match (low.next(), low.next()) {
            (Some(l), None) if l.len_utf8() == c.len_utf8() => out.push(l),
            _ => out.push(c),
        }
    }
    out
}

pub fn terms(q: &str) -> Vec<String> {
    fold(q)
        .split_whitespace()
        .map(|t| t.trim_matches(|c| c == '"' || c == '\''))
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

pub fn score_doc(d: &DocEntry, terms: &[String], names_only: bool) -> Option<u32> {
    let mut score = 0u32;
    for t in terms {
        let in_name = d.name_f.contains(t.as_str());
        let in_dir = d.dir_f.contains(t.as_str());
        let in_text = !names_only && d.text_f.contains(t.as_str());
        if !(in_name || in_dir || in_text) {
            return None;
        }
        if in_name {
            score += 120;
        }
        if in_dir {
            score += 15;
        }
        if in_text {
            score += 20 + d.text_f.matches(t.as_str()).take(30).count() as u32;
        }
    }
    Some(score)
}

pub fn score_mail(m: &MailEntry, terms: &[String]) -> Option<u32> {
    let mut score = 0u32;
    for t in terms {
        let in_head = m.head_f.contains(t.as_str());
        let in_body = m.body_f.contains(t.as_str());
        if !(in_head || in_body) {
            return None;
        }
        if in_head {
            score += 100;
        }
        if in_body {
            score += 20 + m.body_f.matches(t.as_str()).take(30).count() as u32;
        }
    }
    Some(score)
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// A short piece of `text` around the first hit, on one line.
pub fn snippet(text: &str, folded: &str, terms: &[String]) -> Option<String> {
    let pos = terms.iter().filter_map(|t| folded.find(t.as_str())).min()?;
    let start = floor_boundary(text, pos.saturating_sub(60));
    let end = ceil_boundary(text, pos + 220);
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.push_str(&text[start..end].replace(['\n', '\r', '\t'], " "));
    if end < text.len() {
        s.push('…');
    }
    Some(s)
}

/// Lays out `text` with every search hit marked.
pub fn highlight_job(
    text: &str,
    terms: &[String],
    font: FontId,
    color: Color32,
    hit_bg: Color32,
    hit_fg: Color32,
) -> LayoutJob {
    let folded = fold(text);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for t in terms {
        if t.is_empty() {
            continue;
        }
        for (i, _) in folded.match_indices(t.as_str()) {
            ranges.push((i, i + t.len()));
            if ranges.len() > 4000 {
                break;
            }
        }
    }
    ranges.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in ranges {
        if let Some(last) = merged.last_mut() {
            if r.0 <= last.1 {
                last.1 = last.1.max(r.1);
                continue;
            }
        }
        merged.push(r);
    }
    let normal = TextFormat::simple(font.clone(), color);
    let hit = TextFormat {
        font_id: font,
        color: hit_fg,
        background: hit_bg,
        underline: Stroke::NONE,
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for (a, b) in merged {
        if !text.is_char_boundary(a) || !text.is_char_boundary(b) {
            continue;
        }
        if a > at {
            job.append(&text[at..a], 0.0, normal.clone());
        }
        job.append(&text[a..b], 0.0, hit.clone());
        at = b;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, normal);
    }
    job
}
