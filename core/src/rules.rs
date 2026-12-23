use crate::{fold, invoice::Invoice, letter};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// true: eine Bedingung genügt
    #[serde(default)]
    pub any: bool,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

fn yes() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Condition {
    pub field: String,
    pub op: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    /// tag, category, folder, favorite oder archive (zur Ablage vorschlagen)
    pub kind: String,
    #[serde(default)]
    pub target: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct File {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub fold_name: String,
    pub fold_dir: String,
    pub ext: String,
    pub kind: String,
    pub size: i64,
    pub created: i64,
    pub modified: i64,
    pub cloud: bool,
    pub missing: bool,
    pub attachments: i64,
    /// Nachricht aus Apple Mail
    pub mailbox: bool,
    pub invoice: Option<Invoice>,
    pub sender: Option<String>,
    /// "manual", wenn der Nutzer den Absender eingetragen hat
    pub sender_from: &'static str,
    pub fold_sender: String,
    /// Datum des Dokuments, JJJJ-MM-TT
    pub day: String,
    /// Herkunft des Datums: manual, mail, invoice, text, name oder file
    pub day_from: &'static str,
    /// Werte eigener Felder
    pub fields: BTreeMap<i64, String>,
}

impl File {
    /// Datum zum Anzeigen: Ist nur das Jahr bekannt, steht auch nur das Jahr da.
    pub fn shown_day(&self) -> &str { if self.day_from == "year" { &self.day[..4] } else { &self.day } }
}

/// Was der Nutzer selbst festgelegt hat. Geht jeder Regel vor.
#[derive(Debug, Clone, Default)]
pub struct Manual {
    pub category_manual: bool,
    pub category: Option<i64>,
    pub favorite: Option<bool>,
    pub note: String,
    pub due: Option<String>,
    pub due_done: bool,
    pub tags: Vec<(i64, i64)>,
    pub folders: Vec<(i64, i64)>,
    /// Leerer Text: ausdrücklich kein Absender
    pub sender: Option<String>,
    pub day: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub file: File,
    pub category: Option<i64>,
    pub category_by_rule: bool,
    pub tags: BTreeSet<i64>,
    pub rule_tags: BTreeSet<i64>,
    pub folders: BTreeSet<i64>,
    pub rule_folders: BTreeSet<i64>,
    pub favorite: bool,
    pub note: String,
    pub due: Option<String>,
    pub due_done: bool,
    pub rules: Vec<i64>,
    /// Eine Regel schlägt die zentrale Ablage vor. Bewegt wird nur nach Bestätigung.
    pub propose: bool,
    /// Kategorieordner in der Ablage, der nicht mehr zur Kategorie passt
    pub misfit: Option<String>,
    /// Verknüpfte Dokumente
    pub linked: Vec<i64>,
    /// Durchsuchbare Angaben ohne Dateiinhalt
    pub haystack: String,
}

impl Item {
    pub fn unsorted(&self) -> bool {
        self.category.is_none() && self.tags.is_empty() && self.folders.is_empty()
    }
}

/// Namen der vorhandenen Ziele. Verweise auf Gelöschtes bleiben wirkungslos.
#[derive(Debug, Default)]
pub struct Targets {
    pub categories: HashMap<i64, String>,
    pub tags: HashMap<i64, String>,
    pub folders: HashSet<i64>,
    pub fields: HashMap<i64, Field>,
}

/// Eigenes Feld. kind: text, number, money oder date
#[derive(Debug, Clone, Default)]
pub struct Field { pub name: String, pub kind: String }

/// "1.234,56", "1234.56" oder "12 €"
pub fn number(text: &str) -> Option<f64> {
    let mut plain: String = text.chars().filter(|c| !c.is_whitespace() && *c != '€').collect();
    let groups: Vec<&str> = plain.trim_start_matches('-').split('.').collect();
    let thousands = groups.len() > 1 && (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|group| group.len() == 3);
    if plain.contains(',') { plain = plain.replace('.', "").replace(',', "."); } else if thousands { plain = plain.replace('.', ""); }
    if !plain.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') { return None; }
    plain.parse().ok()
}

/// Bedingung mit vorbereitetem Vergleichswert.
pub struct Prepared {
    field: String,
    op: String,
    text: String,
    list: Vec<String>,
    number: Option<f64>,
    hits: Option<HashSet<i64>>,
    /// Eigenes Feld und seine Art. Ein gelöschtes Feld trifft nie zu.
    own: Option<(i64, String)>,
    /// Zeitraum bei Datumsangaben
    span: Option<(String, String)>,
}

impl Prepared {
    /// `content` liefert zu einem Suchbegriff die Dateien, deren Inhalt passt.
    pub fn new(condition: &Condition, content: &dyn Fn(&str) -> HashSet<i64>, fields: &HashMap<i64, Field>) -> Self {
        let text = fold(condition.value.trim());
        Prepared {
            list: text.split([',', ';', ' ']).map(|s| s.trim_start_matches('.').to_string()).filter(|s| !s.is_empty()).collect(),
            number: number(&condition.value),
            own: condition.field.strip_prefix("field:").and_then(|id| id.parse().ok()).and_then(|id| Some((id, fields.get(&id)?.kind.clone()))),
            span: letter::span(&condition.value),
            hits: (condition.field == "content" && !text.is_empty()).then(|| content(condition.value.trim())),
            field: condition.field.clone(),
            op: condition.op.clone(),
            text,
        }
    }

    /// Ein leerer Wert trifft nie zu, sonst erfasst eine halbfertige Regel alles.
    pub fn matches(&self, file: &File, now: i64) -> bool {
        if let Some((id, kind)) = &self.own {
            let value = file.fields.get(id);
            match self.op.as_str() { "set" => return value.is_some(), "unset" => return value.is_none(), _ => {} }
            let Some(value) = value else { return false };
            if self.op == "past" { return *value < letter::day_of(now); }
            if self.text.is_empty() { return false; }
            return match kind.as_str() {
                "date" => self.compare_day(value, now),
                "number" | "money" => self.number.zip(value.parse::<f64>().ok()).is_some_and(|(limit, value)| match self.op.as_str() { "greater" => value > limit, "less" => value < limit, _ => value == limit }),
                _ => self.compare(&fold(value)),
            };
        }
        if self.text.is_empty() {
            return false;
        }
        match self.field.as_str() {
            "name" => self.compare(&file.fold_name),
            "path" => self.compare(&file.fold_dir),
            "sender" => file.invoice.is_some() && self.compare(&file.fold_sender),
            "from" => self.compare(&file.fold_sender),
            "day" => self.compare_day(&file.day, now),
            "amount" => self.number.zip(file.invoice.as_ref().and_then(|bill| bill.cents)).is_some_and(|(limit, cents)| {
                let amount = cents as f64 / 100.0;
                if self.op == "greater" { amount > limit } else { amount < limit }
            }),
            "content" => {
                let hit = self.hits.as_ref().is_some_and(|hits| hits.contains(&file.id));
                hit == (self.op != "not_contains")
            }
            "ext" => !self.list.is_empty() && self.list.contains(&file.ext) == (self.op != "is_not"),
            "kind" => (file.kind == self.text) == (self.op != "is_not"),
            "size" => self.number.is_some_and(|limit| {
                let megabytes = file.size as f64 / 1_000_000.0;
                if self.op == "greater" { megabytes > limit } else { megabytes < limit }
            }),
            "modified" | "created" => self.number.is_some_and(|days| {
                let at = if self.field == "modified" { file.modified } else { file.created };
                let age = (now - at) as f64 / 86_400_000.0;
                if self.op == "within" { age <= days } else { age > days }
            }),
            _ => false,
        }
    }

    /// Vergleicht einen Tag mit einem Zeitraum oder einer Anzahl von Tagen.
    fn compare_day(&self, day: &str, now: i64) -> bool {
        let shifted = |days: f64| letter::day_of(now + (days * 86_400_000.0) as i64);
        match (self.op.as_str(), &self.span, self.number) {
            ("year" | "is", Some((from, to)), _) => (from.as_str()..=to.as_str()).contains(&day),
            ("from", Some((from, _)), _) => day >= from.as_str(),
            ("until", Some((_, to)), _) => day <= to.as_str(),
            ("within", _, Some(days)) => day >= shifted(-days).as_str() && day <= shifted(0.0).as_str(),
            ("older", _, Some(days)) => day < shifted(-days).as_str(),
            ("soon", _, Some(days)) => day >= shifted(0.0).as_str() && day <= shifted(days).as_str(),
            _ => false,
        }
    }

    fn compare(&self, value: &str) -> bool {
        match self.op.as_str() {
            "contains" => value.contains(&self.text),
            "not_contains" => !value.contains(&self.text),
            "is" => value == self.text,
            "starts" => value.starts_with(&self.text),
            "ends" => value.ends_with(&self.text),
            _ => false,
        }
    }
}

pub struct PreparedRule<'a> {
    pub rule: &'a Rule,
    conditions: Vec<Prepared>,
}

impl<'a> PreparedRule<'a> {
    pub fn new(rule: &'a Rule, content: &dyn Fn(&str) -> HashSet<i64>, fields: &HashMap<i64, Field>) -> Self {
        PreparedRule { rule, conditions: rule.conditions.iter().map(|c| Prepared::new(c, content, fields)).collect() }
    }

    pub fn matches(&self, file: &File, now: i64) -> bool {
        if self.conditions.is_empty() {
            false
        } else if self.rule.any {
            self.conditions.iter().any(|c| c.matches(file, now))
        } else {
            self.conditions.iter().all(|c| c.matches(file, now))
        }
    }
}

/// Führt Regeln und manuelle Angaben zusammen. Das Ergebnis lebt nur im Speicher:
/// Wird eine Regel geändert oder gelöscht, verschwindet auch ihre Wirkung.
pub fn evaluate(file: File, manual: Option<&Manual>, rules: &[PreparedRule], targets: &Targets, now: i64) -> Item {
    let mut item = Item { file, ..Default::default() };
    for prepared in rules {
        if !prepared.matches(&item.file, now) {
            continue;
        }
        item.rules.push(prepared.rule.id);
        for action in &prepared.rule.actions {
            match (action.kind.as_str(), action.target) {
                ("favorite", _) => item.favorite = true,
                ("archive", _) => item.propose = true,
                ("tag", Some(id)) if targets.tags.contains_key(&id) => { item.rule_tags.insert(id); }
                ("folder", Some(id)) if targets.folders.contains(&id) => { item.rule_folders.insert(id); }
                // Die oberste passende Regel gewinnt.
                ("category", Some(id)) if item.category.is_none() && targets.categories.contains_key(&id) => {
                    item.category = Some(id);
                    item.category_by_rule = true;
                }
                _ => {}
            }
        }
    }
    item.tags = item.rule_tags.clone();
    item.folders = item.rule_folders.clone();
    if let Some(manual) = manual {
        apply(&mut item.tags, &manual.tags);
        apply(&mut item.folders, &manual.folders);
        if manual.category_manual {
            item.category = manual.category;
            item.category_by_rule = false;
        }
        if let Some(favorite) = manual.favorite {
            item.favorite = favorite;
        }
        item.note = manual.note.clone();
        item.due = manual.due.clone();
        item.due_done = manual.due_done;
    }
    let mut words = String::new();
    for word in item.category.iter().filter_map(|id| targets.categories.get(id))
        .chain(item.tags.iter().filter_map(|id| targets.tags.get(id)))
        .chain([&item.note]).chain(item.file.invoice.iter().filter_map(|bill| bill.number.as_ref())).chain(&item.file.sender)
        .chain(item.file.fields.iter().filter(|(id, _)| targets.fields.get(id).is_some_and(|field| field.kind == "text")).map(|(_, value)| value)) {
        words.push('\n');
        words.push_str(word);
    }
    let folder = crate::file_name(&item.file.fold_dir);
    item.haystack = format!("{}\n{}{}", item.file.fold_name, folder, fold(&words));
    item
}

fn apply(set: &mut BTreeSet<i64>, manual: &[(i64, i64)]) {
    for (id, state) in manual {
        if *state > 0 { set.insert(*id); } else { set.remove(id); }
    }
}
