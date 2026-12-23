//! Eigenes Zertifikat für die Verbindung zum iPhone. Die ausstellende Stelle gilt nur für diesen einen Mac, und ihr
//! Schlüssel wird nach dem Ausstellen verworfen. Niemand kann damit später weitere Zertifikate erzeugen.
use base64::Engine as _;
use doczilla_core::{anyhow, Result};
use rcgen::{BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SanType};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use time::{Duration, OffsetDateTime};

/// Mehr als 825 Tage lehnt iOS ab.
const DAYS: i64 = 820;

#[derive(Clone, Serialize, Deserialize)]
pub struct Seal {
    pub host: String,
    pub addresses: Vec<Ipv4Addr>,
    /// Unix-Sekunden
    pub until: i64,
    /// Zertifikat des Servers und der ausstellenden Stelle
    pub chain: String,
    pub key: String,
    /// Ausstellende Stelle allein, für das Profil auf dem iPhone
    pub root: String,
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("Keine Zufallszahlen: {e}"))?;
    Ok(bytes)
}

/// Schreibt eine Datei, die nur der angemeldete Benutzer lesen kann, und ersetzt die alte in einem Schritt.
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let fresh = path.with_extension("neu");
    let _ = std::fs::remove_file(&fresh);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&fresh)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(std::fs::rename(fresh, path)?)
}

impl Seal {
    pub fn new(host: &str, addresses: &[Ipv4Addr]) -> Result<Seal> {
        let start = OffsetDateTime::now_utc() - Duration::hours(1);
        let end = start + Duration::days(DAYS);
        let name = format!("DocZilla auf {}", host.trim_end_matches(".local"));

        let mut root = CertificateParams::default();
        root.distinguished_name.push(DnType::CommonName, &name);
        root.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::DigitalSignature];
        (root.not_before, root.not_after) = (start, end);
        let mut subtrees = vec![GeneralSubtree::DnsName(host.into())];
        subtrees.extend(addresses.iter().map(|ip| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix(ip.octets(), 32))));
        root.name_constraints = Some(NameConstraints { permitted_subtrees: subtrees, excluded_subtrees: vec![] });
        let root_key = KeyPair::generate()?;
        let root_cert = root.self_signed(&root_key)?;

        let mut leaf = CertificateParams::new(vec![host.to_string()])?;
        leaf.subject_alt_names.extend(addresses.iter().map(|ip| SanType::IpAddress(IpAddr::V4(*ip))));
        leaf.distinguished_name.push(DnType::CommonName, host);
        leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        leaf.use_authority_key_identifier_extension = true;
        (leaf.not_before, leaf.not_after) = (start, end);
        let key = KeyPair::generate()?;
        // Hier endet das Leben des Schlüssels der ausstellenden Stelle.
        let cert = leaf.signed_by(&key, &Issuer::new(root, root_key))?;
        Ok(Seal { host: host.into(), addresses: addresses.to_vec(), until: end.unix_timestamp(), chain: cert.pem() + &root_cert.pem(), key: key.serialize_pem(), root: base64::engine::general_purpose::STANDARD.encode(root_cert.der()) })
    }

    pub fn load(path: &Path) -> Option<Seal> { serde_json::from_slice(&std::fs::read(path).ok()?).ok() }

    pub fn save(&self, path: &Path) -> Result<()> { write_private(path, &serde_json::to_vec(self)?) }

    pub fn expired(&self) -> bool { self.until < OffsetDateTime::now_utc().unix_timestamp() + 86_400 }

    /// Konfigurationsprofil für das iPhone. Es enthält nur das öffentliche Zertifikat.
    pub fn profile(&self) -> Result<String> {
        let uuid = || -> Result<String> {
            let hex: String = random::<16>()?.iter().map(|b| format!("{b:02X}")).collect();
            Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
        };
        let name = self.host.trim_end_matches(".local").replace('&', "&amp;").replace('<', "&lt;");
        Ok(format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>PayloadType</key><string>Configuration</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadIdentifier</key><string>de.doczilla.iphone</string>
<key>PayloadUUID</key><string>{}</string>
<key>PayloadDisplayName</key><string>DocZilla auf {name}</string>
<key>PayloadDescription</key><string>Damit erkennt dein iPhone deinen Mac und verschlüsselt die Verbindung zu DocZilla. Das Zertifikat gilt nur für diesen Mac.</string>
<key>PayloadContent</key><array><dict>
<key>PayloadType</key><string>com.apple.security.root</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadIdentifier</key><string>de.doczilla.iphone.zertifikat</string>
<key>PayloadUUID</key><string>{}</string>
<key>PayloadDisplayName</key><string>DocZilla auf {name}</string>
<key>PayloadCertificateFileName</key><string>doczilla.cer</string>
<key>PayloadContent</key><data>{}</data>
</dict></array>
</dict></plist>
"#, uuid()?, uuid()?, self.root))
    }
}
