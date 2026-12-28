//! Conservative three-way merge. A jointly meaningful group (e.g. food
//! identity, quantity, unit and grams) always comes from the same version.
use super::records::{Extra, Record};
use serde_json::Map;

pub(super) fn pick<'a, T: PartialEq>(base: &T, local: &'a T, remote: &'a T) -> Option<&'a T> {
    if local == remote || remote == base {
        Some(local)
    } else if local == base {
        Some(remote)
    } else {
        None
    }
}

/// Two devices can import the same export before they share a diary. Version
/// 0.6.1 gave each row the time of its import and left out the minutes of an
/// activity. Keep the earliest time and the known minutes. Nobody can clear
/// the minutes of an activity, so none means unknown. The same goes for a
/// field that only one of them has, because the other is an earlier version.
pub(super) fn same_row(local: Option<&Record>, remote: Option<&Record>) -> Option<Record> {
    let ((mut result, ours), (other, theirs)) = (local?.split(), remote?.split());
    if result != other {
        result = same_known_row(result, other)?;
    }
    for (all, (l, r)) in result
        .extras_mut()
        .into_iter()
        .zip(ours.iter().zip(&theirs))
    {
        let mut shared = l.0.iter().filter_map(|(name, v)| Some((v, r.0.get(name)?)));
        if shared.any(|(l, r)| l != r) {
            return None;
        }
        all.0.extend(l.0.clone());
        all.0.extend(r.0.clone());
    }
    Some(result)
}

fn same_known_row(mut result: Record, mut other: Record) -> Option<Record> {
    use Record::*;
    match (&mut result, &mut other) {
        (Entry(l), Entry(r)) => {
            l.created_at = l.created_at.clone().min(r.created_at.clone());
            r.created_at.clone_from(&l.created_at);
        }
        (Activity(l), Activity(r)) => {
            l.created_at = l.created_at.clone().min(r.created_at.clone());
            r.created_at.clone_from(&l.created_at);
            (l.duration_minutes, r.duration_minutes) = (
                l.duration_minutes.or(r.duration_minutes),
                r.duration_minutes.or(l.duration_minutes),
            );
        }
        (Food(l), Food(r)) => {
            let times = [l.created_at.take(), r.created_at.take()];
            l.created_at = times.into_iter().flatten().min();
            r.created_at.clone_from(&l.created_at);
        }
        _ => return None,
    }
    (result == other).then_some(result)
}

/// An app that doesn't know a field sends back the one it got. So the fields
/// that a later version added are independent of all others.
fn merge_extra([base, local, remote]: [&Extra; 3], choose: bool) -> Option<Extra> {
    let mut all = Map::new();
    for name in [base, local, remote].iter().flat_map(|side| side.0.keys()) {
        let [b, l, r] = [base, local, remote].map(|side| side.0.get(name));
        let value = pick(&b, &l, &r).or(choose.then_some(&l))?;
        if let Some(value) = value {
            all.insert(name.clone(), (*value).clone());
        }
    }
    Some(Extra(all))
}

/// A person chose this copy over the other one, for what they saw of it. That
/// says nothing about the fields that this version doesn't know.
pub(super) fn chosen(base: Option<&Record>, chosen: &Record, other: &Record) -> Record {
    let none = Extra::default();
    let (was, theirs) = (base.map(Record::extras).unwrap_or_default(), other.extras());
    let mut result = chosen.clone();
    for (i, extra) in result.extras_mut().into_iter().enumerate() {
        let was = was.get(i).copied().unwrap_or(&none);
        if let Some(theirs) = theirs.get(i) {
            *extra = merge_extra([was, extra, theirs], true).unwrap_or_default();
        }
    }
    result
}

pub(super) fn merge(
    base: Option<&Record>,
    local: Option<&Record>,
    remote: Option<&Record>,
) -> Option<Record> {
    let [(b, was), (l, ours), (r, theirs)] = [base?.split(), local?.split(), remote?.split()];
    let mut result = match pick(&b, &l, &r) {
        Some(same) => same.clone(),
        None => merge_known(&b, &l, &r)?,
    };
    for (i, extra) in result.extras_mut().into_iter().enumerate() {
        *extra = merge_extra([was.get(i)?, ours.get(i)?, theirs.get(i)?], false)?;
    }
    Some(result)
}

fn merge_known(base: &Record, local: &Record, remote: &Record) -> Option<Record> {
    use Record::*;
    match (base, local, remote) {
        // A phone can recover a legacy recipe's finished weight just as
        // another client retires that version. Keep it retired with its
        // weight. Any other change, including ingredients, needs review.
        (Food(b), Food(l), Food(r))
            if b.recipe
                && !b.retired
                && b.servings.is_none()
                && b.yield_grams.is_none()
                && l.retired != r.retired =>
        {
            let (retired, filled) = if l.retired { (l, r) } else { (r, l) };
            let mut expected = b.clone();
            expected.retired = true;
            if retired != &expected {
                return None;
            }
            expected.retired = false;
            expected.yield_grams = Some(filled.yield_grams.filter(|g| g.is_finite() && *g > 0.0)?);
            if filled != &expected {
                return None;
            }
            expected.retired = true;
            Some(Food(expected))
        }
        (Entry(b), Entry(l), Entry(r)) => {
            let position =
                |e: &super::records::Entry| (e.date.clone(), e.item.meal.clone(), e.item.order);
            let serving = |e: &super::records::Entry| {
                (
                    e.item.food.clone(),
                    e.item.quantity,
                    e.item.unit.clone(),
                    e.item.grams,
                )
            };
            let mut result = b.clone();
            (result.date, result.item.meal, result.item.order) =
                pick(&position(b), &position(l), &position(r))?.clone();
            (
                result.item.food,
                result.item.quantity,
                result.item.unit,
                result.item.grams,
            ) = pick(&serving(b), &serving(l), &serving(r))?.clone();
            result.created_at = pick(&b.created_at, &l.created_at, &r.created_at)?.clone();
            Some(Entry(result))
        }
        (Activity(b), Activity(l), Activity(r)) => {
            let position = |a: &super::records::Activity| (a.date.clone(), a.order);
            let detail = |a: &super::records::Activity| {
                (a.name.clone(), a.kcal, a.catalog_id, a.duration_minutes)
            };
            let mut result = b.clone();
            (result.date, result.order) = pick(&position(b), &position(l), &position(r))?.clone();
            (
                result.name,
                result.kcal,
                result.catalog_id,
                result.duration_minutes,
            ) = pick(&detail(b), &detail(l), &detail(r))?.clone();
            result.included = *pick(&b.included, &l.included, &r.included)?;
            result.created_at = pick(&b.created_at, &l.created_at, &r.created_at)?.clone();
            Some(Activity(result))
        }
        (Profile(b), Profile(l), Profile(r)) => {
            let macros = |p: &super::records::Profile| (p.protein_pct, p.carbs_pct, p.fat_pct);
            let activity = |p: &super::records::Profile| (p.activity_level.clone(), p.multiplier);
            let (protein_pct, carbs_pct, fat_pct) = *pick(&macros(b), &macros(l), &macros(r))?;
            let (activity_level, multiplier) =
                pick(&activity(b), &activity(l), &activity(r))?.clone();
            Some(Profile(super::records::Profile {
                age: *pick(&b.age, &l.age, &r.age)?,
                sex: pick(&b.sex, &l.sex, &r.sex)?.clone(),
                height_cm: *pick(&b.height_cm, &l.height_cm, &r.height_cm)?,
                weight_kg: *pick(&b.weight_kg, &l.weight_kg, &r.weight_kg)?,
                activity_level,
                calorie_target: *pick(&b.calorie_target, &l.calorie_target, &r.calorie_target)?,
                protein_pct,
                carbs_pct,
                fat_pct,
                nutrition_mode: pick(&b.nutrition_mode, &l.nutrition_mode, &r.nutrition_mode)?
                    .clone(),
                multiplier,
                additional_activity_kcal: *pick(
                    &b.additional_activity_kcal,
                    &l.additional_activity_kcal,
                    &r.additional_activity_kcal,
                )?,
                weight_goal_kg_per_week: *pick(
                    &b.weight_goal_kg_per_week,
                    &l.weight_goal_kg_per_week,
                    &r.weight_goal_kg_per_week,
                )?,
                tef_enabled: *pick(&b.tef_enabled, &l.tef_enabled, &r.tef_enabled)?,
                extra: Extra::default(),
            }))
        }
        (Weight(b, bn), Weight(l, ln), Weight(r, rn)) => {
            Some(Weight(*pick(b, l, r)?, pick(bn, ln, rn)?.clone()))
        }
        (Fat(b, bn), Fat(l, ln), Fat(r, rn)) => {
            Some(Fat(*pick(b, l, r)?, pick(bn, ln, rn)?.clone()))
        }
        _ => None,
    }
}
