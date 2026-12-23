//! Vorschläge für Kategorie und Tags. Gelernt wird nur aus dem, was schon zugeordnet ist, und nur auf diesem Mac.
//! Verglichen werden die Wörter aus Name, Ordner und Inhalt. Die ähnlichsten Dateien stimmen ab.
use super::*;

/// So viele zuletzt geänderte, zugeordnete Dateien fließen ein.
const LEARN: usize = 4000;
const NEIGHBOURS: usize = 9;
const CHARS: usize = 4000;
/// Zum Durchsehen auf einmal
const LIST: usize = 300;

const FILLER: &[&str] = &["und", "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einer", "eines", "einem", "mit", "von", "vom", "fur", "auf",
    "aus", "bei", "nach", "zum", "zur", "sie", "wir", "ihr", "ihre", "ihren", "ihrer", "ihnen", "uns", "unser", "unsere", "ist", "sind", "war", "wird", "werden", "wurde",
    "haben", "hat", "nicht", "auch", "als", "wie", "oder", "aber", "sich", "dass", "noch", "nur", "uber", "unter", "bis", "durch", "ohne", "kann", "konnen", "bitte",
    "the", "and", "for", "you", "your", "with", "this", "that", "are", "not", "from", "have", "www", "http", "https", "com", "pdf", "docx", "jpg", "png", "scan", "img"];

#[derive(Default)]
pub struct Model {
    /// Wort -> (Datei, Gewicht)
    words: HashMap<String, Vec<(usize, f32)>>,
    /// Index im Stand, zu dem das Modell gehört
    docs: Vec<usize>,
}

#[derive(Default)]
struct Hint {
    category: Option<i64>,
    tags: Vec<i64>,
    like: Vec<String>,
}

/// Name ohne Endung, sie sagt nichts über den Inhalt.
fn stem(file: &File) -> &str { file.fold_name.strip_suffix(&file.ext).and_then(|name| name.strip_suffix('.')).unwrap_or(&file.fold_name) }

fn words(item: &Item, text: &str) -> HashMap<String, f32> {
    let mut found: HashMap<String, f32> = HashMap::new();
    let dir = file_name(&item.file.fold_dir);
    // Der Ordner eines Postfachs sagt nichts über den Inhalt.
    for (source, weight) in [(stem(&item.file), 2.5), (if item.file.mailbox { "" } else { dir }, 1.5), (&fold(text), 1.0)] {
        for word in source.split(|c: char| !c.is_alphanumeric()) {
            let length = word.chars().count();
            if !(3..=30).contains(&length) || word.chars().any(|c| c.is_ascii_digit()) || FILLER.contains(&word) { continue; }
            let entry = found.entry(word.to_string()).or_default();
            *entry = entry.max(weight);
        }
    }
    found
}

fn body(db: &Connection, id: i64) -> Result<String> {
    Ok(db.prepare_cached(&format!("SELECT substr(body, 1, {CHARS}) FROM fts WHERE rowid=?1"))?.query_row([id], |r| r.get(0)).optional()?.unwrap_or_default())
}

impl Model {
    fn learn(db: &Connection, shot: &Snapshot) -> Result<Model> {
        let mut docs: Vec<usize> = (0..shot.items.len()).filter(|i| shot.items[*i].category.is_some() || !shot.items[*i].tags.is_empty()).collect();
        docs.sort_by_key(|i| std::cmp::Reverse(shot.items[*i].file.modified));
        docs.truncate(LEARN);
        let mut model = Model { docs, ..Default::default() };
        for (index, item) in model.docs.iter().map(|i| &shot.items[*i]).enumerate() {
            for (word, weight) in words(item, &body(db, item.file.id)?) { model.words.entry(word).or_default().push((index, weight)); }
        }
        // Seltene Wörter unterscheiden besser. Danach hat jede Datei die Länge 1.
        let total = model.docs.len() as f32;
        let mut lengths = vec![0f32; model.docs.len()];
        for list in model.words.values_mut() {
            let rare = (1.0 + total / list.len() as f32).ln();
            for (doc, weight) in list.iter_mut() { *weight *= rare; lengths[*doc] += *weight * *weight; }
        }
        for list in model.words.values_mut() { for (doc, weight) in list.iter_mut() { *weight /= lengths[*doc].sqrt().max(f32::EPSILON); } }
        Ok(model)
    }

    /// Die ähnlichsten zugeordneten Dateien mit Ähnlichkeit zwischen 0 und 1
    fn similar(&self, item: &Item, text: &str, shot: &Snapshot) -> Vec<(usize, f32)> {
        let total = self.docs.len() as f32;
        let (mut scores, mut length) = (vec![0f32; self.docs.len()], 0f32);
        for (word, weight) in words(item, text) {
            let list = self.words.get(&word);
            let weight = weight * (1.0 + total / list.map_or(1, Vec::len) as f32).ln();
            length += weight * weight;
            for (doc, other) in list.into_iter().flatten() { scores[*doc] += weight * other; }
        }
        let length = length.sqrt().max(f32::EPSILON);
        let mut best: Vec<(usize, f32)> = scores.into_iter().enumerate().map(|(doc, score)| (self.docs[doc], score / length))
            .filter(|(doc, score)| *score >= 0.12 && shot.items[*doc].file.id != item.file.id).collect();
        best.sort_by(|a, b| b.1.total_cmp(&a.1));
        best.truncate(NEIGHBOURS);
        best
    }
}

impl Engine {
    fn model(&self, db: &Connection, shot: &Arc<Snapshot>) -> Result<Arc<Model>> {
        let mut known = self.model.lock().unwrap();
        if let Some((of, model)) = &*known { if Arc::ptr_eq(of, shot) { return Ok(model.clone()); } }
        let model = Arc::new(Model::learn(db, shot)?);
        *known = Some((shot.clone(), model.clone()));
        Ok(model)
    }

    fn hint(&self, db: &Connection, shot: &Snapshot, model: &Model, item: &Item) -> Result<Hint> {
        let near = model.similar(item, &body(db, item.file.id)?, shot);
        if near.first().is_none_or(|(_, score)| *score < 0.18) { return Ok(Hint::default()); }
        let decided: bool = db.prepare_cached("SELECT category_manual FROM file_meta WHERE file=?1")?.query_row([item.file.id], |r| r.get(0)).optional()?.unwrap_or(false);
        let refused: HashSet<i64> = db.prepare_cached("SELECT target FROM file_tags WHERE file=?1 AND state=-1")?.query_map([item.file.id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        // Ein Vorschlag braucht mindestens zwei Vorbilder und eine klare Mehrheit.
        let vote = |targets: &dyn Fn(&Item) -> Vec<i64>, counts: &dyn Fn(&Item) -> bool| -> Vec<i64> {
            let mut votes: HashMap<i64, (f32, usize)> = HashMap::new();
            let mut total = 0f32;
            for (doc, score) in near.iter().filter(|(doc, _)| counts(&shot.items[*doc])) {
                total += score;
                for target in targets(&shot.items[*doc]) { let v = votes.entry(target).or_default(); v.0 += score; v.1 += 1; }
            }
            let mut won: Vec<(i64, f32)> = votes.into_iter().filter(|(_, (score, n))| *n >= 2 && *score >= 0.6 * total).map(|(id, (score, _))| (id, score)).collect();
            won.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            won.into_iter().map(|(id, _)| id).collect()
        };
        let category = if item.category.is_some() || decided { None } else { vote(&|i| i.category.into_iter().collect(), &|i| i.category.is_some()).first().copied() };
        let tags: Vec<i64> = vote(&|i| i.tags.iter().copied().collect(), &|_| true).into_iter().filter(|id| !item.tags.contains(id) && !refused.contains(id)).take(3).collect();
        let like = near.iter().map(|(doc, _)| &shot.items[*doc])
            .filter(|i| (category.is_some() && i.category == category) || tags.iter().any(|t| i.tags.contains(t))).map(|i| i.file.name.clone()).take(3).collect();
        Ok(Hint { category, tags, like })
    }

    pub(super) fn suggest(&self, id: i64) -> Result<Value> {
        let (db, shot) = (self.connection()?, self.shot());
        let hint = self.hint(&db, &shot, &*self.model(&db, &shot)?, shot.get(id)?)?;
        Ok(json!({"category": hint.category, "tags": hint.tags, "like": hint.like}))
    }

    /// Alle Dateien ohne Kategorie, Tag und Ordner, für die es einen Vorschlag gibt. Die neuesten zuerst.
    pub(super) fn suggest_all(&self) -> Result<Value> {
        let (db, shot) = (self.connection()?, self.shot());
        let model = self.model(&db, &shot)?;
        let mut open: Vec<&Item> = shot.items.iter().filter(|i| i.unsorted() && !i.file.missing).collect();
        open.sort_by_key(|i| std::cmp::Reverse(i.file.modified));
        let mut list = Vec::new();
        for item in open {
            let hint = self.hint(&db, &shot, &model, item)?;
            if hint.category.is_none() && hint.tags.is_empty() { continue; }
            if list.len() == LIST { return Ok(json!({"files": list, "more": true, "learned": model.docs.len()})); }
            let mut row = summary(item);
            row["suggested"] = json!({"category": hint.category, "tags": hint.tags, "like": hint.like});
            list.push(row);
        }
        Ok(json!({"files": list, "more": false, "learned": model.docs.len()}))
    }
}

/// So viele kennzeichnende Wörter suchen nach ähnlichen Dokumenten.
const PROBES: usize = 24;
const ALIKE: usize = 6;

impl Engine {
    /// Die ähnlichsten Dokumente aus dem ganzen Bestand. Der Suchindex liefert Kandidaten, verglichen wird nach Name, Ordner und Text.
    pub(super) fn alike(&self, id: i64) -> Result<Value> {
        let (db, shot) = (self.connection()?, self.shot());
        let item = shot.get(id)?;
        db.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS temp.vocabulary USING fts5vocab('main', 'fts', 'row')")?;
        let total = db.query_row("SELECT count(*) FROM fts", [], |r| r.get::<_, i64>(0))? as f32;
        let mut spread = db.prepare("SELECT doc FROM temp.vocabulary WHERE term=?1")?;
        let mut known: HashMap<String, f32> = HashMap::new();
        // Wörter in Namen und Ordnern stehen nicht im Suchindex, ihre Häufigkeit zählt getrennt.
        let mut named: HashMap<&str, i64> = HashMap::new();
        for other in &shot.items {
            let dir = if other.file.mailbox { "" } else { file_name(&other.file.fold_dir) };
            let parts: HashSet<&str> = [stem(&other.file), dir].into_iter().flat_map(|part| part.split(|c: char| !c.is_alphanumeric())).collect();
            for part in parts { *named.entry(part).or_default() += 1; }
        }
        let total = total.max(shot.items.len() as f32);
        // Seltene Wörter unterscheiden besser.
        let mut rare = |word: &str| -> Result<f32> {
            if let Some(weight) = known.get(word) { return Ok(*weight); }
            let docs = spread.query_row([word], |r| r.get::<_, i64>(0)).optional()?.unwrap_or(0).max(named.get(word).copied().unwrap_or(0));
            let weight = (1.0 + total / docs.max(1) as f32).ln();
            known.insert(word.to_string(), weight);
            Ok(weight)
        };
        let mut weigh = |item: &Item| -> Result<HashMap<String, f32>> {
            let mut found = words(item, &body(&db, item.file.id)?);
            for (word, weight) in found.iter_mut() { *weight *= rare(word)?; }
            let length = found.values().map(|weight| weight * weight).sum::<f32>().sqrt().max(f32::EPSILON);
            for weight in found.values_mut() { *weight /= length; }
            Ok(found)
        };
        let own = weigh(item)?;
        let mut probes: Vec<(&String, &f32)> = own.iter().collect();
        probes.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        probes.truncate(PROBES);
        if probes.is_empty() { return Ok(json!([])); }
        let expression = probes.iter().map(|(word, _)| format!("\"{word}\"")).collect::<Vec<_>>().join(" OR ");
        let mut candidates: Vec<i64> = db.prepare("SELECT rowid FROM fts WHERE fts MATCH ?1 ORDER BY rank LIMIT 80")?.query_map([expression], |r| r.get(0))?.collect::<Result<_, _>>()?;
        // Dateien ohne Text, zum Beispiel Fotos, zeigen sich nur über ihren Namen.
        let own_name: Vec<&str> = probes.iter().map(|(word, _)| word.as_str()).filter(|word| stem(&item.file).contains(word)).collect();
        candidates.extend(shot.items.iter().filter(|other| own_name.iter().any(|word| other.file.fold_name.contains(word))).map(|other| other.file.id).take(80));
        let mut seen = HashSet::from([id]);
        let mut best = Vec::new();
        for other in candidates.into_iter().filter(|id| seen.insert(*id)).filter_map(|id| shot.get(id).ok()) {
            let score: f32 = weigh(other)?.iter().filter_map(|(word, weight)| Some(weight * own.get(word)?)).sum();
            if score >= 0.15 && !item.linked.contains(&other.file.id) { best.push((score, other)); }
        }
        best.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.file.path.cmp(&b.1.file.path)));
        best.truncate(ALIKE);
        Ok(json!(best.iter().map(|(score, item)| { let mut row = summary(item); row["score"] = json!(score); row }).collect::<Vec<_>>()))
    }
}
