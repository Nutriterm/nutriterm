//! What several devices did to the same day before any of them synced: each
//! added a meal, or they imported the same export. The sync has to settle that
//! without a question, and nothing else.
use super::actions::{self, Done, Person};
use super::oracle::{self, record};
use super::*;

/// The meals of a day and their times.
type Slots<'a> = Vec<(&'a str, &'a str)>;

fn slots(text: &str) -> Slots<'_> {
    let rows = text.lines().filter_map(|row| row.split_once('\t'));
    rows.map(|(name, time)| (name, time.trim_end())).collect()
}

/// All of the first ones, in their order.
fn keeps(meals: &Slots, first: &[&str]) -> bool {
    let places = first.iter().map(|name| place(meals, name));
    let places: Option<Vec<_>> = places.collect();
    places.is_some_and(|places| places.is_sorted())
}

fn place(meals: &Slots, name: &str) -> Option<usize> {
    meals.iter().position(|meal| meal.0 == name)
}

fn time<'a>(meals: &Slots<'a>, name: &str) -> Option<&'a str> {
    Some(meals[place(meals, name)?].1)
}

/// Every meal of these lists and no others. Each has a time from one of them.
pub(super) fn has_each(lists: &[&String], all: &str) -> bool {
    let lists: Vec<_> = lists.iter().map(|text| slots(text)).collect();
    let all = slots(all);
    let known = |&(name, at): &(&str, &str)| {
        lists.iter().any(|list| time(list, name) == Some(at))
            && all.iter().filter(|meal| meal.0 == name).count() == 1
    };
    let mut names = lists.iter().flatten();
    all.iter().all(known) && names.all(|meal| place(&all, meal.0).is_some())
}

/// The same, and the order in every list stays, unless they contradict each
/// other.
pub(super) fn joins(texts: &[&String], all: &str) -> bool {
    let lists: Vec<_> = texts.iter().map(|text| slots(text)).collect();
    let joined = slots(all);
    // The meals that both have, in the order of the first one.
    let order = |list: &Slots, other: &Slots| -> Vec<String> {
        let names = list.iter().map(|meal| meal.0.to_owned());
        names.filter(|name| place(other, name).is_some()).collect()
    };
    let agree = |a, b| order(a, b) == order(b, a);
    let mut pairs = lists.iter().flat_map(|a| lists.iter().map(move |b| (a, b)));
    has_each(texts, all)
        && (!pairs.all(|(a, b)| agree(a, b)) || lists.iter().all(|list| agree(list, &joined)))
}

/// Whether a day still has every meal from before, in that order.
pub(super) fn has_all(meals: &str, before: Option<&String>) -> bool {
    let before = before.map_or(Vec::new(), |text| slots(text));
    keeps(
        &slots(meals),
        &before.iter().map(|meal| meal.0).collect::<Vec<_>>(),
    )
}

/// Whether nobody can have renamed, removed or moved a meal of this day, or
/// given the same one another time.
pub(super) fn only_added(day: &str, synced: &View, sides: [&View; 2]) -> bool {
    let cell = format!("layout/{day}|slots");
    let [Some(here), Some(there)] = sides.map(|side| side.get(&cell).map(|text| slots(text)))
    else {
        return false;
    };
    let before = synced.get(&cell).map_or(Vec::new(), |text| slots(text));
    let default = crate::food::DEFAULT_MEALS;
    let kept = [(&here, sides[0]), (&there, sides[1])]
        .into_iter()
        .all(|(meals, side)| {
            if synced.contains_key(&cell) {
                let first: Vec<_> = before.iter().map(|meal| meal.0).collect();
                return keeps(meals, &first);
            }
            // Computers start with their usual meals, phones with these four.
            let Some(usual) = side.get("meals|meals") else {
                return keeps(meals, default);
            };
            let usual: Vec<_> = usual.lines().map(str::trim_end).collect();
            let more = default.iter().all(|name| usual.contains(name));
            keeps(meals, &usual) || (!more && keeps(meals, default))
        });
    let same_time = |&(name, at): &(&str, &str)| {
        let first = time(&before, name).unwrap_or("null");
        time(&there, name).is_none_or(|other| at == other || at == first || other == first)
    };
    kept && here.iter().all(same_time)
}

/// A food of this day that isn't in the same meal on both sides.
pub(super) fn moved(day: &str, [here, there]: [&View; 2]) -> bool {
    let on_day = |view: &View, key: &str| view.get(&format!("{key}|day")).is_some_and(|d| d == day);
    here.iter()
        .filter(|(cell, _)| cell.starts_with("entry/") && cell.ends_with("|meal"))
        .any(|(cell, meal)| {
            let key = record(cell);
            on_day(here, key)
                && on_day(there, key)
                && there.get(cell).is_some_and(|other| other != meal)
        })
}

/// Only the time of the import differs, or one side doesn't know the minutes
/// of an activity.
pub(super) fn same_row(key: &str, [here, there]: [&View; 2]) -> bool {
    let row = |view: &View, other: &View| -> View {
        let cells = view.iter().filter(|(cell, _)| record(cell) == key);
        let known = |cell: &str, value: &str| {
            !cell.ends_with("|created")
                && !(cell.ends_with("|minutes")
                    && (value == "null" || other.get(cell).is_some_and(|v| v == "null")))
        };
        cells
            .filter(|(cell, value)| known(cell, value))
            .map(|(cell, value)| (cell.clone(), value.clone()))
            .collect()
    };
    let kinds = ["entry/", "activity/", "food/"];
    let (a, b) = (row(here, there), row(there, here));
    kinds.iter().any(|kind| key.starts_with(kind)) && !a.is_empty() && a == b
}

/// The value both sides must get for such a row.
pub(super) fn same_value<'a>(here: &'a String, there: &'a String) -> &'a String {
    match (here.as_str(), there.as_str()) {
        ("null", _) => there,
        (_, "null") => here,
        _ => here.min(there),
    }
}

impl Fleet {
    pub(super) fn apart(&self) -> bool {
        (30_000..COPIES).contains(&self.seed)
    }

    /// Several devices add a meal to the same day and log a food in it, or
    /// all computers import the same export, before the next sync.
    pub(super) fn same_day(&mut self) -> Result<()> {
        let day = *self.rng.pick(&self.person.days).context("days")?;
        let all = 0..self.devices.len();
        if self.rng.chance(50) {
            for i in all.clone() {
                self.sync(i, None, None)?;
            }
        }
        let computers = all.clone().filter(|&i| self.devices[i].phone.is_none());
        let computers: Vec<_> = computers.collect();
        if computers.len() > 1 && self.rng.chance(40) {
            self.exports += 1;
            let n = self.exports;
            for i in computers {
                self.does(i, |person, db, _| person.import(db, day, n))?;
            }
            return Ok(());
        }
        for i in all {
            if i > 1 && self.rng.chance(50) {
                continue;
            }
            let name = self.person.new_meal();
            let hour = self.rng.below(48);
            let time = (hour < 24).then(|| format!("{hour:02}:30"));
            let request = json!({"date": day.to_string(), "name": name, "time": time,
                "grams": 100 + self.person.count});
            self.changes(i, Some(request), |person, db, _| {
                person.add_meal(db, day, &name, time.as_deref())
            })?;
        }
        Ok(())
    }

    /// Nobody may be asked about something that needs no decision.
    pub(super) fn needless(&self, i: usize, asked: &[String], sides: [&View; 2]) -> Result<()> {
        let device = &self.devices[i];
        if !self.plain(i, device.since) {
            return Ok(());
        }
        let synced = &self.devices[i].synced;
        let known = oracle::records(synced);
        let applied = |day: &str| {
            let cell = format!("applied/{day}|stamped");
            sides.iter().all(|side| side.contains_key(&cell)) && !synced.contains_key(&cell)
        };
        for key in asked {
            let needless = match key.strip_prefix("layout/") {
                Some(day) => only_added(day, synced, sides) && !moved(day, sides) && !applied(day),
                None => !known.contains(key) && same_row(key, sides),
            };
            ensure!(!needless, "Device {i} asks about {key} for nothing");
        }
        Ok(())
    }

    /// Whether this device knows of nothing but its own diary and its last
    /// sync. An earlier upload, a restored copy or another server can make it
    /// ask about more.
    pub(super) fn plain(&self, i: usize, since: oracle::Seen) -> bool {
        let device = &self.devices[i];
        (device.bound || device.known.is_empty())
            && device.restored.is_none()
            && self.oracle.plain(i, since)
    }

    /// Note what a sync settled by itself, before anybody has it. It can't be
    /// a day that someone may have changed in another way.
    pub(super) fn settles(&mut self, ticket: u64, after: &View) -> Result<Vec<usize>> {
        let Some(screen) = self.screens.remove(&ticket) else {
            return Ok(Vec::new());
        };
        let answers = self.waiting.get(&ticket).map_or(&[][..], Vec::as_slice);
        self.oracle.settled(&screen.0, answers, after, screen.1)
    }
}

impl Person {
    pub(super) fn new_meal(&mut self) -> String {
        if self.rng.chance(40) {
            return format!("Meal {}", self.unique());
        }
        let names = actions::MEALS;
        names[self.rng.below(names.len())].to_owned()
    }

    pub(super) fn add_meal(
        &mut self,
        db: &mut Database,
        day: NaiveDate,
        name: &str,
        time: Option<&str>,
    ) -> Result<Done> {
        db.add_daily_meal(day, name)?;
        if time.is_some() {
            let args = json!([day.to_string(), name, time]);
            crate::desktop::dispatch(db, "setDailyMealTime", args)?;
        }
        self.eat(db, day, name, self.catalog[0])?;
        Ok((format!("add meal {name} to {day} at {time:?}"), false))
    }

    /// Import the same export as on another computer. Version 0.6.1 gave the
    /// rows the time of the import, and an activity no minutes.
    pub(super) fn import(&mut self, db: &mut Database, day: NaiveDate, n: usize) -> Result<Done> {
        use crate::import_csv::persist::{run_import, ImportMode};
        use crate::import_csv::{parse_import, ImportSource};
        let meal = actions::MEALS[n % actions::MEALS.len()];
        let kcal = 100 + n;
        let foods = format!(
            "date,entry_id,meal,food,grams,kcal\n\
             {day},a{n},Lunch,Oats {n},100,{kcal}\n{day},b{n},{meal},Oats {n},50,{}\n",
            kcal as f64 / 2.0
        );
        let walks = format!(
            "date,entry_id,activity,burned_kcal,duration_min\n{day},c{n},Walk {n},{kcal},{}\n",
            n + 5
        );
        let files = [("foods.csv", foods), ("walks.csv", walks)];
        let files = files.map(|(name, csv)| (name.to_owned(), csv));
        let parsed = parse_import(ImportSource::Csv, files.into());
        let done = run_import(db, ImportSource::Csv, ImportMode::Skip, &parsed, false)?;
        ensure!(done.counts.diary_entries == 2 && done.counts.activity_entries == 1);
        let old = self.rng.chance(60);
        if old {
            let time = day + chrono::Duration::days(self.rng.below(5) as i64 - 2);
            let time = format!("{time}T10:00:00.{:03}Z", self.unique() % 1000);
            for table in ["foods", "diary_entries", "activity_entries"] {
                let set = format!("UPDATE {table} SET created_at=?1 WHERE import_batch_id=?2");
                db.conn.execute(&set, [&time, &done.batch_id])?;
            }
            db.conn.execute(
                "UPDATE activity_entries SET duration_minutes=NULL WHERE import_batch_id=?1",
                [&done.batch_id],
            )?;
        }
        let version = if old { " like 0.6.1" } else { "" };
        Ok((format!("import export {n} for {day}{version}"), false))
    }
}
