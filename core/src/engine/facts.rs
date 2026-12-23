//! Absender, Dokumentdatum, eigene Felder und Verknüpfungen.
use super::*;
use rules::Field;

/// Verknüpfungen in beide Richtungen
pub(super) fn relations(db: &Connection) -> Result<HashMap<i64, Vec<i64>>> {
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    for pair in db.prepare("SELECT a, b FROM relations ORDER BY a, b")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (a, b) = pair?;
        map.entry(a).or_default().push(b);
        map.entry(b).or_default().push(a);
    }
    Ok(map)
}

pub(super) fn values(db: &Connection) -> Result<HashMap<i64, BTreeMap<i64, String>>> {
    let mut map: HashMap<i64, BTreeMap<i64, String>> = HashMap::new();
    for row in db.prepare("SELECT file, target, value FROM file_fields")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
        let (file, field, value) = row?;
        map.entry(file).or_default().insert(field, value);
    }
    Ok(map)
}

pub(super) fn fields(db: &Connection) -> Result<HashMap<i64, Field>> {
    Ok(db.prepare("SELECT id, name, kind FROM fields")?.query_map([], |r| Ok((r.get(0)?, Field { name: r.get(1)?, kind: r.get(2)? })))?.collect::<Result<_, _>>()?)
}

pub(super) fn letters(db: &Connection) -> Result<HashMap<i64, letter::Letter>> {
    Ok(db.prepare("SELECT file, sender, day FROM letters")?.query_map([], |r| Ok((r.get(0)?, letter::Letter { sender: r.get(1)?, day: r.get(2)? })))?.collect::<Result<_, _>>()?)
}

/// Legt Absender und Datum fest: eigene Angabe vor Rechnung oder E-Mail, dann Text, Dateiname und zuletzt das Datum der Datei.
/// Steht im Namen nur ein Jahr, gilt sein erster Tag, angezeigt wird nur das Jahr.
pub(super) fn settle(file: &mut File, own: Option<&Manual>, found: letter::Letter, dated: Option<i64>) {
    let (sender, day) = own.map_or((None, None), |own| (own.sender.clone(), own.day.clone()));
    let letter::Letter { sender: read_sender, day: read_day } = found;
    let mail = file.kind == "mail";
    if let Some(bill) = &mut file.invoice {
        match &sender {
            Some(name) => bill.sender = Some(name.clone()).filter(|name| !name.is_empty()),
            None if bill.sender.is_none() => bill.sender = read_sender.clone(),
            None => {}
        }
        if day.is_some() { bill.date = day.clone(); } else if bill.date.is_none() { bill.date = read_day.clone(); }
    }
    file.sender = match sender {
        Some(name) => { file.sender_from = "manual"; Some(name).filter(|name| !name.is_empty()) }
        None => file.invoice.as_ref().and_then(|bill| bill.sender.clone()).or(read_sender),
    };
    file.fold_sender = file.sender.as_deref().map(fold).unwrap_or_default();
    let billed = file.invoice.as_ref().and_then(|bill| bill.date.clone());
    let sent = dated.filter(|_| mail).map(letter::day_of);
    let named = || letter::day_in_name(&file.name).filter(|_| !mail);
    let changed = letter::day_of(file.modified);
    // Stammt die Datei aus demselben Jahr, ist ihr eigenes Datum genauer.
    let year = || letter::year_in_name(&file.name).map(|year| format!("{year}-01-01")).filter(|day| !mail && day[..4] != changed[..4.min(changed.len())]);
    (file.day, file.day_from) = if let Some(day) = day { (day, "manual") }
        else if let Some(day) = sent { (day, "mail") }
        else if let Some(day) = billed { (day, "invoice") }
        else if let Some(day) = read_day { (day, "text") }
        else if let Some(day) = named() { (day, "name") }
        else if let Some(day) = year() { (day, "year") }
        else { (changed, "file") };
}

/// Prüft einen Wert und bringt ihn in eine Form, die sich vergleichen lässt. None heißt: Feld leeren.
pub(super) fn clean(field: &Field, value: &str) -> Result<Option<String>> {
    let value = value.trim();
    if value.is_empty() { return Ok(None); }
    let name = &field.name;
    Ok(Some(match field.kind.as_str() {
        "date" => match letter::span(value).filter(|(from, to)| from == to) { Some((day, _)) => day, None => bail!("„{name}“ braucht ein vollständiges Datum.") },
        "number" => rules::number(value).ok_or_else(|| anyhow!("„{name}“ braucht eine Zahl, zum Beispiel 12,5."))?.to_string(),
        "money" => format!("{:.2}", rules::number(value).ok_or_else(|| anyhow!("„{name}“ braucht einen Betrag, zum Beispiel 1.234,56."))?),
        _ => value.chars().take(500).collect(),
    }))
}

/// Speichert ein Paar unabhängig von der Reihenfolge.
pub(super) fn relate(db: &Connection, one: i64, other: i64, on: bool) -> Result<()> {
    if one == other { return Ok(()); }
    let sql = if on { "INSERT OR IGNORE INTO relations SELECT ?1, ?2 WHERE (SELECT count(*) FROM files WHERE id IN (?1, ?2)) = 2" } else { "DELETE FROM relations WHERE a=?1 AND b=?2" };
    db.execute(sql, (one.min(other), one.max(other)))?;
    Ok(())
}

impl Engine {
    /// Alle Absender und Jahre mit Anzahl, für die Filter
    pub(super) fn facets(&self) -> Value {
        let shot = self.shot();
        let mut senders: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
        let mut years: BTreeMap<&str, usize> = BTreeMap::new();
        for file in shot.items.iter().map(|item| &item.file) {
            if let Some(name) = &file.sender { *senders.entry(&file.fold_sender).or_default().entry(name).or_default() += 1; }
            if let Some(year) = file.day.get(..4) { *years.entry(year).or_default() += 1; }
        }
        // Von mehreren Schreibweisen zählt die häufigste.
        let mut senders: Vec<(&str, usize)> = senders.values().map(|names| {
            (names.iter().max_by_key(|(name, count)| (**count, std::cmp::Reverse(**name))).map_or("", |(name, _)| *name), names.values().sum())
        }).collect();
        senders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        json!({"senders": senders.iter().map(|(name, count)| json!({"name": name, "count": count})).collect::<Vec<_>>(),
            "years": years.iter().rev().map(|(year, count)| json!({"year": year, "count": count})).collect::<Vec<_>>()})
    }

    /// Legt ein Feld an oder benennt es um. Die Art steht nach dem Anlegen fest, damit gespeicherte Werte gültig bleiben.
    pub(super) fn field_save(&self, id: Option<i64>, name: &str, kind: &str) -> Result<Value> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if query::compact(&name).is_empty() { bail!("Bitte gib einen Namen ein."); }
        if query::is_reserved(&name) { bail!("„{name}“ hat in der Suche schon eine Bedeutung. Bitte wähle einen anderen Namen."); }
        if !["text", "number", "money", "date"].contains(&kind) { bail!("Unbekannte Art {kind}"); }
        let same = self.shot().targets.fields.iter().any(|(other, field)| Some(*other) != id && query::compact(&field.name) == query::compact(&name));
        if same { bail!("Ein Feld „{name}“ gibt es schon."); }
        Ok(json!(self.change(|db| Ok(match id {
            Some(id) => { db.execute("UPDATE fields SET name=?2 WHERE id=?1", (id, &name))?; id }
            None => { db.execute("INSERT INTO fields (name, kind) VALUES (?1, ?2)", (&name, kind))?; db.last_insert_rowid() }
        }))?))
    }
}
