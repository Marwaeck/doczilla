//! Rechnungsdaten, Absender und Datum in der Datenbank und Erinnerungen an Fristen.
use super::*;
use invoice::{Invoice, Source};
use letter::Letter;

const EMPTY: &str = "coalesce(cents, number, sender, date) IS NULL";

/// Absender, die der Nutzer selbst eingetragen hat. Sie werden in anderen Dokumenten wiedererkannt.
pub(super) fn known_senders(db: &Connection) -> Result<Vec<String>> {
    Ok(db.prepare("SELECT sender FROM invoices WHERE manual=1 AND sender IS NOT NULL UNION SELECT sender FROM file_meta WHERE sender <> ''")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Steht in einer E-Mail kein Rechnungsdatum, gilt das Datum der E-Mail.
pub(super) fn load(db: &Connection) -> Result<HashMap<i64, Invoice>> {
    Ok(db.prepare(&format!("SELECT file, sender, number, coalesce(date, CASE WHEN f.kind='mail' THEN date(f.dated/1000, 'unixepoch', 'localtime') END), cents, currency, payable
        FROM invoices i JOIN files f ON f.id=i.file WHERE NOT ({EMPTY})"))?
        .query_map([], |r| Ok((r.get(0)?, Invoice { sender: r.get(1)?, number: r.get(2)?, date: r.get(3)?, cents: r.get(4)?, currency: r.get(5)?, payable: r.get(6)? })))?.collect::<Result<_, _>>()?)
}

/// Entfernt Ausgelesenes, aber nie Eingetragenes.
pub(super) fn forget(db: &Connection, id: i64) -> Result<()> {
    exec(db, "DELETE FROM letters WHERE file=?1", id)?;
    exec(db, "DELETE FROM invoices WHERE file=?1 AND manual=0", id)
}

/// Sieht Dokumente ohne Absender noch einmal an, ein neuer Name könnte passen.
pub(super) fn review(db: &Connection) -> Result<()> {
    db.execute("UPDATE files SET billed=0 WHERE indexed=1 AND id NOT IN (SELECT file FROM letters WHERE sender IS NOT NULL)", [])?;
    Ok(())
}

fn store_bill(db: &Connection, id: i64, bill: &Invoice, manual: bool) -> Result<()> {
    db.execute("INSERT OR REPLACE INTO invoices (file, manual, sender, number, date, cents, currency, payable) SELECT ?1,?2,?3,?4,?5,?6,?7,?8 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1)",
        params![id, manual, bill.sender, bill.number, bill.date, bill.cents, bill.currency, bill.payable])?;
    Ok(())
}

/// Durchsucht den erfassten Text und merkt sich das Ergebnis. Liefert, ob die Datei als Rechnung gilt.
pub(super) fn note(db: &Connection, id: i64, path: &str, title: Option<&str>, text: &str, known: &[String]) -> Result<bool> {
    let kind = kind::kind_of(&kind::ext_of(file_name(path)));
    // Der Suchtext einer E-Mail beginnt mit Betreff und Absender.
    let from = text.lines().nth(1).filter(|line| kind == "mail" && !line.trim().is_empty());
    let source = Source { name: title.unwrap_or(file_name(path)), kind, from, known };
    let letter = std::panic::catch_unwind(|| letter::read(&source, text)).unwrap_or_default();
    exec(db, "DELETE FROM letters WHERE file=?1", id)?;
    if letter != Letter::default() {
        db.execute("INSERT INTO letters (file, sender, day) SELECT ?1,?2,?3 WHERE EXISTS (SELECT 1 FROM files WHERE id=?1)", params![id, letter.sender, letter.day])?;
    }
    let entered: Option<bool> = db.query_row(&format!("SELECT NOT ({EMPTY}) FROM invoices WHERE file=?1 AND manual=1"), [id], |r| r.get(0)).optional()?;
    if let Some(counts) = entered { return Ok(counts); }
    let found = std::panic::catch_unwind(|| invoice::read(&source, text)).ok().flatten();
    match &found { Some(bill) => store_bill(db, id, bill, false)?, None => exec(db, "DELETE FROM invoices WHERE file=?1 AND manual=0", id)? }
    Ok(found.is_some())
}

/// Zellen für Tabellen: Absender, Rechnungsnummer, Rechnungsdatum, Betrag, Währung
pub(super) fn cells(bill: Option<&Invoice>) -> [String; 5] {
    let text = |value: Option<&String>| tax::cell(value.map_or("", String::as_str));
    let day = bill.and_then(|bill| bill.date.as_deref()).map(german).unwrap_or_default();
    // Ohne Punkte, damit Excel und Numbers die Zahl als Zahl lesen
    let amount = bill.and_then(|bill| bill.cents).map(|cents| invoice::money(cents).replace('.', "")).unwrap_or_default();
    [text(bill.and_then(|b| b.sender.as_ref())), text(bill.and_then(|b| b.number.as_ref())), day, amount, text(bill.and_then(|b| b.currency.as_ref()))]
}

/// 2026-11-02 -> 02.11.2026
pub(super) fn german(day: &str) -> String { day.splitn(3, '-').collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(".") }

impl Engine {
    /// Holt Rechnungsdaten aus Texten, die schon im Suchindex stehen: nach einem Update oder nach der Texterkennung.
    pub(super) fn read_bills(&self, db: &mut Connection) -> Result<usize> {
        let todo: Vec<(i64, String, Option<String>)> = db.prepare("SELECT id, path, title FROM files WHERE billed=0 AND id IN (SELECT rowid FROM fts) AND missing=0 LIMIT 200")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        if todo.is_empty() { return Ok(0); }
        let known = known_senders(db)?;
        let tx = db.transaction()?;
        for (id, path, title) in &todo {
            let text: String = tx.query_row("SELECT body FROM fts WHERE rowid=?1", [id], |r| r.get(0)).optional()?.unwrap_or_default();
            note(&tx, *id, path, title.as_deref(), &text, &known)?;
            exec(&tx, "UPDATE files SET billed=1 WHERE id=?1", *id)?;
        }
        tx.commit()?;
        Ok(todo.len())
    }

    /// Angaben des Nutzers. Sind alle leer, gilt die Datei nicht als Rechnung.
    pub(super) fn invoice_save(&self, id: i64, bill: Invoice) -> Result<()> {
        let clean = |text: Option<String>| text.map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
        let mut bill = Invoice { sender: clean(bill.sender), number: clean(bill.number), date: clean(bill.date), currency: clean(bill.currency).map(|code| code.to_uppercase()), ..bill };
        if bill.date.as_ref().is_some_and(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_err()) { bail!("Dieses Datum gibt es nicht."); }
        if bill.cents.is_some() && bill.currency.is_none() { bill.currency = Some("EUR".into()); }
        let name = self.shot().get(id)?.file.name.clone();
        self.change(|db| {
            store_bill(db, id, &bill, true)?;
            if bill.sender.is_some() { review(db)?; }
            store::log(db, &format!("Rechnungsdaten geändert: {name}"))
        })?;
        self.wake_indexer();
        Ok(())
    }

    /// Verwirft die Angaben des Nutzers und liest neu aus.
    pub(super) fn invoice_reset(&self, id: i64) -> Result<()> {
        self.change(|db| { exec(db, "DELETE FROM invoices WHERE file=?1", id)?; exec(db, "UPDATE files SET billed=0 WHERE id=?1", id) })?;
        self.wake_indexer();
        Ok(())
    }

    /// Kommende Erinnerungen an offene Fristen, die nächsten zuerst: am eingestellten Tag vorher und am Tag selbst, jeweils um 9 Uhr.
    pub fn reminders(&self) -> Vec<Reminder> {
        let ahead = match self.setting("remind") { Some(Value::Number(days)) => days.as_i64().unwrap_or(3).clamp(0, 60), Some(Value::Bool(false)) => return vec![], _ => 3 };
        let now = chrono::Local::now().naive_local();
        let mut list = Vec::new();
        for item in &self.shot().items {
            let Some(due) = item.due.as_deref().filter(|_| !item.due_done).and_then(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()) else { continue };
            for days in if ahead == 0 { vec![0] } else { vec![ahead, 0] } {
                let Some(at) = due.checked_sub_days(chrono::Days::new(days as u64)).and_then(|day| day.and_hms_opt(9, 0, 0)).filter(|at| *at > now) else { continue };
                let title = match days { 0 => "Heute fällig".into(), 1 => "Morgen fällig".into(), days => format!("Fällig in {days} Tagen") };
                list.push(Reminder { key: format!("frist-{}-{days}", item.file.id), file: item.file.id, at: at.format("%Y-%m-%dT%H:%M").to_string(), title,
                    text: format!("{}, Frist am {}", item.file.name, due.format("%d.%m.%Y")) });
            }
        }
        list.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
        // macOS merkt sich höchstens 64 geplante Mitteilungen je App.
        list.truncate(60);
        list
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Reminder {
    pub key: String,
    pub file: i64,
    /// Ortszeit, zum Beispiel 2026-12-24T09:00
    pub at: String,
    pub title: String,
    pub text: String,
}
