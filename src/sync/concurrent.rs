//! Reconstruct the common state for changes with a known origin.
use super::records::{Entry, Extra, MealSlot, Record, Records, Template};
use crate::db::automatic_entry_key;
use anyhow::{ensure, Result};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

fn layout(base: &Records, template: &Template) -> Record {
    // Match apply_template_rows. The global list gets the first positions.
    // A meal outside that list takes its first template item's sort order.
    let meals: Vec<&str> = match base.get("meals") {
        Some(Record::Meals(names)) => names.iter().map(String::as_str).collect(),
        _ => crate::food::DEFAULT_MEALS.to_vec(),
    };
    let mut positions = BTreeMap::new();
    for (i, name) in meals.into_iter().enumerate() {
        positions.insert(name, i as i64);
    }
    for item in &template.items {
        positions.entry(item.meal.as_str()).or_insert(item.order);
    }
    let mut ordered: Vec<_> = positions.into_iter().collect();
    ordered.sort_unstable_by_key(|&(name, position)| (position, name));
    Record::Layout(
        ordered
            .into_iter()
            .map(|(name, _)| MealSlot::Untimed(name.to_owned()))
            .collect(),
    )
}

// Two first visits independently generated *the same* entries. If one client
// then removed a serving, the other's untouched copy isn't a new addition.
// Manual applications use unrelated IDs and never count as evidence of a
// shared stamp. Keep any previously synced layout and actual entry baselines.
pub(super) fn automatic_base<'a>(
    base: &'a Records,
    local: &Records,
    remote: &Records,
) -> Cow<'a, Records> {
    let mut result = Cow::Borrowed(base);
    let Some(Record::Default(key)) = base.get("default") else {
        return result;
    };
    let Some(Record::Template(template)) = base.get(key) else {
        return result;
    };
    if [local, remote]
        .iter()
        .any(|side| side.get("default") != base.get("default") || side.get(key) != base.get(key))
    {
        return result;
    }
    for (marker, _) in local
        .range("applied/".to_owned()..)
        .take_while(|(key, _)| key.starts_with("applied/"))
    {
        if base.contains_key(marker) || !remote.contains_key(marker) {
            continue;
        }
        let date = &marker["applied/".len()..];
        let mut found = false;
        for (index, item) in template.items.iter().enumerate() {
            let id = automatic_entry_key(key, date, index);
            if !local.contains_key(&id) && !remote.contains_key(&id) {
                continue;
            }
            found = true;
            result.to_mut().entry(id).or_insert_with(|| {
                Record::Entry(Entry {
                    date: date.to_owned(),
                    created_at: format!("{date}T00:00:00Z"),
                    item: item.clone(),
                    extra: Extra::default(),
                })
            });
        }
        if found {
            result
                .to_mut()
                .entry(format!("layout/{date}"))
                .or_insert_with(|| layout(base, template));
        }
    }
    result
}

// The log has no pour IDs. Join only divergent appends to the same sequence.
// Two devices can have copies of the same diary, with a glass that neither had
// sent. A glass gets the time it was logged at, to a fraction of a second, so
// the same amount at the same time is the same glass. If one side has it more
// often, all of those stay. The amount alone says nothing, and neither does a
// time in whole seconds: phones may stamp all pours at noon. A deletion or
// correction still needs an explicit decision.
pub(super) fn water(
    base: Option<&Record>,
    local: Option<&Record>,
    remote: Option<&Record>,
) -> Option<Record> {
    let (Some(Record::Water(l)), Some(Record::Water(r))) = (local, remote) else {
        return None;
    };
    let b = match base {
        Some(Record::Water(rows)) => rows.as_slice(),
        None => &[],
        _ => return None,
    };
    if l.len() <= b.len() || r.len() <= b.len() || l == r || !l.starts_with(b) || !r.starts_with(b)
    {
        return None;
    }
    let mut theirs = HashMap::new();
    for pour in r[b.len()..].iter().filter(|(_, at)| at.contains('.')) {
        *theirs.entry(pour).or_insert(0) += 1;
    }
    let mut merged = r.clone();
    for pour in &l[b.len()..] {
        match theirs.get_mut(pour) {
            Some(left) if *left > 0 => *left -= 1,
            _ => merged.push(pour.clone()),
        }
    }
    Some(Record::Water(merged))
}

// Older phones could save several rows for one ingredient, while SQLite
// stores its total weight in a single row. Compare canonical records on all
// sides so the repair itself never competes with an actual recipe edit.
pub(super) fn recipes(records: &Records) -> Result<Cow<'_, Records>> {
    let mut result = Cow::Borrowed(records);
    for (key, rec) in records
        .range("food/".to_owned()..)
        .take_while(|(key, _)| key.starts_with("food/"))
    {
        let Record::Food(food) = rec else { continue };
        if food.ingredients.len() < 2 {
            continue;
        }
        let mut unique = HashMap::new();
        let mut totals = Vec::new();
        for (ingredient, grams, order) in &food.ingredients {
            ensure!(
                grams.is_finite() && *grams > 0.0,
                "Invalid ingredient in {key}."
            );
            let index = *unique.entry(ingredient).or_insert_with(|| {
                totals.push((ingredient, 0.0, *order));
                totals.len() - 1
            });
            totals[index].1 += grams;
        }
        if totals.len() < food.ingredients.len() {
            if let Some(Record::Food(f)) = result.to_mut().get_mut(key) {
                f.ingredients = totals
                    .into_iter()
                    .map(|(id, grams, order)| (id.clone(), grams, order))
                    .collect();
            }
        }
    }
    Ok(result)
}
