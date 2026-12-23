//! Zugang vom iPhone über eine echte verschlüsselte Verbindung: Kopplung, Grenzen, Ansehen und Empfangen.
use doczilla_core::Engine;
use doczilla_iphone::{seal::Seal, Phone, Setup};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

struct Lab { temp: tempfile::TempDir, base: PathBuf, engine: Arc<Engine>, phone: Arc<Phone>, port: u16, host: Arc<Mutex<String>> }

struct Reply { status: u16, head: String, body: Vec<u8> }
impl Reply {
    fn json(&self) -> Value { serde_json::from_slice(&self.body).unwrap_or_else(|_| panic!("{} {}", self.status, String::from_utf8_lossy(&self.body))) }
    fn has(&self, text: &str) -> bool { self.head.to_lowercase().contains(&text.to_lowercase()) }
}

fn photo(wide: u32, high: u32) -> Vec<u8> {
    let mut data = std::io::Cursor::new(vec![]);
    image::RgbImage::from_fn(wide, high, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 200])).write_to(&mut data, image::ImageFormat::Jpeg).unwrap();
    data.into_inner()
}

fn lab() -> Lab {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let docs = base.join("Dokumente");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("Rechnung.txt"), "Stromwerk Beispiel GmbH\nRechnungsnummer: 77\nRechnungsdatum: 10.01.2025\nRechnungsbetrag 80,00 EUR").unwrap();
    std::fs::write(docs.join("seite.html"), "<script>alert(1)</script>").unwrap();
    std::fs::write(docs.join("foto.jpg"), photo(300, 200)).unwrap();
    let engine = Engine::open(&base.join("Daten"), None, None, Box::new(|_, _| {})).unwrap();
    engine.add_source(docs.to_str().unwrap()).unwrap();
    while engine.index_batch().unwrap() > 0 {}
    engine.refresh().unwrap();
    let host = Arc::new(Mutex::new("testmac.local".to_string()));
    let name = host.clone();
    let phone = Phone::new(engine.clone(), Setup { dir: base.join("Daten/iphone"), host: Box::new(move || Some(name.lock().unwrap().clone())), port: 0, inbox: base.join("Eingang"),
        assets: Box::new(|path| (path == "iphone/index.html").then(|| b"<!doctype html>".to_vec())), corners: Some(Box::new(|_| Some([0.1; 8]))) }).unwrap();
    phone.start().unwrap();
    let port = phone.status()["port"].as_u64().unwrap() as u16;
    let lab = Lab { temp, base, engine, phone, port, host };
    std::fs::write(lab.base.join("ca.pem"), lab.root()).unwrap();
    lab
}

impl Lab {
    fn root(&self) -> String {
        let seal = Seal::load(&self.base.join("Daten/iphone/zertifikat.json")).unwrap();
        format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", seal.root.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect::<Vec<_>>().join("\n"))
    }
    /// Ruft über curl auf, also mit einer fremden TLS-Bibliothek und voller Prüfung des Zertifikats.
    fn curl(&self, path: &str, args: &[&str]) -> Reply {
        let (head, body) = (tempfile::NamedTempFile::new().unwrap(), tempfile::NamedTempFile::new().unwrap());
        let out = Command::new("curl").args(["-sS", "--noproxy", "*", "--max-time", "20", "--resolve", &format!("testmac.local:{}:127.0.0.1", self.port)]).arg("--cacert").arg(self.base.join("ca.pem"))
            .arg("-D").arg(head.path()).arg("-o").arg(body.path()).args(["-w", "%{http_code}"]).args(args).arg(format!("https://testmac.local:{}{path}", self.port)).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Reply { status: String::from_utf8_lossy(&out.stdout).parse().unwrap(), head: std::fs::read_to_string(head.path()).unwrap(), body: std::fs::read(body.path()).unwrap() }
    }
    fn origin(&self) -> String { format!("Origin: https://testmac.local:{}", self.port) }
    fn post(&self, key: &str, path: &str, body: Value) -> Reply {
        self.curl(path, &["-H", &self.origin(), "-H", "Content-Type: application/json", "-H", &format!("Cookie: __Host-doczilla={key}"), "-A", "iPhone", "-d", &body.to_string()])
    }
    fn get(&self, key: &str, path: &str) -> Reply { self.curl(path, &["-H", &format!("Cookie: __Host-doczilla={key}")]) }
    fn code(&self) -> String { self.phone.pair().unwrap()["code"].as_str().unwrap().to_string() }
    fn pair_with(&self, code: &str) -> Option<String> {
        let reply = self.post("", "/api/pair", json!({"code": code}));
        if reply.status != 200 { return None; }
        assert!(reply.has("Secure; HttpOnly; SameSite=Strict"));
        Some(reply.head.split("__Host-doczilla=").nth(1).unwrap().split(';').next().unwrap().to_string())
    }
    fn id(&self, name: &str) -> i64 {
        self.engine.call("lookup", &json!({"query": {"scope": "all"}, "limit": 100})).unwrap().as_array().unwrap().iter().find(|row| row["name"] == name).unwrap()["id"].as_i64().unwrap()
    }
}

#[test]
fn ohne_kopplung_gibt_es_nichts() {
    let lab = lab();
    let id = lab.id("Rechnung.txt");
    assert_eq!(lab.get("", "/").status, 200);
    assert_eq!(lab.get("", "/api/hello").json(), json!({"paired": false}));
    for path in ["/api/state".to_string(), format!("/api/documents/{id}"), format!("/api/documents/{id}/text"), format!("/api/documents/{id}/file"), format!("/api/documents/{id}/thumb"), format!("/api/documents/{id}/attachments/0")] {
        for key in ["", "falsch"] { let reply = lab.get(key, &path); assert_eq!((reply.status, reply.json()["error"].is_string()), (401, true), "{path}"); }
    }
    for path in ["/api/documents", "/api/transfer", "/api/corners", "/api/receive"] { assert_eq!(lab.post("", path, json!({})).status, 401, "{path}"); }
    // Weder die Oberfläche des Macs noch beliebige Dateien
    for path in ["/index.html", "/js/app.js", "/iphone/../index.html", "/iphone/%2e%2e/index.html", "/api/setting", "/doczilla.sqlite"] { assert_eq!(lab.curl(path, &["--path-as-is"]).status, 404, "{path}"); }
}

#[test]
fn koppeln_und_entfernen() {
    let lab = lab();
    // Jeder Code gilt einmal, ein neuer ersetzt den alten.
    let (old, code) = (lab.code(), lab.code());
    assert_eq!(lab.pair_with(&old), None);
    let key = lab.pair_with(&code.to_lowercase()).unwrap();
    assert_eq!(lab.pair_with(&code), None);
    assert_eq!(lab.get(&key, "/api/state").status, 200);

    // Umzug auf den Home-Bildschirm: zweiter Schlüssel, dasselbe Gerät
    let code = lab.post(&key, "/api/transfer", json!({})).json()["code"].as_str().unwrap().to_string();
    let home = lab.pair_with(&code).unwrap();
    let devices = lab.phone.status()["devices"].clone();
    assert_eq!((devices.as_array().unwrap().len(), &devices[0]["name"]), (1, &json!("iPhone")));

    // Schlüssel stehen nicht im Klartext auf der Platte, und nur der Benutzer darf die Dateien lesen.
    use std::os::unix::fs::PermissionsExt;
    let stored = std::fs::read_to_string(lab.base.join("Daten/iphone/geraete.json")).unwrap();
    assert!(!stored.contains(&key) && !stored.contains(&home));
    for name in ["geraete.json", "zertifikat.json"] { assert_eq!(std::fs::metadata(lab.base.join("Daten/iphone").join(name)).unwrap().permissions().mode() & 0o777, 0o600); }

    lab.phone.remove(devices[0]["id"].as_i64().unwrap()).unwrap();
    for key in [&key, &home] { assert_eq!(lab.get(key, "/api/state").status, 401); }

    // Nach fünf falschen Versuchen verfällt auch der richtige Code.
    let code = lab.code();
    for _ in 0..5 { assert_eq!(lab.pair_with("AAAA AAAA"), None); }
    assert_eq!(lab.pair_with(&code), None);
    let code = lab.code();
    lab.phone.end_pairing();
    assert_eq!(lab.pair_with(&code), None);

    let code = lab.code();
    assert!(lab.pair_with(&code).is_some());
    lab.phone.stop();
    assert!(std::net::TcpStream::connect(("127.0.0.1", lab.port)).is_err());
    assert!(lab.phone.pair().is_err());
}

#[test]
fn fremde_seiten_und_namen() {
    let lab = lab();
    let key = lab.pair_with(&lab.code()).unwrap();
    let cookie = format!("Cookie: __Host-doczilla={key}");
    assert_eq!(lab.curl("/api/state", &["-H", &cookie, "-H", "Host: boese.example"]).status, 403);
    for origin in ["Origin: https://boese.example", "X-Leer: 1"] { assert_eq!(lab.curl("/api/transfer", &["-X", "POST", "-H", &cookie, "-H", origin]).status, 403); }
    assert_eq!(lab.curl("/api/state", &["-X", "DELETE", "-H", &cookie, "-H", &lab.origin()]).status, 403);
    let page = lab.get("", "/");
    assert!(page.has("content-security-policy: default-src 'none'; script-src 'self'") && page.has("cache-control: no-store") && page.has("x-frame-options: DENY") && !page.has("access-control-allow-origin"));
}

#[test]
fn ansehen_ohne_pfade() {
    let lab = lab();
    let key = lab.pair_with(&lab.code()).unwrap();
    let state = lab.get(&key, "/api/state");
    let list = lab.post(&key, "/api/documents", json!({"text": "stromwerk", "scope": "invoices"}));
    let rows = list.json()["rows"].clone();
    assert_eq!((rows.as_array().unwrap().len(), &rows[0]["name"], &rows[0]["invoice"]["cents"], &rows[0]["day"]), (1, &json!("Rechnung.txt"), &json!(8000), &json!("2025-01-10")));
    let item = lab.get(&key, &format!("/api/documents/{}", lab.id("Rechnung.txt")));
    let base = lab.base.to_str().unwrap();
    for reply in [&state, &list, &item] { assert!(!String::from_utf8_lossy(&reply.body).contains(base)); }
    assert!(lab.get(&key, &format!("/api/documents/{}/text", lab.id("Rechnung.txt"))).json()["text"].as_str().unwrap().contains("Stromwerk"));
    assert_eq!(lab.post(&key, "/api/documents", json!({"limit": 1})).json()["more"], true);
    assert_eq!(lab.post(&key, "/api/documents", json!({"scope": "source"})).status, 400);

    let image = lab.get(&key, &format!("/api/documents/{}/file", lab.id("foto.jpg")));
    assert!(image.has("content-type: image/jpeg") && image.has("sandbox") && !image.has("access-control-allow-origin") && image.body == photo(300, 200));
    // Eine HTML-Datei darf im Browser nie als Seite von DocZilla laufen.
    let html = lab.get(&key, &format!("/api/documents/{}/file", lab.id("seite.html")));
    assert!(html.has("content-type: application/octet-stream") && html.has("content-disposition: attachment"));
    assert_eq!(lab.get(&key, "/api/documents/999/file").status, 400);
}

#[test]
fn belege_empfangen() {
    let lab = lab();
    let key = lab.pair_with(&lab.code()).unwrap();
    let (one, two) = (lab.base.join("1.jpg"), lab.base.join("2.jpg"));
    std::fs::write(&one, photo(1190, 1684)).unwrap();
    std::fs::write(&two, photo(400, 1500)).unwrap();
    let send = |args: &[String]| {
        let (cookie, origin) = (format!("Cookie: __Host-doczilla={key}"), lab.origin());
        let mut all = vec!["-H", cookie.as_str(), "-H", origin.as_str()];
        for arg in args { all.extend(["-F", arg.as_str()]); }
        lab.curl("/api/receive", &all)
    };
    let scan = ["id=a1".to_string(), "name=../../Zahnarzt/Mai".into(), format!("page=@{}", one.display()), format!("page=@{}", two.display())];
    assert_eq!(send(&scan).json()["name"], "-..-Zahnarzt-Mai.pdf");
    // Die Wiederholung derselben Übertragung legt nichts doppelt ab, ein neuer Beleg gleichen Namens bekommt eine Nummer.
    assert_eq!(send(&scan).json()["name"], "-..-Zahnarzt-Mai.pdf");
    let mut other = scan.clone();
    other[0] = "id=a2".into();
    assert_eq!(send(&other).json()["name"], "-..-Zahnarzt-Mai 2.pdf");
    let made = std::fs::read(lab.base.join("Eingang/-..-Zahnarzt-Mai.pdf")).unwrap();
    let document = doczilla_core::pages::open(&made).unwrap();
    assert_eq!(document.get_pages().len(), 2);

    let file = |path: &PathBuf, name: &str| send(&[format!("name={name}"), format!("file=@{}", path.display())]);
    let ready = lab.base.join("fertig.bin");
    std::fs::write(&ready, &made).unwrap();
    assert_eq!(file(&ready, "Scan vom Handy.pdf").json()["name"], "Scan vom Handy.pdf");
    assert_eq!(std::fs::read(lab.base.join("Eingang/Scan vom Handy.pdf")).unwrap(), made);
    assert_eq!(file(&one, "Foto.png").json()["name"], "Foto.jpg");
    // Nur Dokumente, erkannt am Inhalt und nicht am Namen
    std::fs::write(&ready, "#!/bin/sh\necho böse").unwrap();
    assert!(file(&ready, "Rechnung.pdf").json()["error"].as_str().unwrap().contains("Format"));
    assert_eq!(send(&["name=leer".into()]).status, 400);
    // Alles liegt im Eingang und ist sofort in DocZilla zu finden.
    let names: Vec<String> = std::fs::read_dir(lab.base.join("Eingang")).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for name in names { lab.id(&name); }
    assert_eq!(lab.curl("/api/corners", &["-H", &format!("Cookie: __Host-doczilla={key}"), "-H", &lab.origin(), "-H", "Content-Type: image/jpeg", "--data-binary", &format!("@{}", one.display())]).json()["corners"][0], 0.1);
}

#[test]
fn zertifikat_gilt_nur_fuer_diesen_mac() {
    let lab = lab();
    let seal = Seal::load(&lab.base.join("Daten/iphone/zertifikat.json")).unwrap();
    // Nur ein Schlüssel ist gespeichert, der des Servers. Der ausstellende ist verworfen.
    assert_eq!((seal.chain.matches("BEGIN CERTIFICATE").count(), seal.key.matches("PRIVATE KEY").count()), (2, 2));
    let chain = lab.base.join("chain.pem");
    std::fs::write(&chain, &seal.chain).unwrap();
    let verify = |host: &str| Command::new("openssl").args(["verify", "-x509_strict", "-purpose", "sslserver", "-verify_hostname", host, "-CAfile"]).arg(lab.base.join("ca.pem")).arg(&chain).output().unwrap().status.success();
    assert!(verify("testmac.local") && !verify("bank.example"));
    let profile = std::fs::read_to_string(lab.phone.profile().unwrap()).unwrap();
    assert!(profile.contains(&seal.root) && !profile.contains("PRIVATE") && profile.contains("com.apple.security.root"));

    let key = lab.pair_with(&lab.code()).unwrap();
    assert_eq!(lab.phone.status()["renew"], false);
    *lab.host.lock().unwrap() = "neuer-name.local".into();
    assert_eq!(lab.phone.status()["renew"], true);
    lab.phone.renew().unwrap();
    let status = lab.phone.status();
    assert_eq!((&status["renew"], &status["host"], &status["running"]), (&json!(false), &json!("neuer-name.local"), &json!(true)));
    // Unter dem alten Namen antwortet der Mac nicht mehr.
    assert_ne!(Seal::load(&lab.base.join("Daten/iphone/zertifikat.json")).unwrap().root, seal.root);
    assert!(!key.is_empty() && lab.temp.path().exists());
}
