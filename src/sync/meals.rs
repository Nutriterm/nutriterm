//! Join the meals that two devices each added to the same day. A day where
//! someone may have renamed, removed or moved one still needs a decision.
use super::records::{MealSlot, Record, Records};
use super::{entry_slot, independent::pick};
use crate::food::DEFAULT_MEALS;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A phone reads no day with more meals.
const MOST: usize = 10_000;

fn names(slots: &[MealSlot]) -> Vec<&str> {
    slots.iter().map(|slot| slot.fields().0).collect()
}

fn times(slots: &[MealSlot]) -> HashMap<&str, Option<&str>> {
    slots.iter().map(MealSlot::fields).collect()
}

/// All of these meals, in this order. There can be others in between.
fn keeps<'a>(meals: &[&str], mut first: impl Iterator<Item = &'a str>) -> bool {
    let mut meals = meals.iter();
    first.all(|name| meals.any(|meal| *meal == name))
}

/// A day that nobody saved before starts with the usual meals of its device.
/// On a phone, those are always the default ones.
fn only_added(meals: &[&str], side: &Records) -> bool {
    let default = || DEFAULT_MEALS.iter().copied();
    let Some(Record::Meals(own)) = side.get("meals") else {
        return keeps(meals, default());
    };
    let own: Vec<_> = own.iter().map(String::as_str).collect();
    // With all default meals and more in the list, a missing one may have
    // been renamed.
    keeps(meals, own.iter().copied()) || (!keeps(&own, default()) && keeps(meals, default()))
}

/// The days where this device took a meal out since a sync, or moved one. That
/// still shows when that sync is no common state any more, because the server
/// was restored or put back to an older copy.
pub(super) fn taken_out<'a>(
    saved: &'a Records,
    local: &'a Records,
    remote: &'a Records,
) -> impl Iterator<Item = &'a String> {
    let days = saved.range("layout/".to_owned()..);
    days.map_while(|(key, before)| match before {
        Record::Layout(slots) => Some((key, names(slots))),
        _ => None,
    })
    .filter(|(key, before)| match (local.get(*key), remote.get(*key)) {
        (Some(Record::Layout(here)), Some(there)) => {
            local.get(*key) != Some(there) && !keeps(&names(here), before.iter().copied())
        }
        _ => false,
    })
    .map(|(key, _)| key)
}

/// Every meal of both lists. The order on each side stays, and names decide
/// what that leaves open, so the result is the same on every device.
fn ordered<'a>(left: &[&'a str], right: &[&'a str]) -> Vec<&'a str> {
    let [in_left, in_right] =
        [left, right].map(|side| side.iter().copied().collect::<HashSet<_>>());
    let mut done = HashSet::new();
    let mut all = Vec::new();
    let (mut left, mut right) = (left.iter().peekable(), right.iter().peekable());
    loop {
        while left.next_if(|name| done.contains(*name)).is_some() {}
        while right.next_if(|name| done.contains(*name)).is_some() {}
        let next = match (left.peek(), right.peek()) {
            (None, None) => return all,
            (Some(&&name), None) | (None, Some(&&name)) => name,
            // A meal that the other side has further down waits for its turn.
            (Some(&&l), Some(&&r)) => match (in_right.contains(l), in_left.contains(r)) {
                (true, false) => r,
                (false, true) => l,
                _ => l.min(r),
            },
        };
        done.insert(next);
        all.push(next);
    }
}

fn join(
    base: Option<&[MealSlot]>,
    [left, right]: [&[MealSlot]; 2],
    [local, remote]: [&Records; 2],
) -> Option<Record> {
    let [l, r] = [names(left), names(right)];
    let kept = match base {
        Some(base) => [&l, &r]
            .iter()
            .all(|side| keeps(side, names(base).into_iter())),
        None => only_added(&l, local) && only_added(&r, remote),
    };
    if !kept {
        return None;
    }
    let all = ordered(&l, &r);
    if all.len() > MOST {
        return None;
    }
    let [before, here, there] = [base.unwrap_or_default(), left, right].map(times);
    all.into_iter()
        .map(|name| {
            let time = match (here.get(name), there.get(name)) {
                (Some(l), Some(r)) => *pick(before.get(name).unwrap_or(&None), l, r)?,
                (Some(time), None) | (None, Some(time)) => *time,
                (None, None) => None,
            };
            Some(match time {
                Some(time) => MealSlot::Timed(name.to_owned(), time.to_owned()),
                None => MealSlot::Untimed(name.to_owned()),
            })
        })
        .collect::<Option<_>>()
        .map(Record::Layout)
}

/// The joined meals of every day that both sides changed, where each side only
/// added some.
pub(super) fn joined(
    base: &Records,
    local: &Records,
    remote: &Records,
    uncertain: &BTreeSet<String>,
) -> BTreeMap<String, Record> {
    let mut days = BTreeMap::new();
    for (key, left) in local.range("layout/".to_owned()..) {
        let Record::Layout(l) = left else { break };
        let (before, right) = (base.get(key), remote.get(key));
        let Some(Record::Layout(r)) = right else {
            continue;
        };
        if uncertain.contains(key) || Some(left) == right || before == Some(left) || before == right
        {
            continue;
        }
        let shared = match before {
            Some(Record::Layout(slots)) => Some(slots.as_slice()),
            _ => None,
        };
        if let Some(meals) = join(shared, [l, r], [local, remote]) {
            days.insert(key.clone(), meals);
        }
    }
    if days.is_empty() {
        return days;
    }
    // A food that one side has in a meal of its own, and the other side in
    // another, shows a renamed meal that no shared list had. If both moved it,
    // the food is a question by itself.
    let has = |side: &Records, key: &str, meal: &str| match side.get(key) {
        Some(Record::Layout(slots)) => names(slots).contains(&meal),
        _ => false,
    };
    for (key, record) in local {
        let (Some((date, here)), Some((other, there))) =
            (entry_slot(Some(record)), entry_slot(remote.get(key)))
        else {
            continue;
        };
        if date != other || here == there {
            continue;
        }
        let before = entry_slot(base.get(key));
        let layout = format!("layout/{date}");
        if before.is_none_or(|slot| slot == (date, here) || slot == (date, there))
            && days.contains_key(&layout)
            && !has(remote, &layout, here)
            && !has(local, &layout, there)
        {
            days.remove(&layout);
        }
    }
    days
}
