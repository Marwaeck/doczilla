//! Preview pictures of documents. Made in the background, read-only:
//! on macOS by the system's Quick Look (the same previews Finder shows),
//! for common image formats directly. Pictures are cached in DocZilla's own
//! folder; the documents themselves are never touched.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions, Vec2};

use crate::model::DocEntry;

const THUMB_PX: u32 = 320;
const MAX_TEXTURES: usize = 260;
const MAX_QUEUE: usize = 120;
const WORKERS: usize = 3;

#[derive(Clone)]
struct Req {
    path: String,
    ext: String,
    size: u64,
    modified: i64,
}

enum Slot {
    Pending,
    Ready(TextureHandle, u64),
    Failed,
}

type Results = Arc<Mutex<Vec<(String, Option<ColorImage>)>>>;

pub struct Thumbs {
    queue: Arc<(Mutex<Vec<Req>>, Condvar)>,
    results: Results,
    slots: HashMap<String, Slot>,
    tick: u64,
}

impl Thumbs {
    pub fn new(cache_dir: PathBuf, ctx: egui::Context) -> Thumbs {
        let _ = std::fs::create_dir_all(&cache_dir);
        let queue: Arc<(Mutex<Vec<Req>>, Condvar)> = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
        let results: Results = Arc::new(Mutex::new(Vec::new()));
        for n in 0..WORKERS {
            let (q, r, c, dir) = (queue.clone(), results.clone(), ctx.clone(), cache_dir.clone());
            std::thread::Builder::new()
                .name(format!("thumbs-{n}"))
                .spawn(move || loop {
                    let req = {
                        let (lock, cv) = &*q;
                        let mut g = lock.lock().unwrap();
                        while g.is_empty() {
                            g = cv.wait(g).unwrap();
                        }
                        g.pop().unwrap()
                    };
                    let img = std::panic::catch_unwind(|| make_thumb(&dir, &req, n)).ok().flatten();
                    r.lock().unwrap().push((req.path, img));
                    c.request_repaint();
                })
                .expect("thumb worker");
        }
        Thumbs {
            queue,
            results,
            slots: HashMap::new(),
            tick: 0,
        }
    }

    /// The preview picture of a document, if it is ready; asks for it otherwise.
    pub fn get(&mut self, d: &DocEntry) -> Option<(TextureId, Vec2)> {
        match self.slots.get_mut(&d.path) {
            Some(Slot::Ready(t, used)) => {
                *used = self.tick;
                return Some((t.id(), t.size_vec2()));
            }
            Some(_) => return None,
            None => {}
        }
        self.slots.insert(d.path.clone(), Slot::Pending);
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap();
        q.push(Req {
            path: d.path.clone(),
            ext: d.ext.clone(),
            size: d.size,
            modified: d.modified,
        });
        // Too many waiting (fast scrolling): forget the oldest, they are asked again when seen.
        while q.len() > MAX_QUEUE {
            let old = q.remove(0);
            self.slots.remove(&old.path);
        }
        cv.notify_one();
        None
    }

    /// Takes finished pictures from the workers and turns them into textures.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.tick += 1;
        let done: Vec<_> = std::mem::take(&mut *self.results.lock().unwrap());
        for (path, img) in done {
            if !matches!(self.slots.get(&path), Some(Slot::Pending)) {
                continue;
            }
            let slot = match img {
                Some(img) => Slot::Ready(
                    ctx.load_texture(format!("thumb:{path}"), img, TextureOptions::LINEAR),
                    self.tick,
                ),
                None => Slot::Failed,
            };
            self.slots.insert(path, slot);
        }
        let ready = self.slots.values().filter(|s| matches!(s, Slot::Ready(..))).count();
        if ready > MAX_TEXTURES {
            let mut used: Vec<(u64, String)> = self
                .slots
                .iter()
                .filter_map(|(k, s)| match s {
                    Slot::Ready(_, u) => Some((*u, k.clone())),
                    _ => None,
                })
                .collect();
            used.sort();
            for (_, k) in used.into_iter().take(ready - MAX_TEXTURES) {
                self.slots.remove(&k);
            }
        }
    }

    /// True while previews are still being made.
    pub fn busy(&self) -> bool {
        self.slots.values().any(|s| matches!(s, Slot::Pending))
    }

    /// Forget everything (after a new index), so changed files get new pictures.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.queue.0.lock().unwrap().clear();
    }
}

fn key(req: &Req) -> String {
    let mut h = DefaultHasher::new();
    req.path.hash(&mut h);
    req.size.hash(&mut h);
    req.modified.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn load_png(p: &Path) -> Option<ColorImage> {
    let img = image::open(p).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()))
}

fn make_thumb(dir: &Path, req: &Req, worker: usize) -> Option<ColorImage> {
    let k = key(req);
    let png = dir.join(format!("{k}.png"));
    let none = dir.join(format!("{k}.none"));
    if png.exists() {
        return load_png(&png).filter(|i| is_image_ext(&req.ext) || !mostly_dark(i));
    }
    if none.exists() {
        return None;
    }
    let made = direct_image(req, &png) || quicklook(req, &png, dir, worker);
    let img = if made { load_png(&png) } else { None };
    // Quick Look draws plain text files as dark tiles in dark mode; DocZilla's own
    // text page looks better there, so such pictures are not used.
    let img = img.filter(|i| is_image_ext(&req.ext) || !mostly_dark(i));
    if img.is_some() {
        img
    } else {
        let _ = std::fs::remove_file(&png);
        let _ = std::fs::write(&none, b"");
        None
    }
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "heif"
    )
}

fn mostly_dark(img: &ColorImage) -> bool {
    let px = &img.pixels;
    if px.is_empty() {
        return true;
    }
    let step = (px.len() / 4000).max(1);
    let (mut sum, mut n) = (0u64, 0u64);
    for c in px.iter().step_by(step) {
        if c.a() < 20 {
            continue;
        }
        sum += (c.r() as u64 * 3 + c.g() as u64 * 6 + c.b() as u64) / 10;
        n += 1;
    }
    n > 0 && sum / n < 70
}

/// Plain text formats get DocZilla's own text page instead of a Quick Look picture.
fn text_like(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "log" | "json" | "yaml" | "yml" | "ini" | "rst" | "org" | "nfo"
            | "tex" | "rtf" | "xml" | "tsv"
    )
}

/// Common picture formats are scaled down directly.
fn direct_image(req: &Req, out: &Path) -> bool {
    if !matches!(
        req.ext.as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff"
    ) || req.size > 80 * 1024 * 1024
    {
        return false;
    }
    match image::open(&req.path) {
        Ok(img) => img.thumbnail(THUMB_PX, THUMB_PX).to_rgba8().save(out).is_ok(),
        Err(_) => false,
    }
}

/// macOS Quick Look makes previews of PDFs, Office, iWork and most other files.
#[cfg(target_os = "macos")]
fn quicklook(req: &Req, out: &Path, dir: &Path, worker: usize) -> bool {
    use std::process::{Command, Stdio};
    if text_like(&req.ext) {
        return false;
    }
    let tmp = dir.join(format!("tmp-{worker}"));
    let _ = std::fs::remove_dir_all(&tmp);
    if std::fs::create_dir_all(&tmp).is_err() {
        return false;
    }
    let child = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", &THUMB_PX.to_string(), "-o"])
        .arg(&tmp)
        .arg(&req.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let produced = std::fs::read_dir(&tmp)
        .ok()
        .and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png")));
    let ok = match produced {
        Some(p) => std::fs::rename(&p, out).is_ok() || std::fs::copy(&p, out).is_ok(),
        None => false,
    };
    let _ = std::fs::remove_dir_all(&tmp);
    ok
}

#[cfg(not(target_os = "macos"))]
fn quicklook(_req: &Req, _out: &Path, _dir: &Path, _worker: usize) -> bool {
    let _ = text_like;
    false
}
