//! Gekoppelte Geräte und die kurzlebigen Codes zum Koppeln. Gespeichert werden nur Prüfsummen der Zugangsschlüssel.
use crate::seal::{random, write_private};
use doczilla_core::{bail, now_ms, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const CODE_LIFE: i64 = 10 * 60_000;
const MAX_WRONG: u32 = 5;
/// So lange darf ein Gerät ungenutzt bleiben, bevor es neu gekoppelt werden muss.
const IDLE: i64 = 180 * 86_400_000;
/// Ohne leicht verwechselbare Zeichen
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub added: i64,
    pub seen: i64,
    keys: Vec<String>,
}

struct Code { hash: String, until: i64, wrong: u32, device: Option<i64> }

pub struct Devices {
    path: PathBuf,
    pub list: Vec<Device>,
    codes: Vec<Code>,
    saved: i64,
}

fn hash(text: &str) -> String { Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() }

impl Devices {
    pub fn load(path: PathBuf) -> Devices {
        let list = std::fs::read(&path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        Devices { path, list, codes: vec![], saved: 0 }
    }

    fn save(&mut self) -> Result<()> { self.saved = now_ms(); write_private(&self.path, &serde_json::to_vec(&self.list)?) }

    /// Neuer Code. Für den Mac gilt immer nur der neueste, für ein Gerät (Umzug auf den Home-Bildschirm) einer je Gerät.
    pub fn code(&mut self, device: Option<i64>) -> Result<String> {
        let code: String = random::<8>()?.iter().map(|b| LETTERS[usize::from(b % 32)] as char).collect();
        self.codes.retain(|old| old.device != device && old.until > now_ms());
        self.codes.push(Code { hash: hash(&code), until: now_ms() + CODE_LIFE, wrong: 0, device });
        Ok(code)
    }

    pub fn drop_codes(&mut self) { self.codes.clear(); }

    /// Tauscht einen Code gegen einen Zugangsschlüssel. Jeder Code gilt einmal, und nach fünf Fehlversuchen verfallen alle.
    pub fn pair(&mut self, code: &str, name: &str) -> Result<(String, String)> {
        let plain: String = code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
        self.codes.retain(|code| code.until > now_ms());
        let Some(at) = self.codes.iter().position(|code| code.hash == hash(&plain)) else {
            for code in &mut self.codes { code.wrong += 1; }
            self.codes.retain(|code| code.wrong < MAX_WRONG);
            bail!("Dieser Code gilt nicht oder nicht mehr. Zeige in DocZilla auf dem Mac einen neuen an.");
        };
        let found = self.codes.remove(at);
        let key: String = random::<32>()?.iter().map(|b| format!("{b:02x}")).collect();
        let now = now_ms();
        let name = match found.device {
            Some(id) => {
                let Some(device) = self.list.iter_mut().find(|device| device.id == id) else { bail!("Dieses Gerät ist nicht mehr gekoppelt.") };
                device.keys.push(hash(&key));
                // Safari und das Symbol auf dem Home-Bildschirm, mehr braucht ein Gerät nicht.
                let extra = device.keys.len().saturating_sub(4);
                device.keys.drain(..extra);
                device.seen = now;
                device.name.clone()
            }
            None => {
                let same = self.list.iter().filter(|device| device.name.starts_with(name)).count();
                let name = if same == 0 { name.to_string() } else { format!("{name} {}", same + 1) };
                let id = self.list.iter().map(|device| device.id).max().unwrap_or(0) + 1;
                self.list.push(Device { id: id.max(now), name: name.clone(), added: now, seen: now, keys: vec![hash(&key)] });
                name
            }
        };
        self.save()?;
        Ok((key, name))
    }

    /// Gehört der Schlüssel zu einem gekoppelten Gerät?
    pub fn find(&mut self, key: &str) -> Option<i64> {
        let (hash, now) = (hash(key), now_ms());
        let device = self.list.iter_mut().find(|device| device.keys.contains(&hash) && now - device.seen < IDLE)?;
        device.seen = now;
        let id = device.id;
        if now - self.saved > 3_600_000 { let _ = self.save(); }
        Some(id)
    }

    pub fn remove(&mut self, id: i64) -> Result<Option<String>> {
        let Some(at) = self.list.iter().position(|device| device.id == id) else { return Ok(None) };
        let device = self.list.remove(at);
        self.codes.retain(|code| code.device != Some(id));
        self.save()?;
        Ok(Some(device.name))
    }
}
