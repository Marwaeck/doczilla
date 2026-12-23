//! Kern von DocZilla: Einlesen, Zuordnungen, Regeln, Suche, Vorschau, Prüfung.
//!
//! Grundsatz: Originaldateien werden nur gelesen. Die einzige Ausnahme ist
//! [`mover`], die der Nutzer im Dialog ausdrücklich bestätigt.

pub mod check;
pub mod engine;
pub mod extract;
pub mod glimpse;
pub mod invoice;
pub mod kind;
pub mod overview;
pub mod pages;
pub mod letter;
pub mod mail;
pub mod mover;
pub mod native;
pub mod preview;
pub mod query;
pub mod rules;
pub mod scan;
pub mod store;
pub mod thumbs;

pub use ::anyhow::{self, anyhow, bail, Result};
pub use engine::Engine;

/// Vergleichsform für Suche und Regeln: klein, ohne Akzente, ß als ss.
pub fn fold(text: &str) -> String {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .replace('ß', "ss")
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

pub fn parent_dir(path: &str) -> &str {
    path.trim_end_matches('/').rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Liegt `path` in `dir`? Verwechselt /a/Doc nicht mit /a/Docs.
pub fn is_inside(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}
