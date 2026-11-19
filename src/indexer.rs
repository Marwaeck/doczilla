//! Background work: loading the saved index and (re)building it.
//! Unchanged files are taken over from the previous index, so updating is quick.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use eframe::egui;
use walkdir::WalkDir;

use crate::extract::extract;
use crate::mail::{self, MailFile};
use crate::model::{DocEntry, IndexFile, IndexFileRef, Kind, MailEntry, Settings, Store};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Load,
    Index,
}

#[derive(Default)]
pub struct Progress {
    pub phase: String,
    pub count: usize,
    pub current: String,
    pub finished: bool,
    pub done: Option<IndexFile>,
}

pub struct Job {
    pub kind: JobKind,
    pub progress: Arc<Mutex<Progress>>,
    pub cancel: Arc<AtomicBool>,
}

pub fn spawn_load(store: Store, ctx: egui::Context) -> Job {
    let progress = Arc::new(Mutex::new(Progress {
        phase: "Index wird geladen …".into(),
        ..Default::default()
    }));
    let p = progress.clone();
    std::thread::spawn(move || {
        let idx = store.load_index().map(|mut idx| {
            for d in &mut idx.docs {
                d.prepare();
            }
            for m in &mut idx.mails {
                m.prepare();
            }
            idx
        });
        let mut g = p.lock().unwrap();
        g.done = idx;
        g.finished = true;
        drop(g);
        ctx.request_repaint();
    });
    Job {
        kind: JobKind::Load,
        progress,
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

pub fn spawn_index(
    settings: Settings,
    prev_docs: Arc<Vec<DocEntry>>,
    prev_mails: Arc<Vec<MailEntry>>,
    store: Store,
    ctx: egui::Context,
) -> Job {
    let progress = Arc::new(Mutex::new(Progress {
        phase: "Dokumente werden gesucht …".into(),
        ..Default::default()
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (p, c) = (progress.clone(), cancel.clone());
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let res = run_index(&settings, &prev_docs, &prev_mails, &p, &c, &ctx);
            if let Some(idx) = &res {
                store.save_index(&IndexFileRef {
                    version: 1,
                    finished: idx.finished,
                    docs: &idx.docs,
                    mails: &idx.mails,
                    errors: &idx.errors,
                    mail_denied: &idx.mail_denied,
                });
            }
            let mut g = p.lock().unwrap();
            g.done = res;
            g.finished = true;
            drop(g);
            ctx.request_repaint();
        })
        .expect("thread");
    Job {
        kind: JobKind::Index,
        progress,
        cancel,
    }
}

fn mtime_of(md: &std::fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

const SKIP_DIRS: &[&str] = &["node_modules", "__pycache__", "$RECYCLE.BIN", "System Volume Information"];
const SKIP_PACKAGES: &[&str] = &[
    ".app", ".photoslibrary", ".musiclibrary", ".tvlibrary", ".imovielibrary", ".fcpbundle",
    ".framework", ".bundle", ".xcodeproj", ".xcworkspace", ".logicx", ".band", ".photolibrary",
    ".aplibrary", ".lrdata", ".kext", ".plugin",
];

fn skip_dir(path: &Path, home_library: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    if name.starts_with('.') || SKIP_DIRS.contains(&name.as_ref()) {
        return true;
    }
    let lower = name.to_lowercase();
    if SKIP_PACKAGES.iter().any(|s| lower.ends_with(s)) {
        return true;
    }
    path == home_library
}

struct Ticker<'a> {
    p: &'a Mutex<Progress>,
    ctx: &'a egui::Context,
    last: Instant,
}

impl Ticker<'_> {
    fn tick(&mut self, count: usize, current: &str) {
        if self.last.elapsed() > Duration::from_millis(80) {
            self.last = Instant::now();
            let mut g = self.p.lock().unwrap();
            g.count = count;
            g.current = current.to_string();
            drop(g);
            self.ctx.request_repaint();
        }
    }
    fn phase(&mut self, phase: &str) {
        let mut g = self.p.lock().unwrap();
        g.phase = phase.to_string();
        g.count = 0;
        g.current.clear();
        drop(g);
        self.ctx.request_repaint();
    }
}

fn run_index(
    settings: &Settings,
    prev_docs: &[DocEntry],
    prev_mails: &[MailEntry],
    p: &Mutex<Progress>,
    cancel: &AtomicBool,
    ctx: &egui::Context,
) -> Option<IndexFile> {
    let mut tick = Ticker {
        p,
        ctx,
        last: Instant::now(),
    };
    let home_library = dirs::home_dir()
        .map(|h| h.join("Library"))
        .unwrap_or_else(|| PathBuf::from("/nonexistent"));
    let prev: HashMap<&str, &DocEntry> = prev_docs.iter().map(|d| (d.path.as_str(), d)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut docs = Vec::new();
    let mut errors = Vec::new();

    // ---------- documents ----------
    for loc in settings.locations.iter().filter(|l| l.enabled) {
        let root = Path::new(&loc.path);
        if !root.exists() {
            errors.push(format!("Ordner nicht gefunden: {}", loc.path));
            continue;
        }
        let walker = WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.file_type().is_dir() || !skip_dir(e.path(), &home_library));
        for entry in walker {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    if errors.len() < 200 {
                        let path = e.path().map(|p| p.display().to_string()).unwrap_or_default();
                        errors.push(format!("Kein Zugriff: {path}"));
                    }
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with("~$") {
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let Some(kind) = Kind::from_ext(&ext) else {
                continue;
            };
            if kind == Kind::Image && !settings.include_images {
                continue;
            }
            let path_s = path.to_string_lossy().into_owned();
            if !seen.insert(path_s.clone()) {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            let size = md.len();
            let modified = mtime_of(&md);
            tick.tick(docs.len(), &name);
            if let Some(old) = prev.get(path_s.as_str()) {
                if old.size == size && old.modified == modified && old.kind == kind {
                    docs.push((*old).clone());
                    continue;
                }
            }
            let (text, note) = extract(path, &ext, size);
            let mut d = DocEntry {
                dir: path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: path_s,
                name,
                ext,
                kind,
                size,
                modified,
                text,
                note,
                name_f: String::new(),
                dir_f: String::new(),
                text_f: String::new(),
            };
            d.prepare();
            docs.push(d);
        }
    }

    // ---------- mail ----------
    tick.phase("E-Mails werden gelesen (nur lesend) …");
    let mut prev_by_file: mail::PrevMails = HashMap::new();
    for m in prev_mails {
        prev_by_file.entry(m.file.as_str()).or_default().push(m);
    }
    let mut mails: Vec<MailEntry> = Vec::new();
    let mut denied = Vec::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    for src in settings.mail_sources.iter().filter(|l| l.enabled) {
        let root = Path::new(&src.path);
        let label = mail::source_label(src);
        if let Err(e) = std::fs::read_dir(root) {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                denied.push(label.clone());
            } else {
                errors.push(format!("Postfach nicht gefunden: {}", src.path));
            }
            continue;
        }
        let mut src_denied = false;
        for entry in WalkDir::new(root).follow_links(false) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    if e.io_error().map(|io| io.kind()) == Some(std::io::ErrorKind::PermissionDenied) {
                        src_denied = true;
                    }
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(kind) = mail::classify(path) else { continue };
            if !seen_files.insert(path.to_path_buf()) {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            let (fsize, fmtime) = (md.len(), mtime_of(&md));
            let file_s = path.to_string_lossy().into_owned();
            if let Some(old) = prev_by_file.get(file_s.as_str()) {
                if old.first().is_some_and(|o| o.file_size == fsize && o.file_mtime == fmtime) {
                    mails.extend(old.iter().map(|m| (*m).clone()));
                    continue;
                }
            }
            let mailbox = mail::mailbox_name(path, root);
            let make = |offset: Option<u64>, p: mail::Parsed| {
                let mut m = MailEntry {
                    file: file_s.clone(),
                    offset,
                    file_size: fsize,
                    file_mtime: fmtime,
                    source: label.clone(),
                    mailbox: mailbox.clone(),
                    from: p.from,
                    to: p.to,
                    subject: p.subject,
                    date: p.date,
                    attachments: p.attachments,
                    body: p.body,
                    head_f: String::new(),
                    body_f: String::new(),
                };
                m.prepare();
                m
            };
            match kind {
                MailFile::Single { emlx } => {
                    if let Ok(raw) = mail::read_single(path, emlx) {
                        if let Some(parsed) = mail::parse_message(&raw) {
                            mails.push(make(None, parsed));
                        }
                    }
                }
                MailFile::Mbox => {
                    let _ = mail::read_mbox(path, |off, raw| {
                        if let Some(parsed) = mail::parse_message(raw) {
                            mails.push(make(Some(off), parsed));
                        }
                        tick.tick(mails.len(), &mailbox);
                        !cancel.load(Ordering::Relaxed)
                    });
                }
            }
            tick.tick(mails.len(), &mailbox);
        }
        if src_denied && !denied.contains(&label) {
            denied.push(label);
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    tick.phase("Index wird gespeichert …");
    Some(IndexFile {
        version: 1,
        finished: chrono::Utc::now().timestamp(),
        docs,
        mails,
        errors,
        mail_denied: denied,
    })
}
