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

fn words(item: &Item, text: &str) -> HashMap<String, f32> {
    let mut found: HashMap<String, f32> = HashMap::new();
    let dir = file_name(&item.file.fold_dir);
    // Der Ordner eines Postfachs sagt nichts über den Inhalt.
    for (source, weight) in [(item.file.fold_name.as_str(), 2.5), (if item.file.mailbox { "" } else { dir }, 1.5), (&fold(text), 1.0)] {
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
