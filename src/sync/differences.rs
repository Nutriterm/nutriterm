//! Human-readable details for a local review only. These never go into the
//! sync snapshot or a log. The record key, not a display label, binds a choice.
use super::records::{FoodRef, Item, Record, Records};
use super::Difference;
use chrono::{Datelike, Local, NaiveDate};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

fn food(db: &Connection, records: &Records, reference: &FoodRef) -> String {
    match reference {
        FoodRef::Custom(key) => match records.get(key) {
            Some(Record::Food(f)) => match &f.brand {
                Some(brand) => format!("{} · {brand}", f.description),
                None => f.description.clone(),
            },
            _ => key.clone(),
        },
        FoodRef::Catalog {
            source, id, label, ..
        } => {
            let lookup = || -> rusqlite::Result<String> {
                db.prepare_cached(&format!("SELECT f.description {}", super::store::CATALOG))?
                    .query_row([source, id], |row| row.get(0))
            };
            lookup().unwrap_or_else(|_| match label {
                Some(name) => format!("{} ({source} #{id})", super::records::label(name)),
                None => format!("{source} #{id}"),
            })
        }
    }
}

fn serving(item: &Item) -> String {
    let unit = item.unit.as_deref().unwrap_or("");
    if unit.is_empty()
        || unit == "g"
        || crate::food::terminal_weight(unit, item.quantity, item.grams)
    {
        format!("{} g", item.grams)
    } else {
        format!("{} × {} ({} g)", item.quantity, unit, item.grams)
    }
}

fn value(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "Unset".into(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(flag) => if *flag { "Yes" } else { "No" }.into(),
        serde_json::Value::Array(a) => a.iter().map(value).collect::<Vec<_>>().join(" · "),
        _ => v.to_string(),
    }
}

/// A later version can have added the field, under any name.
fn heading(field: &str) -> String {
    let mut label = super::records::label(field).replace('_', " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

fn fields(db: &Connection, records: &Records, key: &str) -> BTreeMap<String, String> {
    use Record::*;
    let mut out = BTreeMap::new();
    let Some(record) = records.get(key) else {
        return out;
    };
    match record {
        Entry(e) => {
            out.insert("Date".into(), e.date.clone());
            out.insert("Meal".into(), e.item.meal.clone());
            out.insert("Food".into(), food(db, records, &e.item.food));
            out.insert("Serving".into(), serving(&e.item));
            out.insert("Order".into(), e.item.order.to_string());
            for (name, v) in record.extras().into_iter().flat_map(|extra| &extra.0) {
                out.insert(heading(name), value(v));
            }
        }
        Weight(n, note) | Fat(n, note) => {
            out.insert(
                if matches!(record, Weight(..)) {
                    "Weight (kg)"
                } else {
                    "Body fat (%)"
                }
                .into(),
                n.to_string(),
            );
            out.insert("Note".into(), note.clone().unwrap_or_default());
        }
        Target(goal, ul) => {
            for (field, val) in [("Target", goal), ("Upper limit", ul)] {
                out.insert(
                    field.into(),
                    val.map(|n| n.to_string()).unwrap_or_else(|| "Unset".into()),
                );
            }
        }
        Default(id) => {
            let name = match records.get(id) {
                Some(Template(t)) => &t.name,
                _ => id,
            };
            out.insert("Default template".into(), name.clone());
        }
        Layout(rows) => {
            out.insert(
                "Meals".into(),
                rows.iter()
                    .map(|slot| match slot.fields() {
                        (name, Some(time)) => format!("{name} {time}"),
                        (name, None) => name.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
        }
        Water(rows) => {
            out.insert(
                "Water".into(),
                format!("{} ml", rows.iter().map(|r| u64::from(r.0)).sum::<u64>()),
            );
            out.insert(
                "Pours".into(),
                rows.iter()
                    .map(|(n, time)| format!("{n} ml · {time}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        _ => {
            let tagged = serde_json::to_value(record).expect("validated record");
            let (tag, data) = tagged.as_object().unwrap().iter().next().unwrap();
            if let Some(obj) = data.as_object() {
                for (field, v) in obj {
                    let text = match (record, field.as_str()) {
                        (Template(t), "items") => t
                            .items
                            .iter()
                            .map(|i| {
                                format!(
                                    "{} · {} · {}",
                                    i.meal,
                                    food(db, records, &i.food),
                                    serving(i)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                        (Food(f), "ingredients") => f
                            .ingredients
                            .iter()
                            .map(|(item, g, _)| format!("{} · {g} g", food(db, records, item)))
                            .collect::<Vec<_>>()
                            .join("\n"),
                        _ => value(v),
                    };
                    out.insert(heading(field), text);
                }
            } else {
                out.insert(tag.clone(), value(data));
            }
        }
    }
    out
}

/// What a person would call this record, from the copy that still has it.
pub(super) fn title(db: &Connection, local: &Records, remote: &Records, key: &str) -> String {
    let (kind, id) = key.split_once('/').unwrap_or((key, ""));
    let records = if local.contains_key(key) {
        local
    } else {
        remote
    };
    let (name, date) = match records.get(key) {
        Some(Record::Entry(e)) => {
            let food = food(db, records, &e.item.food);
            (format!("{food} · {}", e.item.meal), e.date.as_str())
        }
        Some(Record::Activity(a)) => (a.name.clone(), a.date.as_str()),
        Some(Record::Food(_)) => (food(db, records, &FoodRef::Custom(key.into())), ""),
        Some(Record::Template(t)) => (t.name.clone(), ""),
        Some(Record::Target(..)) => {
            let known = id.parse().ok().and_then(|id| match id {
                crate::nutrition::WATER => Some("Water in food"),
                id => crate::nutrition::nutrient_name(id),
            });
            let name = known.map(str::to_string).or_else(|| {
                let name = "SELECT name FROM nutrients WHERE id=?1";
                db.query_row(name, [id], |r| r.get(0)).ok()
            });
            (name.map_or("Target".into(), |n| format!("{n} target")), "")
        }
        _ => {
            let name = match kind {
                "water" => "Water",
                "weight" => "Weight",
                "fat" => "Body fat",
                "sleep" => "Sleep",
                "note" => "Note",
                "layout" => "Meals",
                "applied" => "Day template",
                "setting" => "Water goal",
                "profile" => "Profile",
                "meals" => "Default meals",
                "default" => "Default template",
                _ => "Other data",
            };
            (name.into(), id)
        }
    };
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    match date.parse::<NaiveDate>() {
        Ok(day) if day.year() == Local::now().year() => {
            format!("{name} · {}", day.format("%b %-d"))
        }
        Ok(day) => format!("{name} · {}", day.format("%b %-d, %Y")),
        Err(_) => name,
    }
}

pub(super) fn compare(
    db: &Connection,
    local: &Records,
    remote: &Records,
    key: &str,
) -> Vec<Difference> {
    let left = fields(db, local, key);
    let right = fields(db, remote, key);
    let mut diff = Vec::new();
    for field in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
        if left.get(field) == right.get(field) {
            continue;
        }
        let show = |rows: &BTreeMap<String, String>| {
            rows.get(field)
                .cloned()
                .unwrap_or_else(|| if rows.is_empty() { "Deleted" } else { "Unset" }.into())
        };
        diff.push(Difference {
            field: field.clone(),
            local: show(&left),
            remote: show(&right),
        });
    }
    let context = |r: &Records| match r.get(key) {
        Some(Record::Entry(e)) => format!(
            "{} · {} · {} · {}",
            e.date,
            e.item.meal,
            food(db, r, &e.item.food),
            serving(&e.item)
        ),
        Some(_) => title(db, r, r, key),
        None => "Deleted".into(),
    };
    if matches!(
        local.get(key).or_else(|| remote.get(key)),
        Some(
            Record::Entry(_)
                | Record::Food(_)
                | Record::Activity(_)
                | Record::Template(_)
                | Record::Target(..)
        )
    ) || diff.is_empty()
    {
        diff.insert(
            0,
            Difference {
                field: "Record".into(),
                local: context(local),
                remote: context(remote),
            },
        );
    }
    diff
}
