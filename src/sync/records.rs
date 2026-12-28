//! Version one records. An entry keeps one identity through edits and moves.
//! Natural singletons (a day's note, weight, meal layout...) use a date key.
//! Recipe and template children belong to the parent and change together.
//!
//! A later version can add kinds of records, and fields to some of them. This
//! one can't use those. It keeps them as they came and sends them back, so
//! nobody has to update first. self-host/README.md has the rules for that.
use anyhow::{ensure, Result};
use chrono::NaiveDate;
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(super) type Records = BTreeMap<String, Record>;

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Record {
    Entry(Entry),
    Activity(Activity),
    Layout(Vec<MealSlot>),
    Water(Vec<(u32, String)>),
    Sleep(f64),
    Note(String),
    Fat(f64, Option<String>),
    Weight(f64, Option<String>),
    Food(Food),
    Template(Template),
    Applied(bool),
    Target(Option<f64>, Option<f64>),
    Setting(String),
    Profile(Profile),
    Meals(Vec<String>),
    Default(String),
    /// A kind from a later version, under its own name.
    #[serde(untagged)]
    Other(Map<String, Value>),
}

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        struct Tagged;
        impl<'de> Visitor<'de> for Tagged {
            type Value = Record;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a record under the name of its kind")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Record, A::Error> {
                let kind: String = map
                    .next_key()?
                    .ok_or_else(|| A::Error::custom("empty record"))?;
                let record = match kind.as_str() {
                    "entry" => Record::Entry(map.next_value()?),
                    "activity" => Record::Activity(map.next_value()?),
                    "layout" => Record::Layout(map.next_value()?),
                    "water" => Record::Water(map.next_value()?),
                    "sleep" => Record::Sleep(map.next_value()?),
                    "note" => Record::Note(map.next_value()?),
                    "fat" => {
                        let (pct, note) = map.next_value()?;
                        Record::Fat(pct, note)
                    }
                    "weight" => {
                        let (kg, note) = map.next_value()?;
                        Record::Weight(kg, note)
                    }
                    "food" => Record::Food(map.next_value()?),
                    "template" => Record::Template(map.next_value()?),
                    "applied" => Record::Applied(map.next_value()?),
                    "target" => {
                        let (goal, limit) = map.next_value()?;
                        Record::Target(goal, limit)
                    }
                    "setting" => Record::Setting(map.next_value()?),
                    "profile" => Record::Profile(map.next_value()?),
                    "meals" => Record::Meals(map.next_value()?),
                    "default" => Record::Default(map.next_value()?),
                    _ => {
                        let mut value = map.next_value()?;
                        whole_numbers(&mut value);
                        Record::Other(Map::from_iter([(kind, value)]))
                    }
                };
                match map.next_key::<String>()? {
                    None => Ok(record),
                    Some(_) => Err(A::Error::custom("a record has one kind")),
                }
            }
        }
        source.deserialize_map(Tagged)
    }
}

/// Whether this version knows what a record with this key means. If it does,
/// the record has to be right in every detail.
pub(super) fn understood(key: &str) -> bool {
    matches!(
        key.split_once('/').map_or(key, |(kind, _)| kind),
        "entry"
            | "activity"
            | "layout"
            | "water"
            | "sleep"
            | "note"
            | "fat"
            | "weight"
            | "food"
            | "template"
            | "applied"
            | "target"
            | "setting"
            | "profile"
            | "meals"
            | "default"
    )
}

/// A phone writes 1.0 as 1. That is no change.
fn whole_numbers(value: &mut Value) {
    match value {
        Value::Number(n) if n.is_f64() => {
            if let Some(x) = n
                .as_f64()
                .filter(|x| x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0)
            {
                *value = (x as i64).into();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(whole_numbers),
        Value::Object(all) => all.values_mut().for_each(whole_numbers),
        _ => (),
    }
}

/// Fields that a later version added to a record.
#[derive(Serialize, Debug, Clone, Default, PartialEq)]
#[serde(transparent)]
pub(super) struct Extra(pub Map<String, Value>);

impl<'de> Deserialize<'de> for Extra {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        let mut fields = Map::deserialize(source)?;
        fields.values_mut().for_each(whole_numbers);
        Ok(Self(fields))
    }
}

// Preserve the original string for ordinary slots. A slot carrying a time
// serializes as [name, time], which an older peer must reject rather than
// accept and silently lose the time on its next reorder.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub(super) enum MealSlot {
    Untimed(String),
    Timed(String, String),
}

impl MealSlot {
    pub(super) fn fields(&self) -> (&str, Option<&str>) {
        match self {
            Self::Untimed(name) => (name, None),
            Self::Timed(name, time) => (name, Some(time)),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FoodRef {
    Custom(String),
    Catalog {
        source: String,
        id: String,
        facts: String,
        /// Diagnostic only. Localized names must never change the food's
        /// identity, force an upload or stand in for matching nutrients.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

impl FoodRef {
    fn identity(&self) -> (Option<&str>, &str, &str) {
        match self {
            Self::Custom(id) => (None, id, ""),
            Self::Catalog {
                source, id, facts, ..
            } => (Some(source), id, facts),
        }
    }
}

impl PartialEq for FoodRef {
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

impl std::hash::Hash for FoodRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Food {
    /// Set only for recipes whose serving weight follows the ingredients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servings: Option<f64>,
    /// Finished batch mass, when a recipe was weighed after cooking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_grams: Option<f64>,
    pub description: String,
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gtin: Option<String>,
    pub recipe: bool,
    pub created_at: Option<String>,
    pub retired: bool,
    pub nutrients: Vec<(i64, String, String, f64)>,
    pub portions: Vec<(f64, String, f64, Option<String>)>,
    pub ingredients: Vec<(FoodRef, f64, i64)>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub meal: String,
    pub food: FoodRef,
    pub quantity: f64,
    pub unit: Option<String>,
    pub grams: f64,
    pub order: i64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Entry {
    pub date: String,
    pub created_at: String,
    pub item: Item,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Template {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub name: String,
    pub created_at: String,
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Activity {
    pub date: String,
    pub name: String,
    pub kcal: i32,
    pub included: bool,
    pub order: i64,
    pub created_at: String,
    pub catalog_id: Option<i64>,
    pub duration_minutes: Option<i64>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub(super) struct Profile {
    pub age: Option<u32>,
    pub sex: Option<String>,
    pub height_cm: Option<f64>,
    pub weight_kg: Option<f64>,
    pub activity_level: Option<String>,
    pub calorie_target: Option<i32>,
    pub protein_pct: Option<i32>,
    pub carbs_pct: Option<i32>,
    pub fat_pct: Option<i32>,
    pub nutrition_mode: Option<String>,
    pub multiplier: Option<f64>,
    pub additional_activity_kcal: Option<f64>,
    pub weight_goal_kg_per_week: Option<f64>,
    pub tef_enabled: Option<bool>,
    #[serde(flatten)]
    pub extra: Extra,
}

pub(super) fn valid_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| !id.is_nil() && id.to_string() == s)
}

fn date(s: &str) -> bool {
    s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok_and(|d| d.to_string() == s)
}

fn names(items: &[String]) -> bool {
    !items.is_empty()
        && items.iter().all(|name| !name.trim().is_empty())
        && items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

fn positive(n: f64) -> bool {
    n.is_finite() && n > 0.0
}

fn valid_item(item: &Item) -> bool {
    !item.meal.trim().is_empty() && positive(item.quantity) && positive(item.grams)
}

pub(super) fn references(record: &Record, mut visit: impl FnMut(&FoodRef)) {
    match record {
        Record::Entry(e) => visit(&e.item.food),
        Record::Template(t) => t.items.iter().for_each(|i| visit(&i.food)),
        Record::Food(f) => f.ingredients.iter().for_each(|i| visit(&i.0)),
        _ => (),
    }
}

pub(super) fn references_mut(record: &mut Record, mut visit: impl FnMut(&mut FoodRef)) {
    match record {
        Record::Entry(e) => visit(&mut e.item.food),
        Record::Template(t) => t.items.iter_mut().for_each(|i| visit(&mut i.food)),
        Record::Food(f) => f.ingredients.iter_mut().for_each(|i| visit(&mut i.0)),
        _ => (),
    }
}

/// Whatever a food is to a later version, it names one by its key.
pub(super) fn mentions(record: &Record, visit: &mut impl FnMut(&str)) {
    fn search(value: &Value, visit: &mut impl FnMut(&str)) {
        let mut text = |s: &str| {
            if s.strip_prefix("food/").is_some_and(valid_id) {
                visit(s);
            }
        };
        match value {
            Value::String(s) => text(s),
            Value::Array(all) => all.iter().for_each(|v| search(v, visit)),
            Value::Object(all) => {
                all.keys().for_each(|name| text(name));
                all.values().for_each(|v| search(v, visit));
            }
            _ => (),
        }
    }
    if let Record::Other(fields) = record {
        fields.values().for_each(|v| search(v, visit));
    }
    for extra in record.extras() {
        extra.0.values().for_each(|v| search(v, visit));
    }
}

// Only keep previously retired custom foods while something still needs their
// facts. An offline entry can be created while another client retires a recipe.
// Walk the ingredients too, including those of a retired nested recipe.
// Whoever kept a meal had its food, so the first of the sources that still has
// it knows the facts that this meal was logged with.
pub(super) fn preserve_history(
    sources: &[&Records],
    remote: &Records,
    merged: &mut Records,
) -> Result<()> {
    let mut needed = BTreeSet::new();
    let mut pending = Vec::new();
    let enqueue = |record: &Record, merged: &Records, pending: &mut Vec<String>| {
        references(record, |r| {
            if let FoodRef::Custom(key) = r {
                pending.push(key.clone());
            }
        });
        // A later version can take such a food away itself.
        mentions(record, &mut |key| {
            if merged.contains_key(key) || remote.contains_key(key) {
                pending.push(key.to_owned());
            }
        });
    };
    for record in merged.values() {
        if !matches!(record, Record::Food(f) if f.retired) {
            enqueue(record, merged, &mut pending);
        }
    }
    while let Some(key) = pending.pop() {
        if !needed.insert(key.clone()) {
            continue;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = merged.entry(key.clone()) {
            let Some(Record::Food(food)) = sources.iter().find_map(|from| from.get(&key)) else {
                anyhow::bail!("A synced food is missing. Your diary is unchanged.");
            };
            let mut food = food.clone();
            food.retired = true;
            slot.insert(Record::Food(food));
        }
        enqueue(&merged[&key], merged, &mut pending);
    }
    merged.retain(
        |key, value| !matches!(value, Record::Food(f) if f.retired && !needed.contains(key)),
    );
    Ok(())
}

// Invalid labels and record keys can include the very characters that made
// validation fail. Never echo those to the terminal or include note contents.
pub(super) fn label(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(80).collect()
}

impl Record {
    /// Where a later version can have added fields.
    pub(super) fn extras(&self) -> Vec<&Extra> {
        match self {
            Self::Entry(e) => vec![&e.extra, &e.item.extra],
            Self::Activity(a) => vec![&a.extra],
            Self::Food(f) => vec![&f.extra],
            Self::Template(t) => vec![&t.extra],
            Self::Profile(p) => vec![&p.extra],
            _ => vec![],
        }
    }

    pub(super) fn extras_mut(&mut self) -> Vec<&mut Extra> {
        match self {
            Self::Entry(e) => vec![&mut e.extra, &mut e.item.extra],
            Self::Activity(a) => vec![&mut a.extra],
            Self::Food(f) => vec![&mut f.extra],
            Self::Template(t) => vec![&mut t.extra],
            Self::Profile(p) => vec![&mut p.extra],
            _ => vec![],
        }
    }

    /// The record as this version knows it, and the fields it doesn't.
    pub(super) fn split(&self) -> (Self, Vec<Extra>) {
        let mut known = self.clone();
        let extras = known.extras_mut().into_iter().map(std::mem::take);
        let extras = extras.collect();
        (known, extras)
    }

    /// Everything here that this version has no place for, in the same shape
    /// as the record: {"entry": {"added": 1, "item": {"added": 2}}}
    pub(super) fn unused(&self) -> Map<String, Value> {
        if let Self::Other(all) = self {
            return all.clone();
        }
        let mut extras = self.extras().into_iter();
        let mut fields = extras.next().cloned().unwrap_or_default().0;
        if let Some(Extra(item)) = extras.next().filter(|item| !item.0.is_empty()) {
            fields.insert("item".into(), Value::Object(item.clone()));
        }
        let kind = match self {
            _ if fields.is_empty() => return Map::new(),
            Self::Entry(_) => "entry",
            Self::Activity(_) => "activity",
            Self::Food(_) => "food",
            Self::Template(_) => "template",
            _ => "profile",
        };
        Map::from_iter([(kind.into(), Value::Object(fields))])
    }

    /// Put back what `unused` took from a record with the same key.
    pub(super) fn reuse(&mut self, unused: Map<String, Value>) {
        let Some((_, Value::Object(mut fields))) = unused.into_iter().next() else {
            return;
        };
        let mut extras = self.extras_mut();
        if extras.len() == 2 {
            if let Some(Value::Object(item)) = fields.remove("item") {
                *extras[1] = Extra(item);
            }
        }
        if let Some(first) = extras.first_mut() {
            **first = Extra(fields);
        }
    }

    pub(super) fn subject(&self, key: &str) -> String {
        match self {
            Self::Entry(e) => format!("entry on {} ({})", label(&e.date), label(&e.item.meal)),
            Self::Activity(a) => format!("activity on {} ({})", label(&a.date), label(&a.name)),
            Self::Food(f) => format!("food {}", label(&f.description)),
            Self::Template(t) => format!("template {}", label(&t.name)),
            _ => label(key),
        }
    }
}

fn safe_text(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::String(s) => crate::db::valid_text(s),
        Value::Array(v) => v.iter().all(safe_text),
        Value::Object(v) => v
            .iter()
            .all(|(name, v)| crate::db::valid_text(name) && safe_text(v)),
        _ => true,
    }
}

pub(super) fn validate(records: &Records) -> Result<()> {
    use Record::*;
    let mut catalogs = BTreeMap::new();
    for (key, rec) in records {
        let (kind, id) = key.split_once('/').unwrap_or((key, ""));
        let valid = match rec {
            Entry(e) => kind == "entry" && valid_id(id) && date(&e.date) && valid_item(&e.item),
            Activity(a) => {
                kind == "activity"
                    && valid_id(id)
                    && date(&a.date)
                    && a.kcal >= 0
                    && a.duration_minutes.is_none_or(|n| n >= 0)
            }
            Layout(v) => {
                let mut seen = BTreeSet::new();
                kind == "layout"
                    && date(id)
                    && !v.is_empty()
                    && v.iter().all(|slot| {
                        let (name, time) = slot.fields();
                        !name.trim().is_empty()
                            && seen.insert(name)
                            && time.is_none_or(crate::db::valid_meal_time)
                    })
            }
            Water(v) => {
                kind == "water"
                    && date(id)
                    && !v.is_empty()
                    && v.iter().all(|(ml, _)| *ml <= i32::MAX as u32)
            }
            Sleep(h) => kind == "sleep" && date(id) && (0.0..=24.0).contains(h),
            Note(_) => kind == "note" && date(id),
            Fat(n, _) => kind == "fat" && date(id) && (0.0..=100.0).contains(n),
            Weight(n, _) => kind == "weight" && date(id) && positive(*n),
            Food(f) => {
                kind == "food"
                    && valid_id(id)
                    && !f.description.trim().is_empty()
                    && f.gtin.as_deref().is_none_or(|code| {
                        !f.recipe && crate::barcode::normalize(code).as_deref() == Some(code)
                    })
                    && f.servings.is_none_or(|n| f.recipe && positive(n))
                    && f.yield_grams
                        .is_none_or(|n| f.recipe && f.servings.is_none() && positive(n))
                    && f.nutrients.iter().all(|n| n.3.is_finite() && n.3 >= 0.0)
                    && f.portions
                        .iter()
                        .all(|(qty, _, g, _)| positive(*qty) && positive(*g))
                    && f.ingredients.iter().all(|(_, g, _)| positive(*g))
            }
            Template(t) => {
                kind == "template"
                    && valid_id(id)
                    && matches!(t.kind.as_deref(), None | Some("meal" | "day"))
                    && (t.kind.as_deref() != Some("meal")
                        || t.items.iter().all(|i| i.meal == t.items[0].meal))
                    && t.items
                        .iter()
                        // A template's own list has no place for more fields.
                        .all(|i| valid_item(i) && i.extra == Extra::default())
            }
            Applied(v) => kind == "applied" && date(id) && *v,
            Target(a, b) => {
                kind == "target"
                    && id.parse::<i64>().is_ok_and(|n| n.to_string() == id)
                    && a.iter().chain(b).all(|v| v.is_finite() && *v >= 0.0)
            }
            Setting(v) => key == "setting/water_target_ml" && v.parse::<u32>().is_ok(),
            Profile(p) => {
                key == "profile"
                    && [
                        p.height_cm,
                        p.weight_kg,
                        p.multiplier,
                        p.additional_activity_kcal,
                        p.weight_goal_kg_per_week,
                    ]
                    .into_iter()
                    .flatten()
                    .all(f64::is_finite)
            }
            Meals(v) => key == "meals" && names(v) && v != crate::food::DEFAULT_MEALS,
            Default(s) => key == "default" && matches!(records.get(s), Some(Template(_))),
            Other(fields) => {
                !understood(key) && fields.contains_key(kind) && crate::db::valid_text(key)
            }
        };
        ensure!(
            valid && safe_text(&serde_json::to_value(rec)?),
            "Invalid sync record for {}. Check its values and text.",
            rec.subject(key)
        );
        let mut complete = true;
        references(rec, |r| {
            complete &= match r {
                FoodRef::Custom(k) => k != key && matches!(records.get(k), Some(Food(_))),
                FoodRef::Catalog {
                    source,
                    id,
                    facts,
                    label,
                } => {
                    !source.is_empty()
                        && !id.is_empty()
                        && label.as_ref().is_none_or(|s| s.chars().nth(80).is_none())
                        && facts.len() == 64
                        && facts
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                        && catalogs
                            .entry((source.clone(), id.clone()))
                            .or_insert_with(|| facts.clone())
                            == facts
                }
            }
        });
        ensure!(
            complete,
            "Missing food or inconsistent nutrition facts for {}. Check both catalogs.",
            rec.subject(key)
        );
    }
    Ok(())
}
