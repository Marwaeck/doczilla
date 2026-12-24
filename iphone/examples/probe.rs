use doczilla_core::Engine;
use doczilla_iphone::{Phone, Setup};
use serde_json::json;
use std::io::BufRead;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let engine = Engine::open(&dir, None, None, Box::new(|e, v| if e == "error" { eprintln!("{v}") })).unwrap();
    engine.start();
    let phone = Phone::new(engine, Setup { dir: dir.join("iphone"), host: Box::new(|| Some("testmac.local".into())), port: std::env::args().nth(2).unwrap().parse().unwrap(), inbox: dir.with_file_name(format!("{}-Eingang", dir.file_name().unwrap().to_str().unwrap())),
        assets: Box::new(|p| std::fs::read(format!("{}/../ui/{p}", env!("CARGO_MANIFEST_DIR"))).ok()), corners: None }).unwrap();
    phone.start().unwrap();
    println!("bereit");
    for line in std::io::stdin().lock().lines() { match line.unwrap().as_str() { "code" => println!("{}", phone.pair().unwrap()["code"].as_str().unwrap()), "aus" => { phone.stop(); println!("aus") } "an" => { phone.start().unwrap(); println!("an") } "geraete" => println!("{}", json!(phone.status()["devices"])), _ => {} } }
}
