//! Zugang vom iPhone im eigenen Netz: Dokumente ansehen und Belege schicken. Anfangs ausgeschaltet.
//!
//! Was ein Gerät darf, steht vollständig in `routes`: suchen, ansehen, neue Belege ablegen. Ändern, verschieben oder
//! löschen kann es nichts, und Pfade auf dem Mac erfährt es nicht. Ohne Kopplung gibt es nur die leere Oberfläche.
pub mod devices;
pub mod files;
pub mod seal;

use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Multipart, Path as Part, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use devices::Devices;
use doczilla_core::{anyhow::{self, anyhow}, bail, kind, pages, Engine, Result};
use seal::Seal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PORT: u16 = 47820;
/// Reicht für lange Scans. Größeres kommt besser über den Finder.
const MAX_UPLOAD: usize = 300_000_000;
const COOKIE: &str = "__Host-doczilla";

/// Dateien der Oberfläche, geliefert von der App
pub type Assets = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;
/// Findet die vier Ecken eines Blattes auf einem Foto (Vision auf dem Mac)
pub type Corners = Box<dyn Fn(&[u8]) -> Option<[f64; 8]> + Send + Sync>;

pub struct Setup {
    /// Eigener Ordner für Zertifikat und Geräte
    pub dir: PathBuf,
    /// Name des Macs im Netz, zum Beispiel macbook.local
    pub host: Box<dyn Fn() -> Option<String> + Send + Sync>,
    pub port: u16,
    /// Eingang, solange kein anderer gewählt ist
    pub inbox: PathBuf,
    pub assets: Assets,
    pub corners: Option<Corners>,
}

struct Running { runtime: tokio::runtime::Runtime, handle: axum_server::Handle<SocketAddr>, port: u16 }

pub struct Phone {
    engine: Arc<Engine>,
    setup: Setup,
    seal: Mutex<Option<Seal>>,
    devices: Mutex<Devices>,
    running: Mutex<Option<Running>>,
    /// Kennungen der letzten Belege, damit eine wiederholte Übertragung nichts doppelt ablegt
    received: Mutex<VecDeque<(String, String)>>,
    receiving: Mutex<()>,
}

/// Adressen, unter denen der Mac im eigenen Netz oder über ein VPN erreichbar ist
fn addresses() -> Vec<Ipv4Addr> {
    let mut list: Vec<Ipv4Addr> = if_addrs::get_if_addrs().unwrap_or_default().into_iter()
        .filter_map(|face| match face.ip() { IpAddr::V4(ip) if is_home(ip) && !ip.is_loopback() && !ip.is_link_local() => Some(ip), _ => None }).collect();
    list.sort();
    list.dedup();
    list
}

/// Private Netze, dazu 100.64/10 für VPNs wie Tailscale
fn is_home(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
}

impl Phone {
    pub fn new(engine: Arc<Engine>, setup: Setup) -> Result<Arc<Phone>> {
        std::fs::create_dir_all(&setup.dir)?;
        // ring baut ohne weitere Werkzeuge. Der Verzicht auf Verfahren gegen Quantenrechner ist im Heimnetz vertretbar.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let (seal, devices) = (Seal::load(&setup.dir.join("zertifikat.json")), Devices::load(setup.dir.join("geraete.json")));
        Ok(Arc::new(Phone { engine, setup, seal: Mutex::new(seal), devices: Mutex::new(devices), running: Mutex::default(), received: Mutex::default(), receiving: Mutex::default() }))
    }

    pub fn inbox(&self) -> PathBuf {
        self.engine.setting("iphone_inbox").and_then(|path| path.as_str().map(PathBuf::from)).unwrap_or_else(|| self.setup.inbox.clone())
    }

    fn host(&self) -> Result<String> {
        let host = (self.setup.host)().ok_or_else(|| anyhow!("Der Name dieses Macs im Netzwerk ist nicht bekannt."))?.to_lowercase();
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
        if host.is_empty() || !host.chars().all(plain) { bail!("Der Name dieses Macs im Netzwerk ist ungültig: {host}"); }
        Ok(host)
    }

    pub fn is_running(&self) -> bool { self.running.lock().unwrap().is_some() }

    /// Startet den Zugang. Beim ersten Mal entsteht das Zertifikat.
    pub fn start(self: &Arc<Self>) -> Result<()> {
        let mut running = self.running.lock().unwrap();
        if running.is_some() { return Ok(()); }
        let seal = {
            let mut seal = self.seal.lock().unwrap();
            if seal.is_none() {
                let fresh = Seal::new(&self.host()?, &addresses())?;
                fresh.save(&self.setup.dir.join("zertifikat.json"))?;
                *seal = Some(fresh);
            }
            seal.clone().unwrap()
        };
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, self.setup.port)).map_err(|e| anyhow!("Der Zugang fürs iPhone lässt sich nicht öffnen (Port {}): {e}", self.setup.port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("iphone").enable_all().build()?;
        let handle = axum_server::Handle::new();
        let server = {
            let _inside = runtime.enter();
            let config = runtime.block_on(axum_server::tls_rustls::RustlsConfig::from_pem(seal.chain.into_bytes(), seal.key.into_bytes()))?;
            axum_server::from_tcp_rustls(listener, config)?.handle(handle.clone())
        };
        let app = routes(self.clone(), &seal.host, &seal.addresses, port);
        runtime.spawn(async move { let _ = server.serve(app.into_make_service_with_connect_info::<SocketAddr>()).await; });
        *running = Some(Running { runtime, handle, port });
        Ok(())
    }

    /// Schließt den Zugang und trennt offene Verbindungen.
    pub fn stop(&self) {
        self.devices.lock().unwrap().drop_codes();
        let running = self.running.lock().unwrap().take();
        if let Some(running) = running {
            running.handle.shutdown();
            running.runtime.shutdown_timeout(Duration::from_secs(2));
        }
    }

    pub fn status(&self) -> Value {
        let seal = self.seal.lock().unwrap().clone();
        let host = self.host().ok();
        let port = self.running.lock().unwrap().as_ref().map(|running| running.port);
        json!({"running": port.is_some(), "host": seal.as_ref().map(|seal| seal.host.clone()).or(host.clone()), "port": port, "inbox": self.inbox(),
            "until": seal.as_ref().map(|seal| seal.until * 1000),
            // Neuer Name oder abgelaufen: Das iPhone vertraut dem alten Zertifikat dann nicht mehr.
            "renew": seal.as_ref().is_some_and(|seal| seal.expired() || host.is_some_and(|host| host != seal.host)),
            "devices": self.devices.lock().unwrap().list.iter().map(|device| json!({"id": device.id, "name": device.name, "added": device.added, "seen": device.seen})).collect::<Vec<_>>()})
    }

    /// Neuer Code samt QR-Code. Der Code steht hinter dem #, der Browser schickt ihn also nicht mit der Adresse.
    pub fn pair(&self) -> Result<Value> {
        let port = self.running.lock().unwrap().as_ref().map(|running| running.port);
        let host = self.seal.lock().unwrap().as_ref().map(|seal| seal.host.clone());
        let (Some(host), Some(port)) = (host, port) else { bail!("Schalte den Zugang zuerst ein.") };
        let code = self.devices.lock().unwrap().code(None)?;
        let url = format!("https://{host}:{port}/");
        let qr = qrcode::QrCode::new(format!("{url}#{code}")).map_err(|e| anyhow!("Der QR-Code lässt sich nicht zeichnen: {e:?}"))?;
        let dots: Vec<bool> = qr.to_colors().into_iter().map(|color| color == qrcode::Color::Dark).collect();
        Ok(json!({"url": url, "code": format!("{} {}", &code[..4], &code[4..]), "width": qr.width(), "dots": dots}))
    }

    pub fn end_pairing(&self) { self.devices.lock().unwrap().drop_codes(); }

    pub fn remove(&self, id: i64) -> Result<()> {
        if let Some(name) = self.devices.lock().unwrap().remove(id)? { self.engine.note(&format!("Gerät entfernt: {name}")); }
        Ok(())
    }

    /// Stellt ein neues Zertifikat aus. Alle Geräte müssen danach neu eingerichtet werden.
    pub fn renew(self: &Arc<Self>) -> Result<()> {
        let fresh = Seal::new(&self.host()?, &addresses())?;
        let was = self.is_running();
        self.stop();
        fresh.save(&self.setup.dir.join("zertifikat.json"))?;
        *self.seal.lock().unwrap() = Some(fresh);
        if was { self.start()?; }
        Ok(())
    }

    /// Schreibt das Profil fürs iPhone und liefert seinen Ort.
    pub fn profile(&self) -> Result<PathBuf> {
        let seal = self.seal.lock().unwrap().clone().ok_or_else(|| anyhow!("Schalte den Zugang zuerst ein."))?;
        let path = self.setup.dir.join("DocZilla.mobileconfig");
        std::fs::write(&path, seal.profile()?)?;
        Ok(path)
    }
}

struct Fail(StatusCode, String);
type Answer<T> = std::result::Result<T, Fail>;

impl IntoResponse for Fail {
    fn into_response(self) -> Response { (self.0, Json(json!({"error": self.1}))).into_response() }
}

impl From<anyhow::Error> for Fail {
    fn from(error: anyhow::Error) -> Fail { Fail(StatusCode::BAD_REQUEST, format!("{error:#}")) }
}

type App = State<Arc<Phone>>;

/// Führt Arbeit mit Datenbank und Dateien außerhalb der Netzwerk-Threads aus.
async fn work<T: Send + 'static>(phone: &Arc<Phone>, job: impl FnOnce(&Phone) -> Result<T> + Send + 'static) -> Answer<T> {
    let phone = phone.clone();
    tokio::task::spawn_blocking(move || job(&phone)).await.map_err(|_| Fail(StatusCode::INTERNAL_SERVER_ERROR, "Auf dem Mac ist etwas schiefgegangen.".into()))?.map_err(Fail::from)
}

struct Guard { phone: Arc<Phone>, hosts: Vec<String> }

fn routes(phone: Arc<Phone>, host: &str, addresses: &[Ipv4Addr], port: u16) -> Router {
    let hosts = std::iter::once(host.to_string()).chain(addresses.iter().map(ToString::to_string)).map(|name| format!("{name}:{port}")).collect();
    let paired = Router::new()
        .route("/api/state", get(state))
        .route("/api/documents", post(documents))
        .route("/api/documents/{id}", get(document))
        .route("/api/documents/{id}/text", get(text))
        .route("/api/documents/{id}/{what}", get(content))
        .route("/api/documents/{id}/attachments/{index}", get(attachment))
        .route("/api/transfer", post(transfer))
        .route("/api/corners", post(corners).layer(DefaultBodyLimit::max(20_000_000)))
        .route("/api/receive", post(receive).layer(DefaultBodyLimit::max(MAX_UPLOAD)))
        .layer(from_fn_with_state(phone.clone(), only_paired));
    let guard = Arc::new(Guard { phone: phone.clone(), hosts });
    Router::new()
        .route("/api/hello", get(hello))
        .route("/api/pair", post(pair).layer(DefaultBodyLimit::max(1_000)))
        .merge(paired)
        .fallback(asset)
        .layer(from_fn_with_state(guard, guarded))
        .with_state(phone)
}

fn allowed(hosts: &[String], peer: IpAddr, method: &Method, uri: &Uri, headers: &HeaderMap) -> bool {
    let home = match peer { IpAddr::V4(ip) => is_home(ip), IpAddr::V6(_) => false };
    let text = |name| headers.get(name).and_then(|value: &HeaderValue| value.to_str().ok());
    // HTTP/2 nennt den Namen in der Adresse, HTTP/1.1 in einer eigenen Zeile. Stehen beide da, müssen sie gleich sein.
    let (line, address) = (text(header::HOST), uri.authority().map(|name| name.as_str()));
    if line.is_some() && address.is_some() && line != address { return false; }
    let host = address.or(line).unwrap_or_default().to_lowercase();
    // Ein fremder Name deutet auf eine Webseite hin, die den Browser hierher umlenkt.
    let same = method == Method::GET || (method == Method::POST && text(header::ORIGIN).is_some_and(|origin| origin.eq_ignore_ascii_case(&format!("https://{host}"))));
    home && hosts.contains(&host) && same
}

/// Gilt für jede Anfrage: nur aus dem eigenen Netz, nur unter dem eigenen Namen, nichts zwischenspeichern.
async fn guarded(State(guard): State<Arc<Guard>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request, next: Next) -> Response {
    let mut response = if guard.phone.is_running() && allowed(&guard.hosts, peer.ip(), request.method(), request.uri(), request.headers()) { next.run(request).await } else { StatusCode::FORBIDDEN.into_response() };
    let headers = response.headers_mut();
    for (name, value) in [
        ("cache-control", "no-store"), ("x-content-type-options", "nosniff"), ("referrer-policy", "no-referrer"), ("x-frame-options", "DENY"),
        ("cross-origin-resource-policy", "same-origin"), ("cross-origin-opener-policy", "same-origin"), ("permissions-policy", "camera=(self), microphone=(), geolocation=()"),
        ("strict-transport-security", "max-age=31536000"),
    ] { headers.insert(name, HeaderValue::from_static(value)); }
    headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self' data: blob:; connect-src 'self' blob:; worker-src 'self' blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"));
    response
}

#[derive(Clone, Copy)]
struct DeviceId(i64);

fn cookie(headers: &HeaderMap) -> Option<&str> {
    headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok()).flat_map(|line| line.split(';')).find_map(|part| part.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

fn device(phone: &Phone, headers: &HeaderMap) -> Option<i64> { phone.devices.lock().unwrap().find(cookie(headers)?) }

async fn only_paired(State(phone): App, mut request: Request, next: Next) -> Response {
    match device(&phone, request.headers()) {
        Some(id) => { request.extensions_mut().insert(DeviceId(id)); next.run(request).await }
        None => Fail(StatusCode::UNAUTHORIZED, "Dieses Gerät ist nicht gekoppelt.".into()).into_response(),
    }
}

async fn hello(State(phone): App, headers: HeaderMap) -> Json<Value> { Json(json!({"paired": device(&phone, &headers).is_some()})) }

#[derive(Deserialize)]
struct Pairing { code: String }

async fn pair(State(phone): App, headers: HeaderMap, Json(ask): Json<Pairing>) -> Answer<Response> {
    let agent = headers.get(header::USER_AGENT).and_then(|value| value.to_str().ok()).unwrap_or_default();
    // Ein iPad nennt sich in Safari oft „Macintosh“.
    let name = if agent.contains("iPhone") { "iPhone" } else if agent.contains("iPad") || agent.contains("Macintosh") { "iPad" } else { "Gerät" };
    let (key, name) = work(&phone, move |phone| {
        let done = phone.devices.lock().unwrap().pair(&ask.code, name);
        phone.engine.note(&match &done { Ok((_, name)) => format!("Gerät gekoppelt: {name}"), Err(_) => "Kopplung mit falschem Code abgelehnt".into() });
        phone.engine.tell("iphone");
        done
    }).await?;
    let set = format!("{COOKIE}={key}; Path=/; Max-Age=34560000; Secure; HttpOnly; SameSite=Strict");
    Ok(([(header::SET_COOKIE, set)], Json(json!({"name": name}))).into_response())
}

/// Einmaliger Code für dasselbe Gerät: Das Symbol auf dem Home-Bildschirm teilt sich keine Anmeldung mit Safari.
async fn transfer(State(phone): App, Extension(DeviceId(id)): Extension<DeviceId>) -> Answer<Json<Value>> {
    Ok(Json(json!({"code": phone.devices.lock().unwrap().code(Some(id))?})))
}

fn pick(value: &Value, names: &[&str]) -> Value { names.iter().map(|name| (name.to_string(), value[*name].clone())).collect::<serde_json::Map<_, _>>().into() }

/// Nur diese Angaben verlassen den Mac. Pfade gehören nicht dazu.
const ROW: &[&str] = &["id", "name", "ext", "kind", "size", "modified", "category", "tags", "favorite", "due", "due_done", "missing", "cloud", "invoice", "sender", "day", "fields", "attachment_count", "snippet"];

async fn state(State(phone): App) -> Answer<Json<Value>> {
    let state = work(&phone, |phone| phone.engine.call("state", &json!({}))).await?;
    Ok(Json(json!({
        "categories": state["categories"], "tags": state["tags"], "fields": state["fields"],
        "counts": pick(&state["counts"], &["all", "invoices", "due", "favorites", "mail"]),
        "busy": state["status"]["ocr_left"].as_i64().unwrap_or(0) + state["status"]["index_left"].as_i64().unwrap_or(0),
    })))
}

#[derive(Deserialize)]
#[serde(default)]
struct Ask { text: String, scope: String, category: Option<i64>, tag: Option<i64>, limit: usize }
impl Default for Ask { fn default() -> Self { Ask { text: String::new(), scope: "all".into(), category: None, tag: None, limit: 60 } } }

async fn documents(State(phone): App, Json(ask): Json<Ask>) -> Answer<Json<Value>> {
    if !["all", "invoices", "due", "favorites", "recent", "mail"].contains(&ask.scope.as_str()) { return Err(Fail(StatusCode::BAD_REQUEST, "Unbekannter Bereich".into())); }
    let limit = ask.limit.clamp(1, 1000);
    // Fristen stehen nach Fälligkeit, Suchtreffer und alles andere nach Dokumentdatum.
    let (sort, desc) = if ask.scope == "due" { ("due", false) } else { ("day", true) };
    let query = json!({"scope": ask.scope, "text": ask.text, "categories": ask.category.iter().collect::<Vec<_>>(), "tags": ask.tag.iter().collect::<Vec<_>>(), "sort": sort, "desc": desc});
    let rows = work(&phone, move |phone| phone.engine.call("lookup", &json!({"query": query, "limit": limit + 1}))).await?;
    let rows = rows.as_array().cloned().unwrap_or_default();
    Ok(Json(json!({"more": rows.len() > limit, "rows": rows.iter().take(limit).map(|row| pick(row, ROW)).collect::<Vec<_>>()})))
}

async fn document(State(phone): App, Part(id): Part<i64>) -> Answer<Json<Value>> {
    let item = work(&phone, move |phone| phone.engine.call("item", &json!({"id": id}))).await?;
    let mut value = pick(&item, ROW);
    value["note"] = item["note"].clone();
    value["attachments"] = item["attachments"].clone();
    value["linked"] = item["linked"].as_array().map(|list| list.iter().map(|other| pick(other, &["id", "name", "kind", "day"])).collect::<Vec<_>>()).into();
    Ok(Json(value))
}

async fn text(State(phone): App, Part(id): Part<i64>) -> Answer<Json<Value>> {
    let text = work(&phone, move |phone| phone.engine.text_of(id)).await?;
    Ok(Json(json!({"text": text.chars().take(200_000).collect::<String>()})))
}

/// Was der Browser gefahrlos selbst anzeigt. Alles andere, auch SVG und HTML, kommt nur als Download.
fn harmless(mime: &str) -> bool { mime == "application/pdf" || (mime.starts_with("image/") && mime != "image/svg+xml") || mime.starts_with("video/") || mime.starts_with("audio/") }

async fn content(State(phone): App, Part((id, what)): Part<(i64, String)>, Query(ask): Query<Size>, headers: HeaderMap) -> Answer<Response> {
    let path = match what.as_str() { "file" => format!("/file/{id}"), "thumb" => format!("/thumb/{id}/{}", ask.size.unwrap_or(160)), _ => return Err(Fail(StatusCode::NOT_FOUND, "Das gibt es nicht.".into())) };
    deliver(&phone, path, id, headers).await
}

#[derive(Deserialize)]
struct Size { size: Option<u32> }

async fn attachment(State(phone): App, Part((id, index)): Part<(i64, usize)>, headers: HeaderMap) -> Answer<Response> { deliver(&phone, format!("/attachment/{id}/{index}"), id, headers).await }

async fn deliver(phone: &Arc<Phone>, path: String, id: i64, headers: HeaderMap) -> Answer<Response> {
    let response = work(phone, move |phone| {
        let item = phone.engine.call("item", &json!({"id": id}))?;
        if item["cloud"] == true { bail!("Diese Datei liegt nur in iCloud. Öffne sie einmal auf dem Mac."); }
        if item["missing"] == true { bail!("Diese Datei fehlt an ihrem Speicherort."); }
        let mut request = http::Request::get(path);
        if let Some(range) = headers.get(header::RANGE) { request = request.header(header::RANGE, range); }
        Ok(files::serve(Some(&phone.engine), &request.body(Vec::new())?))
    }).await?;
    let (mut parts, body) = response.into_parts();
    parts.headers.remove(header::ACCESS_CONTROL_ALLOW_ORIGIN);
    let mime = parts.headers.get(header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
    if !harmless(&mime) {
        parts.headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        parts.headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    }
    parts.headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    Ok(Response::from_parts(parts, Body::from(body)))
}

async fn corners(State(phone): App, body: axum::body::Bytes) -> Answer<Json<Value>> {
    let found = work(&phone, move |phone| Ok(phone.setup.corners.as_ref().filter(|_| body.starts_with(&[0xff, 0xd8, 0xff])).and_then(|find| find(&body)))).await?;
    Ok(Json(json!({"corners": found})))
}

/// Nimmt einen Beleg an: mehrere Bilder „page“ werden ein PDF, eine Datei „file“ kommt unverändert in den Eingang.
async fn receive(State(phone): App, mut form: Multipart) -> Answer<Json<Value>> {
    let (mut id, mut name, mut pages, mut file) = (String::new(), String::new(), Vec::new(), None);
    let broken = |_| Fail(StatusCode::BAD_REQUEST, "Die Übertragung ist unvollständig oder zu groß.".to_string());
    while let Some(field) = form.next_field().await.map_err(broken)? {
        match field.name().unwrap_or_default().to_string().as_str() {
            "id" => id = field.text().await.map_err(broken)?.chars().take(80).collect(),
            "name" => name = field.text().await.map_err(broken)?,
            "page" => pages.push(field.bytes().await.map_err(broken)?.to_vec()),
            "file" => file = Some(field.bytes().await.map_err(broken)?.to_vec()),
            _ => {}
        }
    }
    let saved = work(&phone, move |phone| {
        // Nacheinander: Kommt derselbe Beleg zweimal, wartet der zweite und findet den ersten vor.
        let _only_one = phone.receiving.lock().unwrap_or_else(|broken| broken.into_inner());
        let done = |id: &str| phone.received.lock().unwrap().iter().find(|(old, _)| old == id).map(|(_, name)| name.clone());
        if let Some(name) = Some(&id).filter(|id| !id.is_empty()).and_then(|id| done(id)) { return Ok(name); }
        let data = match file { Some(data) if pages.is_empty() => data, None if !pages.is_empty() => pages::from_photos(&pages)?, _ => bail!("Es fehlt ein Beleg.") };
        let path = phone.engine.receive(&phone.inbox(), &name, &data)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut received = phone.received.lock().unwrap();
        received.push_back((id, name.clone()));
        if received.len() > 200 { received.pop_front(); }
        Ok(name)
    }).await?;
    Ok(Json(json!({"name": saved})))
}

/// Die Oberfläche selbst. Sie enthält keine Daten und ist deshalb ohne Kopplung lesbar.
async fn asset(State(phone): App, request: Request) -> Response {
    let path = request.uri().path();
    let file = match path {
        "/" => "iphone/index.html",
        "/sw.js" => "iphone/sw.js",
        "/js/dom.js" | "/vendor/codicon.css" | "/vendor/codicon.ttf" => &path[1..],
        _ if (path.starts_with("/iphone/") || path.starts_with("/vendor/pdfjs/")) && !path.contains("..") && !path.contains('%') => &path[1..],
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mime = match kind::ext_of(file).as_str() {
        "html" => "text/html; charset=utf-8", "js" | "mjs" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8",
        "ttf" => "font/ttf", "wasm" => "application/wasm", "png" => "image/png", "svg" => "image/svg+xml", _ => "application/octet-stream",
    };
    match (phone.setup.assets)(file) { Some(data) if request.method() == Method::GET => ([(header::CONTENT_TYPE, mime)], data).into_response(), _ => StatusCode::NOT_FOUND.into_response() }
}
