//! Steuerexport: kopiert die Belege eines Jahres mit einer Übersichtstabelle in ein ZIP. Originale werden nur gelesen.
use super::filing::year_of;
use super::*;
use std::io::{Read, Write};
use unicode_normalization::UnicodeNormalization;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

/// Jahr eines Belegs und woher es stammt: eigene Angabe, Dateiname, Rechnungsdatum, dann das Datum des Dokuments oder der Datei.
fn receipt_year(item: &Item) -> (i32, &'static str) {
    let latest = year_of(now_ms()) + 1;
    let named = item.file.name.split(|c: char| !c.is_ascii_digit()).filter_map(|digits| match digits.len() {
        4 => digits.parse().ok(),
        8 => digits[..4].parse().ok().filter(|year| (2000..=latest).contains(year)).or_else(|| digits[4..].parse().ok()), // 20261031 oder 31102026
        _ => None,
    }).find(|year: &i32| (2000..=latest).contains(year));
    let known = || item.file.day.get(..4)?.parse().ok();
    if let Some(year) = known().filter(|_| item.file.day_from == "manual") { return (year, "text"); }
    let billed = || item.file.invoice.as_ref()?.date.as_ref()?.get(..4)?.parse().ok();
    match named { Some(year) => (year, "name"), None => match billed() {
        Some(year) => (year, "invoice"),
        None => (known().unwrap_or_else(|| year_of(item.file.modified)), if ["mail", "file"].contains(&item.file.day_from) { "file" } else { "text" }),
    } }
}

/// Name für das ZIP, der auf jedem System gültig ist. macOS zerlegt Umlaute oft in zwei Zeichen, andere Systeme zeigen das falsch an.
fn safe(name: &str) -> String {
    let text: String = name.nfc().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
    let text = text.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    let ext = kind::ext_of(text);
    if text.chars().count() <= 120 { return if text.is_empty() { "Ohne Namen".into() } else { text.into() }; }
    let short: String = text.chars().take(110).collect();
    if ext.is_empty() { short } else { format!("{short}.{ext}") }
}

/// Zelle für die Tabelle. Führende Rechenzeichen könnten in Excel als Formel laufen, zum Beispiel aus einem Mail-Betreff.
pub(super) fn cell(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

pub(super) fn day(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string()).unwrap_or_default()
}

struct Archive { zip: ZipWriter<std::fs::File>, taken: HashSet<String>, root: String }

impl Archive {
    fn free(&mut self, folder: &str, name: &str) -> String {
        let ext = kind::ext_of(name);
        let stem = if ext.is_empty() { name } else { &name[..name.len() - ext.len() - 1] };
        let ending = &name[stem.len()..];
        let mut wanted = format!("{folder}/{name}");
        let mut n = 2;
        // Finder und Windows unterscheiden Groß- und Kleinschreibung nicht.
        while !self.taken.insert(fold(&wanted)) { wanted = format!("{folder}/{stem} ({n}){ending}"); n += 1; }
        wanted
    }

    fn add(&mut self, inside: &str, source: &mut dyn Read) -> Result<()> {
        self.zip.start_file(format!("{}/{inside}", self.root), SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true))?;
        if let Err(error) = std::io::copy(source, &mut self.zip) { self.zip.abort_file()?; return Err(error.into()); }
        Ok(())
    }

    /// Dokumente wie .pages können Ordner sein.
    fn add_path(&mut self, inside: &str, path: &Path) -> Result<()> {
        if !path.is_dir() { return self.add(inside, &mut std::fs::File::open(path)?); }
        for entry in walkdir::WalkDir::new(path) {
            let entry = entry?;
            if entry.file_type().is_file() {
                let part = entry.path().strip_prefix(path)?.to_string_lossy().into_owned();
                self.add(&format!("{inside}/{part}"), &mut std::fs::File::open(entry.path())?)?;
            }
        }
        Ok(())
    }
}

impl Engine {
    /// Welche Belege kämen in den Export? Ändert nichts.
    pub(super) fn tax_plan(&self, year: Option<i32>, categories: Vec<i64>, tags: Vec<i64>, invoices: bool) -> Result<Value> {
        let shot = self.shot();
        let chosen: Vec<(&Item, i32, &str)> = shot.items.iter()
            .filter(|i| (invoices && i.file.invoice.is_some()) || i.category.is_some_and(|c| categories.contains(&c)) || i.tags.iter().any(|t| tags.contains(t)))
            .map(|item| { let (year, from) = receipt_year(item); (item, year, from) }).collect();
        let mut years: BTreeMap<i32, usize> = BTreeMap::new();
        for (_, year, _) in &chosen { *years.entry(*year).or_default() += 1; }
        let mut files: Vec<_> = chosen.iter().filter(|(_, of, _)| Some(*of) == year).collect();
        files.sort_by(|a, b| receipt_day(a.0).cmp(&receipt_day(b.0)).then_with(|| a.0.file.path.cmp(&b.0.file.path)));
        // Dieselbe Rechnung liegt oft als E-Mail und als gesicherte Datei vor. Die Datei zählt, die Mail ist abgewählt.
        let mut seen: HashMap<(String, i64), (i64, bool)> = HashMap::new();
        let mut twins: HashMap<i64, String> = HashMap::new();
        for (item, ..) in &files {
            let Some((number, cents)) = item.file.invoice.as_ref().and_then(|bill| Some((fold(bill.number.as_ref()?), bill.cents?))) else { continue };
            let mail = item.file.kind == "mail";
            match seen.get(&(number.clone(), cents)).copied() {
                Some((first, true)) if !mail => { twins.insert(first, item.file.name.clone()); seen.insert((number, cents), (item.file.id, false)); }
                Some((first, _)) => { twins.insert(item.file.id, shot.get(first)?.file.name.clone()); }
                None => { seen.insert((number, cents), (item.file.id, mail)); }
            }
        }
        Ok(json!({"years": years.iter().rev().map(|(year, n)| json!({"year": year, "count": n})).collect::<Vec<_>>(),
            "files": files.iter().map(|(item, _, from)| { let mut row = summary(item); row["year_from"] = json!(from); row["twin"] = json!(twins.get(&item.file.id)); row }).collect::<Vec<_>>()}))
    }

    /// Übersicht eines Steuerjahrs als PDF
    pub fn tax_pdf(&self, target: &Path, year: i32, ids: &[i64]) -> Result<Value> {
        if ids.is_empty() { bail!("Es ist kein Beleg ausgewählt."); }
        let data = overview(&self.shot(), year, ids)?;
        let part = target.with_extension("pdf.teil");
        std::fs::write(&part, data).and_then(|_| std::fs::rename(&part, target)).inspect_err(|_| { let _ = std::fs::remove_file(&part); })?;
        store::log(&self.db.lock().unwrap(), &format!("Steuerübersicht {year}: {} Belege nach {}", ids.len(), target.display()))?;
        Ok(json!({"path": target, "done": ids.len()}))
    }

    /// Schreibt das ZIP. Was nicht lesbar ist, steht mit Grund in der Tabelle und in der Antwort.
    pub fn tax_export(&self, target: &Path, year: i32, ids: &[i64]) -> Result<Value> {
        let shot = self.shot();
        if ids.is_empty() { bail!("Es ist kein Beleg ausgewählt."); }
        let part = target.with_extension("zip.teil");
        let outcome = self.write_tax(&part, &shot, year, ids);
        let (done, skipped) = match outcome {
            Ok(result) => result,
            Err(error) => { let _ = std::fs::remove_file(&part); return Err(error); }
        };
        if done == 0 { let _ = std::fs::remove_file(&part); bail!("Keiner der Belege ließ sich lesen. {}", skipped.first().cloned().unwrap_or_default()); }
        std::fs::rename(&part, target).inspect_err(|_| { let _ = std::fs::remove_file(&part); })?;
        store::log(&self.db.lock().unwrap(), &format!("Steuerexport {year}: {done} von {} Belegen nach {}", ids.len(), target.display()))?;
        Ok(json!({"path": target, "done": done, "skipped": skipped}))
    }

    fn write_tax(&self, part: &Path, shot: &Snapshot, year: i32, ids: &[i64]) -> Result<(usize, Vec<String>)> {
        let mut archive = Archive { zip: ZipWriter::new(std::fs::File::create(part)?), taken: HashSet::new(), root: format!("Belege {year}") };
        let mut table = String::from("\u{feff}Nr.;Name;Datum;Absender;Rechnungsnummer;Rechnungsdatum;Betrag;Währung;Kategorie;Tags;Ordner;Notiz;Dateien im ZIP;Größe in Byte;Ursprünglicher Ort;Hinweis\r\n");
        let (mut done, mut skipped) = (0, Vec::new());
        for (number, id) in ids.iter().enumerate() {
            if number % 10 == 0 { (self.emit)("progress", json!({"what": "Belege kopieren", "done": number, "total": ids.len()})); }
            let item = shot.get(*id)?;
            let file = &item.file;
            let category = item.category.and_then(|id| shot.targets.categories.get(&id)).map_or("Ohne Kategorie", String::as_str);
            let names = |ids: &std::collections::BTreeSet<i64>, names: &HashMap<i64, String>| ids.iter().filter_map(|id| names.get(id)).cloned().collect::<Vec<_>>().join(", ");
            let (inside, note) = if file.missing { (vec![], "Die Datei fehlt an ihrem Speicherort.".to_string()) }
                else if file.cloud { (vec![], "Liegt nur in iCloud. Öffne die Datei einmal, damit macOS sie lädt.".to_string()) }
                else { add_receipt(&mut archive, item, &safe(category)) };
            if inside.is_empty() { skipped.push(format!("{}: {note}", file.name)); } else { done += 1; }
            let [sender, code, billed, amount, currency] = bills::cells(file.invoice.as_ref());
            let cells = [(number + 1).to_string(), cell(&file.name), day(file.modified), sender, code, billed, amount, currency, cell(if item.category.is_some() { category } else { "" }), cell(&names(&item.tags, &shot.targets.tags)),
                cell(&names(&item.folders, &shot.folder_names)), cell(&item.note), cell(&inside.join(", ")), file.size.to_string(), cell(&file.path), cell(&note)];
            table.push_str(&cells.join(";"));
            table.push_str("\r\n");
        }
        (self.emit)("progress", Value::Null);
        table.push_str("\r\n");
        for (currency, cents) in sums(shot, ids)? { table.push_str(&format!(";{};;;;;{};{currency}\r\n", cell("Summe der erkannten Beträge"), invoice::money(cents).replace('.', ""))); }
        archive.add(&format!("Übersicht {year}.pdf"), &mut overview(shot, year, ids)?.as_slice())?;
        archive.add(&format!("Übersicht {year}.csv"), &mut table.as_bytes())?;
        let mut file = archive.zip.finish()?;
        file.flush()?;
        file.sync_all()?;
        Ok((done, skipped))
    }
}

fn receipt_day(item: &Item) -> String {
    item.file.invoice.as_ref().and_then(|bill| bill.date.clone()).unwrap_or_else(|| item.file.day.clone())
}

/// Summe je Währung
fn sums(shot: &Snapshot, ids: &[i64]) -> Result<BTreeMap<String, i64>> {
    let mut sums = BTreeMap::new();
    for id in ids {
        if let Some((cents, currency)) = shot.get(*id)?.file.invoice.as_ref().and_then(|bill| Some((bill.cents?, bill.currency.clone().unwrap_or_default()))) { *sums.entry(currency).or_default() += cents; }
    }
    Ok(sums)
}

fn overview(shot: &Snapshot, year: i32, ids: &[i64]) -> Result<Vec<u8>> {
    let mut groups: BTreeMap<(bool, String), Vec<crate::overview::Row>> = BTreeMap::new();
    for (index, id) in ids.iter().enumerate() {
        let item = shot.get(*id)?;
        let bill = item.file.invoice.clone().unwrap_or_default();
        let category = item.category.and_then(|id| shot.targets.categories.get(&id)).cloned();
        groups.entry((category.is_none(), category.unwrap_or_else(|| "Ohne Kategorie".into()))).or_default().push(crate::overview::Row {
            index: index + 1, day: bills::german(&receipt_day(item)), from_file: bill.date.is_none(), name: item.file.name.trim_end_matches(".emlx").to_string(),
            sender: bill.sender.unwrap_or_default(), number: bill.number.unwrap_or_default(), cents: bill.cents, currency: bill.currency.unwrap_or_default() });
    }
    Ok(crate::overview::render(year, groups.into_iter().map(|((_, name), rows)| (name, rows)).collect()))
}

/// Legt einen Beleg ins ZIP: Dateien wie sie sind, E-Mails samt ihren Anhängen als einzelne Dateien.
fn add_receipt(archive: &mut Archive, item: &Item, folder: &str) -> (Vec<String>, String) {
    let file = &item.file;
    let path = Path::new(&file.path);
    let mut inside = Vec::new();
    let mut work = || -> Result<String> {
        if file.kind != "mail" {
            let name = archive.free(folder, &safe(&file.name));
            archive.add_path(&name, path)?;
            inside.push(name);
            return Ok(String::new());
        }
        let letter = mail::Letter::read(path)?;
        let parts = letter.parse().context("Die E-Mail ist beschädigt.")?.attachments;
        let title = safe(file.name.trim_end_matches(".emlx").trim_end_matches(".eml"));
        let name = archive.free(folder, &format!("{title}.eml"));
        archive.add(&name, &mut mail::plain(&std::fs::read(path)?))?;
        inside.push(name);
        let mut missing = Vec::new();
        for part in parts.iter().filter(|p| !p.inline && !is_decoration(p)) {
            match letter.attachment(part.index).filter(|(_, data)| !data.is_empty()) {
                Some((label, data)) => {
                    let name = archive.free(folder, &safe(&format!("{} - {label}", title.chars().take(60).collect::<String>().trim())));
                    archive.add(&name, &mut data.as_slice())?;
                    inside.push(name);
                }
                None => missing.push(part.name.clone()),
            }
        }
        Ok(if missing.is_empty() { String::new() } else { format!("Anhang noch nicht geladen: {}", missing.join(", ")) })
    };
    let note = work().unwrap_or_else(|error| format!("{error:#}"));
    (inside, note)
}
