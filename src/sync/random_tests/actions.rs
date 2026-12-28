//! One random thing a person does in the terminal, the CLI, the desktop or
//! the browser. Uses the functions behind those clients.
use super::*;
use crate::db::{ClipboardMeal, DiaryPaste, WaterChange};
use crate::desktop::dispatch;
use crate::food::ClipboardEntry;

pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66)
    }

    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub(super) fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub(super) fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }
}

pub(super) enum Undo {
    Entries(Vec<i64>),
    Paste(DiaryPaste),
    Water(WaterChange),
    Cut(NaiveDate, Vec<i64>, Vec<(ClipboardMeal, i32)>),
}

pub(super) struct Person {
    pub rng: Rng,
    pub days: Vec<NaiveDate>,
    /// Makes most values unique, so a lost one can't go unnoticed.
    pub count: i64,
    pub catalog: Vec<i64>,
}

pub(super) const MEALS: [&str; 7] = [
    "Snack",
    "Tea & <b>toast</b>",
    "Zweites Frühstück",
    "夜食 🍜",
    "Post-workout",
    "snack",
    "Brunch 2",
];

/// What happened, and whether the app did it without being asked.
pub(super) type Done = (String, bool);

impl Person {
    pub(super) fn unique(&mut self) -> i64 {
        self.count += 1;
        self.count
    }

    // Amounts with long binary fractions as well as round ones.
    fn amount(&mut self) -> f64 {
        let n = self.unique() as f64;
        match self.rng.below(5) {
            0 => n,
            1 => n / 3.0,
            2 => n * 0.1 + 0.2,
            3 => n + 1e-9,
            _ => n * 1.5,
        }
    }

    // Sometimes a value that somebody has entered before, so that going
    // back to an earlier value is also covered.
    fn text(&mut self) -> String {
        if self.rng.chance(35) {
            format!("Same text {}", self.rng.below(3))
        } else {
            let n = self.unique();
            let tail = ["", "\nSecond line", " é ∅ \"quoted\" \\", " <&> 🥑"];
            format!("Text {n}{}", self.rng.pick(&tail).unwrap())
        }
    }

    pub(super) fn eat(
        &mut self,
        db: &Database,
        day: NaiveDate,
        meal: &str,
        food: i64,
    ) -> Result<i64> {
        let grams = self.amount();
        let unit = self.rng.pick(&[None, Some("cup"), Some("½ slice")]);
        db.add_diary_entry(day, meal, food, grams / 7.0, *unit.unwrap(), grams)
    }

    pub(super) fn drink(
        &mut self,
        db: &mut Database,
        undo: &mut Vec<Undo>,
        day: NaiveDate,
    ) -> Result<Done> {
        // Two people can drink the same amount.
        let ml = match self.unique() {
            n if n % 2 == 0 => 250,
            n => i32::try_from(100 + n)?,
        };
        match self.rng.below(3) {
            0 => drop(db.log_water(day, ml)?),
            1 => undo.push(Undo::Water(db.change_water(day, ml)?)),
            _ => drop(dispatch(db, "addWater", json!([day.to_string(), ml]))?),
        }
        Ok((format!("water {ml} on {day}"), false))
    }

    pub(super) fn act(&mut self, db: &mut Database, undo: &mut Vec<Undo>) -> Result<Done> {
        let day = *self.rng.pick(&self.days.clone()).unwrap();
        let other = *self.rng.pick(&self.days.clone()).unwrap();
        let date = day.to_string();
        let entries = db.get_diary_entries(day)?;
        let meals = db.get_daily_meals(day)?;
        let meal = self.rng.pick(&meals).cloned().unwrap_or("Lunch".into());
        let entry = self.rng.pick(&entries).cloned();
        let mut foods: Vec<i64> = db
            .conn
            .prepare(
                "SELECT id FROM foods WHERE deleted_at IS NULL AND (is_custom=1 OR is_recipe=1)
                 ORDER BY id",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        foods.extend(&self.catalog);
        let food = *self.rng.pick(&foods).context("No foods")?;
        let mut automatic = false;
        let what = match self.rng.below(62) {
            0..=6 => {
                let id = self.eat(db, day, &meal, food)?;
                format!("add entry {id} to {day} {meal}")
            }
            7 => {
                let kcal = 1.0 + self.rng.below(900) as f64;
                dispatch(
                    db,
                    "addQuickCalories",
                    json!([{"date":date,"meal":meal,"kcal":kcal}]),
                )?;
                format!("quick calories on {day}")
            }
            8..=10 => {
                let e = entry.context("No entry")?;
                let grams = self.amount();
                if self.rng.chance(50) {
                    db.edit_current_serving(&e, grams / 3.0, grams, Some("g"), &e.meal)?;
                } else {
                    dispatch(
                        db,
                        "updateDiaryEntryServing",
                        json!([{
                        "id":e.id,"serving_qty":grams / 3.0,"gram_weight":grams}]),
                    )?;
                }
                format!("serving of entry {}", e.id)
            }
            11 | 12 => {
                let e = entry.context("No entry")?;
                match self.rng.below(3) {
                    0 => drop(db.move_diary_entry(e.id, &meal)?),
                    1 => drop(db.position_entry(e.id, &e.meal, &meal, self.rng.below(4))?),
                    _ => drop(dispatch(db, "moveDiaryEntry", json!([e.id, meal]))?),
                }
                format!("move entry {} to {meal}", e.id)
            }
            13 | 14 => {
                let e = entry.context("No entry")?;
                let way = ["up", "down"][self.rng.below(2)];
                dispatch(db, "reorderEntry", json!([e.id, way]))?;
                format!("reorder entry {}", e.id)
            }
            15..=17 => {
                let e = entry.context("No entry")?;
                if self.rng.chance(50) {
                    db.delete_diary_entry(e.id)?;
                    undo.push(Undo::Entries(vec![e.id]));
                } else {
                    dispatch(db, "deleteDiaryEntry", json!([e.id]))?;
                }
                format!("delete entry {}", e.id)
            }
            18 | 19 => match undo.pop() {
                Some(Undo::Entries(ids)) => {
                    db.restore_diary_entries(&ids)?;
                    format!("undo deletion of {ids:?}")
                }
                Some(Undo::Paste(paste)) => {
                    db.undo_diary_paste(&paste)?;
                    "undo paste".into()
                }
                Some(Undo::Water(change)) => {
                    db.undo_water_change(&change)?;
                    "undo water".into()
                }
                Some(Undo::Cut(day, ids, meals)) => {
                    db.restore_cut(day, &ids, &meals)?;
                    format!("undo cut on {day}")
                }
                None => anyhow::bail!("Nothing to undo"),
            },
            20..=22 => {
                let redo = self.rng.chance(30);
                let method = ["transferUndo", "transferRedo"][usize::from(redo)];
                dispatch(db, method, json!([null]))?;
                method.into()
            }
            23 => {
                let name = *self.rng.pick(&MEALS).unwrap();
                db.add_daily_meal(day, name)?;
                format!("add meal {name} to {day}")
            }
            24 => {
                let name = *self.rng.pick(&MEALS).unwrap();
                dispatch(
                    db,
                    "renameDailyMeal",
                    json!([{"date":date,"oldName":meal,"newName":name}]),
                )?;
                format!("rename {meal} to {name} on {day}")
            }
            25 | 26 => {
                let hour = self.rng.below(26);
                let time = (hour < 24).then(|| format!("{hour:02}:{:02}", self.rng.below(60)));
                dispatch(db, "setDailyMealTime", json!([date, meal, time]))?;
                format!("time {time:?} for {meal} on {day}")
            }
            27 => {
                let mut order = meals.clone();
                order.swap(self.rng.below(meals.len()), 0);
                db.set_daily_meal_order(day, &order)?;
                format!("order meals on {day}")
            }
            28 => {
                if self.rng.chance(30) {
                    db.soft_delete_meal(day, &meal)?;
                } else {
                    db.remove_daily_meal(day, &meal)?;
                }
                format!("remove {meal} from {day}")
            }
            29 | 30 => return self.drink(db, undo, day),
            31 => {
                let total = db.daily_water(day);
                ensure!(total > 1, "No water");
                match self.rng.below(3) {
                    0 => undo.push(Undo::Water(db.change_water(day, -(total.min(90)))?)),
                    1 => drop(db.undo_last_water(day)?),
                    _ => drop(dispatch(db, "setWaterTotal", json!([date, total / 2]))?),
                }
                format!("less water on {day}")
            }
            32..=34 => {
                let text = if self.rng.chance(20) {
                    String::new()
                } else {
                    self.text()
                };
                dispatch(db, "saveNote", json!([date, text]))?;
                format!("note on {day}")
            }
            35 | 36 => {
                let kg = 40.0 + self.amount() / 10.0;
                match self.rng.below(4) {
                    0 => drop(db.delete_weight(day)?),
                    1 => db.log_weight(day, kg, None)?,
                    2 => db.log_weight(day, kg, Some(&self.text()))?,
                    _ => drop(dispatch(
                        db,
                        "logWeight",
                        json!([{"date":date,"weight":kg}]),
                    )?),
                }
                format!("weight on {day}")
            }
            37 => {
                let pct = 1.0 + self.rng.below(900) as f64 / 11.0;
                match self.rng.below(3) {
                    0 => drop(db.delete_body_fat(day)?),
                    1 => db.log_body_fat(day, pct, Some(&self.text()))?,
                    _ => drop(dispatch(
                        db,
                        "logBodyFat",
                        json!([{"date":date,"bodyFatPct":pct}]),
                    )?),
                }
                format!("body fat on {day}")
            }
            38 => {
                if self.rng.chance(25) {
                    db.delete_sleep(day)?;
                } else {
                    db.log_sleep(day, self.rng.below(240) as f64 / 10.0)?;
                }
                format!("sleep on {day}")
            }
            39..=41 => self.activity(db, day)?,
            42 => {
                let meal = self.rng.chance(40).then_some(meal);
                let name = self.text().replace('\n', " ");
                dispatch(
                    db,
                    "kitchenTemplate",
                    json!([{"date":date,"name":name,"meal":meal}]),
                )?;
                format!("template from {day}")
            }
            43 | 44 => {
                let templates = db.list_day_templates()?;
                let t = self.rng.pick(&templates).context("No template")?;
                match self.rng.below(6) {
                    0 => db.delete_day_template(t.id)?,
                    1 => db.set_default_day_template(Some(t.id))?,
                    2 => db.set_default_day_template(None)?,
                    3 => drop(db.apply_day_template(t.id, day, true)?),
                    _ => drop(db.apply_day_template(t.id, day, false)?),
                }
                format!("use template {} on {day}", t.id)
            }
            45 | 46 => {
                automatic = true;
                let count = db.apply_default_for_client_day(day)?;
                format!("automatic template on {day}: {count:?}")
            }
            47 | 48 => {
                let amounts = [
                    Some(self.amount()),
                    None,
                    Some(0.0),
                    Some(1.0 / 3.0),
                    None,
                    None,
                    None,
                ];
                let code = format!("{:013}", 4_006_381_000_000i64 + self.unique());
                let code = self.rng.chance(40).then(|| gtin(&code));
                let id = db.insert_labelled_food(
                    &format!("Food {}", self.count),
                    amounts,
                    self.rng.chance(50).then_some(("slice", 37.5)),
                    code.as_deref(),
                )?;
                format!("create food {id}")
            }
            49 => {
                let mut parts = BTreeMap::new();
                for _ in 0..=self.rng.below(3) {
                    parts.insert(*self.rng.pick(&foods).unwrap(), self.amount());
                }
                let n = self.unique();
                let parts: Vec<_> = parts.into_iter().collect();
                let id = db.create_recipe(&format!("Recipe {n}"), &parts, 1.0 + n as f64 % 5.0)?;
                format!("create recipe {id} from {parts:?}")
            }
            50 | 51 => self.library(db, food)?,
            52 => {
                let nutrient = [1003, 1004, 1008, 1079][self.rng.below(4)];
                let rda = self.rng.chance(60).then(|| self.amount());
                let ul = self.rng.chance(40).then(|| self.amount());
                if self.rng.chance(10) {
                    ensure!(db.delete_all_custom_targets(), "targets");
                } else {
                    ensure!(db.set_custom_target(nutrient, rda, ul), "target");
                }
                format!("target {nutrient}")
            }
            53 => {
                let ml = 1000 + self.unique();
                dispatch(db, "setSetting", json!(["water_target_ml", ml.to_string()]))?;
                "water target".into()
            }
            54 | 55 => {
                let mut p = db.get_profile()?;
                let n = self.unique();
                match self.rng.below(6) {
                    0 => p.age = Some(20 + n as u32 % 60),
                    1 => p.height_cm = Some(150.0 + n as f64 / 7.0),
                    2 => p.calorie_target = (n % 5 != 0).then_some(1500 + n as i32),
                    3 => {
                        (p.protein_pct, p.carbs_pct, p.fat_pct) =
                            (20, 80 - n as i32 % 50, n as i32 % 50)
                    }
                    4 => p.tef_enabled = !p.tef_enabled,
                    _ => p.sex = Some(["male", "female"][n as usize % 2].into()),
                }
                db.save_profile(&p)?;
                "profile".into()
            }
            56 => {
                match self.rng.below(3) {
                    0 => drop(db.copy_day(day, other)?),
                    1 => drop(db.clone_day(day, other)?),
                    _ => drop(db.clear_day(day, Some(db.day_counts(day)?))?),
                }
                format!("copy, replace or clear {day} to {other}")
            }
            57 => {
                let names = [meal.clone()];
                let copied = db.clipboard_meals(day, &names)?;
                let items: Vec<_> = entries
                    .iter()
                    .filter(|e| e.meal == meal)
                    .map(clip)
                    .collect();
                undo.push(Undo::Paste(db.paste_diary(other, None, &copied, &items)?));
                format!("paste {meal} from {day} to {other}")
            }
            58 => {
                let copied = db.clipboard_meals(day, std::slice::from_ref(&meal))?;
                let ids: Vec<_> = entries
                    .iter()
                    .filter(|e| e.meal == meal)
                    .map(|e| e.id)
                    .collect();
                let removed = db.cut_rows(day, &ids, &copied)?;
                undo.push(Undo::Cut(day, ids, removed));
                format!("cut {meal} from {day}")
            }
            59 => {
                let source = dispatch(db, "transferDay", json!([date]))?;
                let ids: Vec<_> = entries.iter().map(|e| e.id.to_string()).collect();
                dispatch(
                    db,
                    "transferApply",
                    json!([{"source":source,"to":other.to_string(),"cut":true,
                    "meals":[],"entries":ids,"activities":[]}]),
                )?;
                format!("move all entries from {day} to {other}")
            }
            60 => {
                let global = db.get_meals()?;
                let name = *self.rng.pick(&MEALS).unwrap();
                let old = self.rng.pick(&global).context("No meals")?;
                // Only diaries from before 1.0 still change these.
                match self.rng.below(3) {
                    0 => drop(db.add_meal(name)?),
                    _ if global.len() > 1 => drop(db.remove_meal(old)?),
                    _ => (),
                }
                format!("usual meals {old} {name}")
            }
            _ => {
                db.ensure_daily_meals(day)?;
                format!("open {day} for editing")
            }
        };
        Ok((what, automatic))
    }

    fn activity(&mut self, db: &Database, day: NaiveDate) -> Result<String> {
        let all = db.daily_activities(day);
        let kcal = 10 + self.unique() as i32;
        let Some(a) = self.rng.pick(&all).filter(|_| self.rng_two()) else {
            let minutes = self.rng.chance(50).then_some(30);
            let name = format!("Walk {kcal}");
            let id = db.add_activity_full(day, &name, kcal, true, minutes.map(|_| 1), minutes)?;
            return Ok(format!("add activity {id} on {day}"));
        };
        match self.rng.below(3) {
            0 => drop(db.delete_activity(a.id)?),
            1 => db.set_activity_included(a.id, !a.included)?,
            _ => db.update_activity(a.id, &format!("Run {kcal}"), kcal, a.included)?,
        }
        Ok(format!("change activity {}", a.id))
    }

    fn rng_two(&self) -> bool {
        self.count % 2 == 0
    }

    fn library(&mut self, db: &Database, food: i64) -> Result<String> {
        let found: Option<bool> = db
            .conn
            .query_row(
                "SELECT is_recipe FROM foods WHERE id=?1 AND (is_custom=1 OR is_recipe=1)",
                [food],
                |r| r.get(0),
            )
            .optional()?;
        let recipe = found.context("A catalog food")?;
        if self.rng.chance(40) {
            dispatch(db, "kitchenRetire", json!([{"id":food,"recipe":recipe}]))?;
            return Ok(format!("retire food {food}"));
        }
        let mut item = dispatch(db, "kitchenItem", json!([{"id":food}]))?;
        item["description"] = json!(format!("Edited {}", self.unique()));
        if recipe {
            item["ingredients"][0]["grams"] = json!(self.amount());
            item["servings"] = json!(2);
        } else {
            item["nutrients"]["1008"] = json!(self.amount());
        }
        let id = dispatch(db, "kitchenSave", json!([item]))?;
        Ok(format!("edit food {food} as {id}"))
    }
}

fn clip(e: &crate::food::DiaryEntry) -> ClipboardEntry {
    ClipboardEntry {
        meal: e.meal.clone(),
        food_id: e.food_id,
        serving_qty: e.serving_qty,
        serving_unit: e.serving_unit.clone(),
        gram_weight: e.gram_weight,
    }
}

// Add the check digit of an EAN-13 to its first twelve digits.
fn gtin(digits: &str) -> String {
    let body = &digits[1..];
    let sum: u32 = body
        .bytes()
        .enumerate()
        .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    format!("{body}{}", (10 - sum % 10) % 10)
}
