//! Data that DocZilla keeps: where to look, and a search index that only
//! remembers *where* documents live and *what* they contain. Files are never
//! moved, copied or changed.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::search::fold;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Pdf,
    Word,
    Sheet,
    Slides,
    Text,
    Image,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Pdf,
        Kind::Word,
        Kind::Sheet,
        Kind::Slides,
        Kind::Text,
        Kind::Image,
        Kind::Other,
    ];

    pub fn from_ext(ext: &str) -> Option<Kind> {
        Some(match ext {
            "pdf" => Kind::Pdf,
            "doc" | "docx" | "docm" | "dot" | "dotx" | "odt" | "rtf" | "pages" | "wpd" | "wps" => {
                Kind::Word
            }
            "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" | "numbers" | "csv" | "tsv" => Kind::Sheet,
            "ppt" | "pptx" | "pps" | "ppsx" | "odp" | "key" => Kind::Slides,
            "txt" | "md" | "markdown" | "log" | "json" | "xml" | "html" | "htm" | "tex" | "yaml"
            | "yml" | "ini" | "rst" | "org" | "nfo" => Kind::Text,
            "jpg" | "jpeg" | "png" | "heic" | "heif" | "tif" | "tiff" | "gif" | "bmp" | "webp" => {
                Kind::Image
            }
            "epub" | "xps" | "oxps" | "vcf" | "ics" | "msg" | "djvu" | "mobi" => Kind::Other,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Word => "Texte & Briefe",
            Kind::Sheet => "Tabellen",
            Kind::Slides => "Präsentationen",
            Kind::Text => "Notizen & Textdateien",
            Kind::Image => "Bilder & Scans",
            Kind::Other => "Sonstige",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DocEntry {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub ext: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: i64,
    pub text: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(skip)]
    pub name_f: String,
    #[serde(skip)]
    pub dir_f: String,
    #[serde(skip)]
    pub text_f: String,
}

impl DocEntry {
    pub fn prepare(&mut self) {
        self.name_f = fold(&self.name);
        self.dir_f = fold(&self.dir);
        self.text_f = fold(&self.text);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MailEntry {
    /// The file the message lives in (an .emlx/.eml file or a whole mbox).
    pub file: String,
    /// Byte position inside an mbox file, if the file holds many messages.
    pub offset: Option<u64>,
    pub file_size: u64,
    pub file_mtime: i64,
    pub source: String,
    pub mailbox: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: i64,
    pub attachments: Vec<String>,
    pub body: String,
    #[serde(skip)]
    pub head_f: String,
    #[serde(skip)]
    pub body_f: String,
}

impl MailEntry {
    pub fn prepare(&mut self) {
        self.head_f = fold(&format!(
            "{}\n{}\n{}\n{}\n{}",
            self.subject,
            self.from,
            self.to,
            self.mailbox,
            self.attachments.join("\n")
        ));
        self.body_f = fold(&self.body);
    }

    pub fn can_open(&self) -> bool {
        self.offset.is_none()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Location {
    pub path: String,
    pub enabled: bool,
    #[serde(default)]
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub locations: Vec<Location>,
    pub mail_sources: Vec<Location>,
    #[serde(default)]
    pub include_images: bool,
    #[serde(default)]
    pub grid_view: bool,
}

impl Settings {
    pub fn initial() -> Settings {
        let mut locations = Vec::new();
        for d in [dirs::document_dir(), dirs::desktop_dir(), dirs::download_dir()]
            .into_iter()
            .flatten()
        {
            if d.is_dir() {
                locations.push(Location {
                    path: d.to_string_lossy().into_owned(),
                    enabled: true,
                    label: String::new(),
                });
            }
        }
        Settings {
            locations,
            mail_sources: crate::mail::detect_sources(),
            include_images: false,
            grid_view: false,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct IndexFile {
    pub version: u32,
    pub finished: i64,
    pub docs: Vec<DocEntry>,
    pub mails: Vec<MailEntry>,
    pub errors: Vec<String>,
    pub mail_denied: Vec<String>,
}

#[derive(Serialize)]
pub struct IndexFileRef<'a> {
    pub version: u32,
    pub finished: i64,
    pub docs: &'a [DocEntry],
    pub mails: &'a [MailEntry],
    pub errors: &'a [String],
    pub mail_denied: &'a [String],
}

/// Where DocZilla keeps its own small files (settings + search index).
#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn new(over: Option<PathBuf>) -> Store {
        let dir = over.unwrap_or_else(|| {
            dirs::data_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("DocZilla")
        });
        let _ = std::fs::create_dir_all(&dir);
        Store { dir }
    }

    pub fn thumb_dir(&self) -> PathBuf {
        self.dir.join("thumbs")
    }

    fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    pub fn load_settings(&self) -> Settings {
        std::fs::read(self.settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| {
                let s = Settings::initial();
                self.save_settings(&s);
                s
            })
    }

    pub fn save_settings(&self, s: &Settings) {
        if let Ok(b) = serde_json::to_vec_pretty(s) {
            write_atomic(&self.settings_path(), &b);
        }
    }

    pub fn load_index(&self) -> Option<IndexFile> {
        let b = std::fs::read(self.index_path()).ok()?;
        serde_json::from_slice(&b).ok()
    }

    pub fn save_index(&self, idx: &IndexFileRef) {
        if let Ok(b) = serde_json::to_vec(idx) {
            write_atomic(&self.index_path(), &b);
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}
