//! What each person entered, kept apart from the code under test. Every
//! visible value is one cell. An event is one value that one person saved,
//! and it replaces only the values that this person could see at that time,
//! or both sides of a conflict they were asked about. Whatever nobody
//! replaced must be in every diary at the end.
use super::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::iter::successors;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) type View = BTreeMap<String, String>;

fn number(n: f64) -> String {
    format!("{n:?}")
}

fn cell(view: &mut View, key: &str, name: &str, value: impl Into<String>) {
    view.insert(format!("{key}|{name}"), value.into());
}

/// The record a cell belongs to. Conflicts name whole records.
pub(super) fn record(cell: &str) -> &str {
    cell.split('|').next().unwrap()
}

pub(super) fn records(view: &View) -> BTreeSet<String> {
    view.keys().map(|cell| record(cell).to_owned()).collect()
}

// Each result row is one record: its key, then its fields by column name.
fn table(db: &rusqlite::Connection, view: &mut View, sql: &str) -> Result<()> {
    let mut statement = db.prepare_cached(sql)?;
    let names: Vec<String> = statement
        .column_names()
        .skip(1)
        .map(str::to_owned)
        .collect();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        for (i, name) in names.iter().enumerate() {
            use rusqlite::types::ValueRef::*;
            let value = match row.get_ref(i + 1)? {
                Null => "null".to_owned(),
                Integer(n) => number(n as f64),
                Real(n) => number(n),
                Text(s) => std::str::from_utf8(s)?.to_owned(),
                Blob(_) => anyhow::bail!("Unexpected blob"),
            };
            cell(view, &key, name, value);
        }
    }
    Ok(())
}

const FOOD: &str = "SELECT CASE WHEN f.is_custom=1 OR f.is_recipe=1
        THEN (SELECT wire FROM sync_entities WHERE kind='food' AND local_id=f.id)
        ELSE (SELECT code FROM food_sources WHERE id=f.source_id)||':'||f.source_food_id END
    FROM foods f WHERE f.id=";

/// Read the tables directly instead of through the sync code.
pub(super) fn local(db: &rusqlite::Connection) -> Result<View> {
    let mut view = View::new();
    let v = &mut view;
    table(db, v, &format!("SELECT s.wire,d.date AS day,d.meal,d.sort_order AS place,d.created_at AS created,
        ({FOOD} d.food_id) AS food,d.serving_qty AS qty,d.serving_unit AS unit,d.gram_weight AS grams
        FROM diary_entries d LEFT JOIN sync_entities s ON s.kind='entry' AND s.local_id=d.id WHERE d.deleted_at IS NULL"))?;
    table(db, v, "SELECT s.wire,a.date AS day,a.name,a.kcal,a.included,a.sort_order AS place,a.created_at AS created,
        a.activity_catalog_id AS catalog,a.duration_minutes AS minutes
        FROM activity_entries a LEFT JOIN sync_entities s ON s.kind='activity' AND s.local_id=a.id WHERE a.deleted_at IS NULL")?;
    table(
        db,
        v,
        "SELECT 'sleep/'||date,hours FROM sleep_log WHERE deleted_at IS NULL",
    )?;
    table(
        db,
        v,
        "SELECT 'note/'||date,note AS text FROM daily_notes WHERE deleted_at IS NULL",
    )?;
    table(
        db,
        v,
        "SELECT 'weight/'||date,weight AS value,note FROM weight_log WHERE deleted_at IS NULL",
    )?;
    table(
        db,
        v,
        "SELECT 'fat/'||date,body_fat_pct AS value,note FROM body_fat_log WHERE deleted_at IS NULL",
    )?;
    table(
        db,
        v,
        "SELECT 'target/'||nutrient_id,rda,ul FROM nutrient_targets WHERE deleted_at IS NULL",
    )?;
    table(db, v, "SELECT 'setting/'||key,value FROM app_settings WHERE key='water_target_ml' AND deleted_at IS NULL")?;
    table(
        db,
        v,
        "SELECT 'applied/'||date,1 AS stamped FROM day_template_applications",
    )?;
    table(
        db,
        v,
        "SELECT 'water/'||date||'|'||created_at||' '||amount_ml,COUNT(*) AS pours
        FROM water_log WHERE deleted_at IS NULL GROUP BY 1",
    )?;
    table(db, v, "SELECT 'profile',age,sex,height_cm,weight_kg,activity_level,calorie_target,protein_pct,carbs_pct,
        fat_pct,nutrition_mode,activity_multiplier AS multiplier,additional_activity_kcal,weight_goal_kg_per_week,
        tef_enabled FROM user_profile WHERE id=1 AND deleted_at IS NULL")?;
    table(
        db,
        v,
        "SELECT 'default',s.wire AS template FROM day_templates t JOIN sync_entities s
        ON s.kind='template' AND s.local_id=t.id WHERE t.is_default=1 AND t.deleted_at IS NULL",
    )?;
    table(db, v, "SELECT s.wire,t.name,t.created_at AS created,
        (SELECT value FROM app_settings WHERE key='template_kind/'||t.id AND deleted_at IS NULL) AS kind
        FROM day_templates t JOIN sync_entities s ON s.kind='template' AND s.local_id=t.id WHERE t.deleted_at IS NULL")?;

    // Lists are one value each, because nothing merges their parts.
    let mut lists: BTreeMap<(String, &str), String> = BTreeMap::new();
    let mut list = |name: &'static str, sql: &str| -> Result<()> {
        let mut statement = db.prepare_cached(sql)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let part = lists.entry((row.get(0)?, name)).or_default();
            for i in 1..row.as_ref().column_count() {
                use rusqlite::types::ValueRef::*;
                match row.get_ref(i)? {
                    Null => part.push_str("null"),
                    Integer(n) => part.push_str(&number(n as f64)),
                    Real(n) => part.push_str(&number(n)),
                    Text(s) => part.push_str(std::str::from_utf8(s)?),
                    Blob(_) => anyhow::bail!("Unexpected blob"),
                }
                part.push('\t');
            }
            part.push('\n');
        }
        Ok(())
    };
    list(
        "slots",
        "SELECT 'layout/'||date,meal_name,meal_time FROM daily_meals WHERE deleted_at IS NULL
        ORDER BY date,sort_order,meal_name",
    )?;
    list("items", &format!("SELECT s.wire,e.meal,({FOOD} e.food_id),e.serving_qty,e.serving_unit,e.gram_weight,e.sort_order
        FROM day_template_entries e JOIN day_templates t ON t.id=e.template_id AND t.deleted_at IS NULL
        JOIN sync_entities s ON s.kind='template' AND s.local_id=t.id
        WHERE e.deleted_at IS NULL ORDER BY e.template_id,e.sort_order,e.id"))?;
    list(
        "nutrients",
        "SELECT s.wire,n.nutrient_id,n.amount FROM food_nutrients n
        JOIN sync_entities s ON s.kind='food' AND s.local_id=n.food_id ORDER BY 1,2",
    )?;
    list(
        "portions",
        "SELECT s.wire,p.amount,p.unit,p.gram_weight,p.description FROM food_portions p
        JOIN sync_entities s ON s.kind='food' AND s.local_id=p.food_id ORDER BY 1,p.id",
    )?;
    list(
        "ingredients",
        &format!(
            "SELECT s.wire,({FOOD} i.food_id),i.gram_weight FROM recipe_ingredients i
        JOIN sync_entities s ON s.kind='food' AND s.local_id=i.recipe_id ORDER BY 1,i.sort_order,2"
        ),
    )?;
    list(
        "meals",
        "SELECT 'meals',name FROM meals ORDER BY sort_order,id",
    )?;
    let defaults: String = crate::food::DEFAULT_MEALS
        .iter()
        .map(|m| format!("{m}\t\n"))
        .collect();
    lists.retain(|(key, _), value| key != "meals" || *value != defaults);

    // A retired food stays only while something in the diary refers to it.
    let mut foods = View::new();
    table(db, &mut foods, "SELECT s.wire,f.description,f.brand,f.is_recipe AS recipe,f.created_at AS created,
        f.deleted_at IS NULL AS live,(SELECT gtin FROM food_barcodes WHERE food_id=f.id) AS gtin,
        CAST((SELECT value FROM app_settings WHERE key='recipe_servings/'||f.id AND deleted_at IS NULL) AS REAL) AS servings,
        CAST((SELECT value FROM app_settings WHERE key='recipe_yield/'||f.id AND deleted_at IS NULL) AS REAL) AS yield
        FROM foods f JOIN sync_entities s ON s.kind='food' AND s.local_id=f.id WHERE f.is_custom=1 OR f.is_recipe=1")?;
    let mut needed: Vec<String> = foods
        .iter()
        .filter(|(k, v)| k.ends_with("|live") && *v == "1.0")
        .map(|(k, _)| record(k).to_owned())
        .collect();
    let custom = |text: &str| -> Vec<String> {
        text.split(['\t', '\n'])
            .filter(|s| s.starts_with("food/"))
            .map(str::to_owned)
            .collect()
    };
    needed.extend(
        v.iter()
            .filter(|(k, _)| k.ends_with("|food"))
            .flat_map(|(_, f)| custom(f)),
    );
    needed.extend(
        lists
            .iter()
            .filter(|((_, n), _)| *n == "items")
            .flat_map(|(_, i)| custom(i)),
    );
    let mut kept = HashSet::new();
    while let Some(key) = needed.pop() {
        if kept.insert(key.clone()) {
            if let Some(parts) = lists.get(&(key, "ingredients")) {
                needed.extend(custom(parts));
            }
        }
    }
    v.extend(foods.into_iter().filter(|(k, _)| kept.contains(record(k))));
    for ((key, name), text) in lists {
        if !key.starts_with("food/") || kept.contains(&key) {
            cell(v, &key, name, text);
        }
    }
    v.retain(|k, live| !(k.ends_with("|live") && live == "0.0"));
    Ok(view)
}

fn plain(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => number(f64::from(*b)),
        Value::Number(n) => number(n.as_f64().unwrap()),
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn food(reference: &Value) -> String {
    match reference["custom"].as_str() {
        Some(key) => key.to_owned(),
        None => {
            let catalog = &reference["catalog"];
            format!("{}:{}", plain(&catalog["source"]), plain(&catalog["id"]))
        }
    }
}

/// The same cells from the records on the wire.
pub(super) fn wire(records: &Value) -> View {
    let mut view = View::new();
    let v = &mut view;
    for (key, record) in records.as_object().unwrap() {
        let (kind, data) = record.as_object().unwrap().iter().next().unwrap();
        let mut set = |name: &str, value: &Value| cell(v, key, name, plain(value));
        let rows = |fields: &dyn Fn(&Value) -> Vec<String>| -> String {
            let mut text = String::new();
            for row in data.as_array().unwrap_or(&vec![]) {
                for field in fields(row) {
                    text += &field;
                    text.push('\t');
                }
                text.push('\n');
            }
            text
        };
        let nested = |list: &Value, fields: &dyn Fn(&Value) -> Vec<String>| -> String {
            let mut text = String::new();
            for row in list.as_array().unwrap() {
                for field in fields(row) {
                    text += &field;
                    text.push('\t');
                }
                text.push('\n');
            }
            text
        };
        let item = |i: &Value| {
            vec![
                plain(&i["meal"]),
                food(&i["food"]),
                plain(&i["quantity"]),
                plain(&i["unit"]),
                plain(&i["grams"]),
                plain(&i["order"]),
            ]
        };
        match kind.as_str() {
            "entry" => {
                let i = &data["item"];
                set("day", &data["date"]);
                set("created", &data["created_at"]);
                set("meal", &i["meal"]);
                set("place", &i["order"]);
                set("food", &json!(food(&i["food"])));
                set("qty", &i["quantity"]);
                set("unit", &i["unit"]);
                set("grams", &i["grams"]);
            }
            "activity" => {
                for (name, field) in [
                    ("day", "date"),
                    ("name", "name"),
                    ("kcal", "kcal"),
                    ("included", "included"),
                    ("place", "order"),
                    ("created", "created_at"),
                    ("catalog", "catalog_id"),
                    ("minutes", "duration_minutes"),
                ] {
                    set(name, &data[field]);
                }
            }
            "sleep" => set("hours", data),
            "note" => set("text", data),
            "weight" | "fat" => {
                set("value", &data[0]);
                set("note", &data[1]);
            }
            "target" => {
                set("rda", &data[0]);
                set("ul", &data[1]);
            }
            "setting" => set("value", data),
            "applied" => set("stamped", data),
            "default" => set("template", data),
            "profile" => {
                for (name, value) in data.as_object().unwrap() {
                    set(name, value);
                }
            }
            "water" => {
                let mut pours = BTreeMap::new();
                for pour in data.as_array().unwrap() {
                    let name = format!("{} {}", plain(&pour[1]), pour[0]);
                    *pours.entry(name).or_insert(0) += 1;
                }
                for (name, count) in pours {
                    set(&format!("{name}|pours"), &json!(count));
                }
            }
            "layout" => {
                let text = rows(&|slot| match slot.as_array() {
                    Some(pair) => pair.iter().map(plain).collect(),
                    None => vec![plain(slot), "null".into()],
                });
                set("slots", &json!(text));
            }
            "meals" => {
                let text = rows(&|name| vec![plain(name)]);
                set("meals", &json!(text));
            }
            "template" => {
                set("name", &data["name"]);
                set("created", &data["created_at"]);
                set("kind", &data["kind"]);
                let items = nested(&data["items"], &item);
                if !items.is_empty() {
                    set("items", &json!(items));
                }
            }
            "food" => {
                for (name, field) in [
                    ("description", "description"),
                    ("brand", "brand"),
                    ("recipe", "recipe"),
                    ("created", "created_at"),
                    ("gtin", "gtin"),
                    ("servings", "servings"),
                    ("yield", "yield_grams"),
                ] {
                    set(name, &data[field]);
                }
                if data["retired"] == false {
                    set("live", &json!(1));
                }
                let nutrients = nested(&data["nutrients"], &|n| vec![plain(&n[0]), plain(&n[3])]);
                let portions = nested(&data["portions"], &|p| {
                    (0..4).map(|i| plain(&p[i])).collect()
                });
                let ingredients =
                    nested(&data["ingredients"], &|i| vec![food(&i[0]), plain(&i[1])]);
                for (name, text) in [
                    ("nutrients", nutrients),
                    ("portions", portions),
                    ("ingredients", ingredients),
                ] {
                    if !text.is_empty() {
                        set(name, &json!(text));
                    }
                }
            }
            _ => panic!("Unknown record {key}"),
        }
    }
    view
}

#[derive(Debug, Default)]
struct Event {
    value: Option<String>,
    parents: Vec<usize>,
    device: usize,
    /// A later save put the previously synced value back. Without an upload
    /// in between, nobody else could know that anything happened.
    undone: Vec<usize>,
    /// The save since then that had the same value, just before those.
    again: Option<usize>,
    /// The person gave up this device's unsent work, by restoring an older
    /// copy or losing the device.
    given_up: bool,
    /// An answer to a conflict that never took effect. It counts once the
    /// server has the upload that was made with it, or the sync completed.
    unanswered: bool,
    /// The answer that was in a backup, and when that backup was made.
    carried: Option<(usize, usize)>,
    /// Nobody was asked. Two diaries without a common history keep both sides.
    implied: bool,
    /// The answer was the server's copy. It drops this device's copy, but
    /// adds nothing that has to survive a later edit of the server's.
    theirs: bool,
    /// Whose version that was. Once these are replaced, so is the answer.
    from: Vec<usize>,
    /// From a restored backup, but the server had it before that backup was
    /// made. Only the reply was lost.
    known: bool,
    /// A sync made this out of two versions. Nobody entered it, so when a
    /// server's file is put back, only those two have to survive.
    settled: bool,
    label: String,
}

/// A whole diary that left one device after `made` events, and reached the
/// server after `stored`.
struct Copy {
    device: usize,
    made: usize,
    stored: usize,
    view: View,
    /// The saves noted afterwards, for water that a phone sent in parts.
    parts: Range<usize>,
    /// What a device and a server's file that was put back by hand made of
    /// their differences without a question.
    unasked: Vec<usize>,
    /// This device was put back to a backup from before it. The backup can't
    /// tell that this upload was its own.
    forgotten: bool,
    /// How many uploads there had been at this device's last completed sync.
    knew: usize,
    /// How many there had been when this one ended.
    before: usize,
}

impl Copy {
    fn new(device: usize, made: usize, view: View) -> Self {
        Self {
            device,
            made,
            stored: made,
            view,
            parts: 0..0,
            unasked: Vec::new(),
            forgotten: false,
            knew: 0,
            before: 0,
        }
    }
}

/// A device at the start of a sync, and how many uploads the server had.
pub(super) struct Screen {
    pub device: usize,
    pub view: View,
    pub synced: View,
    pub since: Seen,
    pub uploads: usize,
    /// A phone's file doesn't have its last sync. A meal that was taken out
    /// since then can come back without its food.
    pub forgot: bool,
}

/// A restored backup that hasn't completed a sync yet.
#[derive(Clone)]
pub(super) struct Restored {
    /// Whose backup it is, and when that was made.
    pub source: usize,
    pub at: Seen,
    /// The records that its last sync had, and those that were new since. The
    /// phone's file doesn't have the last sync, so it can't tell.
    pub had: Option<BTreeSet<String>>,
    pub waiting: BTreeSet<String>,
    /// How many uploads there had been at that sync.
    pub since: usize,
    /// How much had happened when it was restored.
    pub events: usize,
    pub uploads: usize,
}

/// How much had happened when a device last received something.
#[derive(Clone, Copy, Default)]
pub(super) struct Seen {
    pub events: usize,
    pub uploads: usize,
}

#[derive(Default)]
pub(super) struct Oracle {
    clock: Arc<AtomicUsize>,
    events: Vec<Event>,
    cells: BTreeMap<String, Vec<usize>>,
    // What the server saved, in that order.
    uploads: Vec<Copy>,
    // What it didn't save, or only later.
    tried: Vec<Copy>,
    // Every completed sync, with or without an upload.
    agreed: Vec<Copy>,
    // Which device started from another one's backup, and when that was made.
    copies: HashMap<usize, (usize, usize)>,
    // Which phone sent an amount of water in parts: what it showed, one part.
    splits: Vec<(usize, String, String)>,
    // Which of the uploads are an older copy of the server's file, put back
    // by hand, and how many uploads there had been when it was copied. A
    // restore would have made every device pair again.
    by_hand: HashMap<usize, usize>,
    // The newest upload that a device's restored backup has a note about.
    waited_for: HashMap<usize, usize>,
}

const SERVER: usize = usize::MAX;

/// One answer to a conflict.
pub(super) struct Choice {
    pub cell: String,
    pub here: Option<String>,
    pub there: Option<String>,
    /// Keep the value of this device.
    pub ours: bool,
    /// The person chose, rather than the first contact keeping both sides.
    pub asked: bool,
}

pub(super) type Answers = Vec<(String, usize)>;

/// What a device received in its last sync, and when.
pub(super) type Synced<'a> = (&'a View, Seen);

/// The facts of a food never change. It only leaves the library.
fn fact(cell: &str) -> bool {
    cell.starts_with("food/") && !cell.ends_with("|live")
}

/// The server has something that a device sent and then took back, so that
/// upload did arrive once. It is the same version, or a record with a random
/// id, which nobody else can have added.
fn recognizes(cell: &str, sent: &View, had: &View, server: &View) -> bool {
    if cell.starts_with("water/") {
        // Every glass counts for itself.
        return sent.get(cell) == server.get(cell) && sent.get(cell) != had.get(cell);
    }
    let whole = |view: &View| -> View {
        let all = view.iter().filter(|(k, _)| record(k) == record(cell));
        all.map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let (sent, had, server) = (whole(sent), whole(had), whole(server));
    let named = ["entry/", "activity/", "food/", "template/"];
    let named = named.iter().any(|kind| cell.starts_with(kind));
    let added = named && had.is_empty() && !sent.is_empty() && !server.is_empty();
    added || sent == server && sent != had
}

impl Oracle {
    pub(super) fn new(clock: Arc<AtomicUsize>) -> Self {
        Self {
            clock,
            ..Self::default()
        }
    }

    fn all(&self, cell: &str) -> &[usize] {
        self.cells.get(cell).map_or(&[], Vec::as_slice)
    }

    fn matching(&self, cell: &str, value: Option<&String>) -> Vec<usize> {
        let all = self.all(cell).iter().copied();
        all.filter(|&e| self.events[e].value.as_ref() == value)
            .collect()
    }

    /// What one person did to a cell on one device.
    fn own(&self, device: usize, cell: &str) -> Vec<usize> {
        let mut all = self.all(cell).to_vec();
        all.retain(|&e| self.events[e].device == device && !self.events[e].unanswered);
        all
    }

    /// The diary that was sent had this value because of this save.
    fn carries(&self, sent: &Copy, cell: &str, e: usize) -> bool {
        let event = &self.events[e];
        if sent.view.get(cell) != event.value.as_ref() {
            return false;
        }
        sent.parts.contains(&e)
            || sent.unasked.contains(&e)
            || event.device == sent.device
                && e < sent.made
                && !self.own(sent.device, cell).into_iter().any(|later| {
                    // A restored backup has the same entry again, without the
                    // edits that followed it.
                    let edit = &self.events[later];
                    later > e && later < sent.made && !edit.given_up && edit.value != event.value
                })
    }

    fn sent(&self, cell: &str, e: usize) -> bool {
        self.uploads.iter().any(|sent| self.carries(sent, cell, e))
    }

    /// This device had sent the same value before the person entered it, and
    /// didn't show it yet because the reply got lost. For the server and
    /// everybody who synced since, nothing changed. Returns the saves behind
    /// the value that was sent.
    fn repeats(&self, cell: &str, e: usize) -> Vec<usize> {
        let event = &self.events[e];
        let own = |copy: &Copy| copy.device == event.device && copy.made <= e;
        let all = self.uploads.iter().enumerate();
        let last = all.filter(|(_, s)| own(s)).max_by_key(|(_, s)| s.made);
        let Some((at, sent)) = last else {
            return Vec::new();
        };
        let told = self.agreed.iter().any(|s| own(s) && s.made > sent.made);
        if told || sent.view.get(cell) != event.value.as_ref() {
            return Vec::new();
        }
        self.there(cell, event.value.as_ref(), at + 1)
    }

    /// The upload that brought this edit replaced what `older` had set, and the
    /// device knew the same value from before. A merge of three copies can't
    /// see that it was set again.
    fn took_over(&self, cell: &str, edit: usize, older: usize) -> bool {
        let brings = |sent: &Copy| self.carries(sent, cell, edit);
        let Some(first) = self.uploads.iter().position(brings) else {
            return false;
        };
        // From its last sync, or from an upload of its own since then.
        let Copy { device, knew, .. } = self.uploads[first];
        let own = (knew..first).rev().filter(|&at| {
            let sent = &self.uploads[at];
            sent.device == device && !sent.forgotten
        });
        let mut known = own.map(|at| at + 1).chain([knew]);
        let Some(known) = known.find(|&count| self.remembers(count, first)) else {
            return false;
        };
        let had = self.uploads[..known].last();
        let value = self.events[older].value.as_ref();
        let run = self.uploads[..first].iter().rev();
        let mut run = run.take_while(|sent| sent.view.get(cell) == value);
        had.and_then(|sent| sent.view.get(cell)) == value
            && run.any(|sent| self.carries(sent, cell, older))
    }

    /// After `count` uploads, the server's file still had the first ones up to
    /// this many. One that was put back by hand has only what had arrived when
    /// it was copied.
    fn remembers(&self, uploads: usize, mut count: usize) -> bool {
        while count > uploads {
            let last = count - 1;
            count = match self.by_hand.get(&last) {
                Some(&copied) => copied,
                None if self.uploads[last].device == SERVER => return false,
                None => last,
            };
        }
        count == uploads
    }

    /// The one limit of this sync. The server's file was put back by hand
    /// since this device's last sync, and nothing in it says so. The device
    /// compares with what it last had from this file, as it always does. Where
    /// the file has that, the device's own changes go on top without a
    /// question. Where the device has that itself, it takes the file's value.
    ///
    /// An upload of its changes can have arrived before, without a completed
    /// sync, in a version that the file no longer names. Then the first also
    /// covers what others did about them in between. The second takes what
    /// others made of something that the device had changed and changed back.
    /// It can't know either, unless it recognizes its own version. Everything
    /// else must still be asked. Returns the changes it made.
    fn unasked(
        &mut self,
        device: usize,
        made: usize,
        view: &View,
        (synced, seen): Synced,
    ) -> Vec<usize> {
        let Some(server) = self.uploads.last() else {
            return Vec::new();
        };
        let still = |uploads| self.remembers(uploads, self.uploads.len());
        if !self.by_hand.keys().any(|at| *at >= seen.uploads) || !still(seen.uploads) {
            return Vec::new();
        }
        let named = self.unconfirmed(device, seen).find(|sent| still(sent + 1));
        let had = named.map_or(synced, |sent| &self.uploads[sent].view);
        let newer = self.unconfirmed(device, seen);
        let newer = newer.take_while(|sent| Some(*sent) != named);
        let forgotten: Vec<_> = newer.map(|sent| &self.uploads[sent].view).collect();
        let mut all = Vec::new();
        for cell in self.cells.keys() {
            let own = self.own(device, cell).into_iter().rfind(|e| *e < made);
            let own = own.filter(|&e| e >= seen.events && !self.events[e].given_up);
            let Some(e) = own else { continue };
            let here = self.events[e].value.as_ref();
            let (new, old) = (view.get(cell), server.view.get(cell));
            let own = |sent: &&View| recognizes(cell, sent, had, &server.view);
            let on_top = new == here && old == had.get(cell);
            let taken = new == old
                && here == had.get(cell)
                && !forgotten.is_empty()
                && !forgotten.iter().any(own);
            if here == old || !(on_top || taken) {
                continue;
            }
            let mut parents = vec![e];
            parents.extend(self.there(cell, old, self.uploads.len()));
            parents.extend(self.matched(cell, old));
            let event = Event {
                value: new.cloned(),
                parents,
                device: SERVER,
                label: format!("device {device} and a file put back by hand"),
                ..Event::default()
            };
            all.push((cell.clone(), event));
        }
        let first = self.events.len();
        for (cell, event) in all {
            self.add(&cell, event);
        }
        (first..self.events.len()).collect()
    }

    /// Nothing since this device's last sync tells it of an upload whose reply
    /// was lost, or of an older copy of the server's file.
    pub(super) fn plain(&self, device: usize, seen: Seen) -> bool {
        let own = |sent: &Copy| sent.device == device && sent.made >= seen.events;
        let mut since = self.uploads[seen.uploads..].iter();
        !since.any(|sent| sent.device == device || sent.device == SERVER)
            && !self.tried.iter().any(own)
    }

    /// A sync can settle two versions without a question: a day to which both
    /// sides added meals, and a row that both imported. That is one more save
    /// on top of both. Returns these saves.
    pub(super) fn settled(
        &mut self,
        screen: &Screen,
        answers: &[(String, usize)],
        after: &View,
        plain: bool,
    ) -> Result<Vec<usize>> {
        let (device, here) = (screen.device, &screen.view);
        let synced = (&screen.synced, screen.since);
        let Some(server) = self.uploads[..screen.uploads].last() else {
            return Ok(Vec::new());
        };
        let there = &server.view;
        let unseen = self.sent_unseen(device, screen.since);
        let asked = answers.iter().filter(|(_, e)| !self.events[*e].implied);
        let asked: BTreeSet<_> = asked.map(|(cell, _)| record(cell)).collect();
        let mut all = Vec::new();
        for (cell, value) in after {
            let (key, before) = (record(cell), synced.0.get(cell));
            let (Some(ours), Some(theirs)) = (here.get(cell), there.get(cell)) else {
                continue;
            };
            let one_side = before == Some(ours) || before == Some(theirs);
            if ours == theirs || (plain && one_side) || asked.contains(key) {
                continue;
            }
            if let Some(day) = cell.strip_suffix("|slots") {
                // The rest of an upload whose reply was lost is this device's,
                // unless the server lost it too. It comes first, which can
                // change the order of what both sides added since.
                let all = |sent| apart::has_each(&[ours, sent, theirs], value);
                let joined = match unseen.and_then(|sent| sent.get(cell)) {
                    Some(sent) => all(sent) || all(ours),
                    None => apart::joins(&[ours, theirs], value),
                };
                if !joined {
                    continue;
                }
                let day = &day["layout/".len()..];
                ensure!(
                    !plain || apart::only_added(day, synced.0, [here, there]),
                    "Device {device} joined the meals of {day} without a question:\n\
                     {before:?}\n{ours:?}\n{theirs:?}"
                );
                ensure!(
                    unseen.is_some()
                        || screen.forgot
                        || value == ours
                        || apart::has_all(ours, before),
                    "Device {device} brought meals of {day} back without a question:\n\
                     {before:?}\n{ours:?}\n{theirs:?}"
                );
            } else if apart::same_row(key, [here, there])
                && value == apart::same_value(ours, theirs)
            {
                // The time and the minutes that both computers get.
            } else {
                ensure!(
                    !plain || before.is_some() || !apart::same_row(key, [here, there]),
                    "{cell} is {value:?} after {ours:?} and {theirs:?}"
                );
                continue;
            }
            let mut parents = self.here(device, cell, Some(ours), synced);
            parents.extend(self.there(cell, Some(theirs), screen.uploads));
            parents.extend(self.matched(cell, Some(theirs)));
            let event = Event {
                value: Some(value.clone()),
                parents,
                device: SERVER,
                settled: true,
                label: format!("settled by device {device}"),
                ..Event::default()
            };
            all.push((cell.clone(), event));
        }
        let first = self.events.len();
        for (cell, event) in all {
            self.add(&cell, event);
        }
        Ok((first..self.events.len()).collect())
    }

    /// The server's latest diary has these saves.
    pub(super) fn has(&mut self, saves: Vec<usize>) {
        if let Some(server) = self.uploads.last_mut() {
            server.unasked.extend(saves);
        }
    }

    /// The server had this removal, and the next version it got was one that
    /// somebody made without ever having seen what was removed. From then on
    /// that version is the one that must survive.
    fn covered(&self, cell: &str, removal: usize, void: &HashSet<usize>) -> bool {
        let removed = self
            .uploads
            .iter()
            .skip_while(|sent| !self.carries(sent, cell, removal));
        let next = removed.skip(1).find(|sent| sent.view.contains_key(cell));
        // A backup of the server puts old versions back. Nobody made those.
        let Some(next) = next.filter(|sent| sent.device != SERVER) else {
            return false;
        };
        let older = self.ancestors(&[removal]);
        self.all(cell).iter().any(|&e| {
            !void.contains(&e)
                && self.carries(next, cell, e)
                && self.ancestors(&[e]).is_disjoint(&older)
        })
    }

    /// The saves behind the value that the server had after some uploads.
    fn there(&self, cell: &str, value: Option<&String>, uploads: usize) -> Vec<usize> {
        let recent = self.uploads[..uploads].iter().rev();
        let run: Vec<_> = recent
            .take_while(|sent| sent.view.get(cell) == value)
            .collect();
        let mut all = self.matching(cell, value);
        all.retain(|&e| run.iter().any(|sent| self.carries(sent, cell, e)));
        if all.is_empty() && value.is_some() {
            // An automatic stamp repeated it, or it came with a backup.
            all = self.matching(cell, value);
            all.retain(|&e| self.sent(cell, e));
        }
        all
    }

    /// The same for a device that had nothing to send, because the server had
    /// this value already. Somebody deletes a meal that a restored server had
    /// lost, say.
    fn matched(&self, cell: &str, value: Option<&String>) -> Vec<usize> {
        let recent = self.uploads.iter().rev();
        let run = recent.take_while(|sent| sent.view.get(cell) == value);
        let Some(since) = run.last().map(|sent| sent.stored) else {
            return Vec::new();
        };
        let mut all = self.matching(cell, value);
        all.retain(|&e| {
            let mut later = self.agreed.iter().filter(|copy| copy.made >= since);
            later.any(|copy| self.carries(copy, cell, e))
        });
        all
    }

    /// The saves behind a value on the screen of one device: its own, and
    /// those it received. Two people can enter the same without knowing it.
    fn here(
        &self,
        device: usize,
        cell: &str,
        value: Option<&String>,
        (synced, seen): Synced,
    ) -> Vec<usize> {
        let mut own = self.own(device, cell);
        own.retain(|&e| !self.events[e].given_up);
        let edited = own.last().is_some_and(|&e| e >= seen.events);
        let same = |e: &usize| self.events[*e].value.as_ref() == value;
        let mut all: Vec<usize> = own.into_iter().rev().take_while(same).collect();
        if (all.is_empty() || !edited) && synced.get(cell) == value {
            all.extend(self.there(cell, value, seen.uploads));
        }
        if all.is_empty() && value.is_some() {
            // The screen still has what the person had there before an answer.
            all = self.matching(cell, value);
            let own = |e: &usize| self.events[*e].device == device;
            let any = all.iter().any(own);
            all.retain(|e| if any { own(e) } else { self.sent(cell, *e) });
        }
        all
    }

    fn add(&mut self, cell: &str, event: Event) {
        self.cells
            .entry(cell.to_owned())
            .or_default()
            .push(self.events.len());
        self.events.push(event);
        self.clock.store(self.events.len(), Ordering::SeqCst);
    }

    /// Record everything one action changed on the screen of one device.
    /// What an automatic template adds may repeat what another device added. If
    /// it changes something that was there, that is an edit like any other.
    pub(super) fn edited(
        &mut self,
        device: usize,
        (synced, seen): Synced,
        before: &View,
        after: &View,
        automatic: bool,
        label: &str,
    ) {
        // Someone who changes an amount the phone sent in parts changes them all.
        let mut parts = View::new();
        for (sender, shown, part) in &self.splits {
            let gone = before.contains_key(shown) && !after.contains_key(shown);
            if *sender == device && gone && !before.contains_key(part) {
                parts.insert(part.clone(), number(1.0));
            }
        }
        let cells = before.keys().chain(after.keys()).chain(parts.keys());
        for cell in cells.collect::<BTreeSet<_>>() {
            let old = before.get(cell).or_else(|| parts.get(cell));
            let new = after.get(cell);
            if old == new
                || (fact(cell) && new.is_none())
                || (automatic && old.is_none() && !self.matching(cell, new).is_empty())
            {
                continue;
            }
            // Going back to what the screen showed when the last upload left
            // that arrived, if its reply got lost, or to the last sync. An
            // answer for the server's side never got to the screen, so that
            // doesn't take it back.
            let mut sent = self.uploads.iter().rev();
            let sent = sent.find(|s| s.device == device && s.made >= seen.events);
            let showed = |s: &Copy| {
                let mut own = self.own(device, cell).into_iter();
                let there = |e: usize| e < s.made || s.parts.contains(&e);
                let last = own.rfind(|&e| e >= seen.events && there(e) && !self.events[e].theirs);
                let shown = last.map_or(synced.get(cell), |e| self.events[e].value.as_ref());
                (shown == new).then_some((s.made, last))
            };
            let last = || (synced.get(cell) == new).then_some((seen.events, None));
            let since = sent.and_then(showed).or_else(last);
            let (undone, again) = since.map_or_else(Default::default, |(since, showed)| {
                let mut own = self.own(device, cell);
                own.retain(|&e| e >= since && !self.events[e].given_up);
                let same = |&e: &usize| self.events[e].value.as_ref() == new;
                let undone = own.split_off(own.iter().rposition(same).map_or(0, |i| i + 1));
                (undone, own.pop().or(showed))
            });
            // An answer that nobody confirmed yet, and that didn't change
            // what the screen showed, was made before this edit.
            let mut parents = self.here(device, cell, old, (synced, seen));
            parents.extend(self.all(cell).iter().copied().filter(|&e| {
                let answer = &self.events[e];
                answer.unanswered && answer.device == device && answer.value.as_ref() == old
            }));
            let event = Event {
                value: new.cloned(),
                parents,
                device,
                undone,
                again,
                label: label.to_owned(),
                ..Event::default()
            };
            self.add(cell, event);
        }
    }

    /// Record the answers when the person gives them, because later edits
    /// follow them.
    pub(super) fn chose(&mut self, device: usize, synced: Synced, choices: Vec<Choice>) -> Answers {
        let mut answers = Vec::new();
        for choice in choices {
            let cell = choice.cell;
            let mut parents = self.here(device, &cell, choice.here.as_ref(), synced);
            if cell.ends_with("|slots") {
                // This device's day can already have the meals of an upload
                // whose reply was lost.
                let own = self.own(device, &cell).pop();
                parents.extend(own.filter(|&e| e >= synced.1.events && !self.events[e].given_up));
            }
            let mut there = self.there(&cell, choice.there.as_ref(), self.uploads.len());
            if choice.ours {
                parents.append(&mut there);
                parents.extend(self.matched(&cell, choice.there.as_ref()));
            } else {
                parents.retain(|e| !there.contains(e));
            }
            // An earlier answer may still arrive, and the last one counts. A
            // first contact without a question is no answer.
            parents.extend(self.all(&cell).iter().copied().filter(|&e| {
                let earlier = &self.events[e];
                let open = earlier.unanswered && !earlier.given_up;
                choice.asked && open && earlier.device == device
            }));
            let value = if choice.ours {
                choice.here
            } else {
                choice.there
            };
            if fact(&cell) && value.is_none() {
                continue;
            }
            let event = Event {
                value,
                parents,
                device,
                unanswered: true,
                theirs: !choice.ours,
                from: there,
                implied: !choice.asked,
                label: if choice.asked {
                    "answered a conflict"
                } else {
                    "first contact"
                }
                .into(),
                ..Event::default()
            };
            let e = self.events.len();
            self.add(&cell, event);
            answers.push((cell, e));
        }
        answers
    }

    /// This device's uploads since its last sync, the newest first. They
    /// arrived without a reply.
    fn unconfirmed(&self, device: usize, seen: Seen) -> impl Iterator<Item = usize> + '_ {
        let knows = move |sent: &Copy| {
            let (mut who, mut until) = (device, usize::MAX);
            while sent.device != who || sent.made > until || sent.forgotten {
                match self.copies.get(&who) {
                    Some(&(source, at)) if at < until => (who, until) = (source, at),
                    _ => return false,
                }
            }
            true
        };
        let since = (seen.uploads..self.uploads.len()).rev();
        since.filter(move |sent| knows(&self.uploads[*sent]))
    }

    /// What this device sent since its last sync, in an upload that arrived
    /// without a reply. Its review counts that as this device's, although the
    /// diary on its screen doesn't have it yet.
    pub(super) fn sent_unseen(&self, device: usize, seen: Seen) -> Option<&View> {
        let noted = || self.waited_for.get(&device).copied();
        let last = self.unconfirmed(device, seen).next().or_else(noted);
        let last = last.filter(|&sent| sent >= seen.uploads)?;
        Some(&self.uploads[last].view)
    }

    pub(super) fn took_effect(&mut self, answers: &Answers, view: &View) {
        for (cell, e) in answers {
            let event = &mut self.events[*e];
            // An earlier upload may have been a first contact already, so a
            // removal since then is a known one.
            event.unanswered = event.implied && view.get(cell) != event.value.as_ref();
        }
    }

    /// The server's diary was replaced with an older copy. By hand, it is the
    /// whole file, copied after this many uploads.
    pub(super) fn restored(&mut self, view: View, by_hand: Option<usize>) {
        if let Some(copied) = by_hand {
            self.by_hand.insert(self.uploads.len(), copied);
        }
        for (cell, value) in &view {
            let event = Event {
                parents: self.matching(cell, Some(value)),
                value: Some(value.clone()),
                device: SERVER,
                label: "server restored from a backup".into(),
                ..Event::default()
            };
            self.add(cell, event);
        }
        let made = self.events.len();
        self.uploads.push(Copy::new(SERVER, made, view));
    }

    pub(super) fn uploaded(
        &mut self,
        device: usize,
        synced: Synced,
        made: usize,
        parts: Range<usize>,
        view: View,
        saved: bool,
    ) {
        let unasked = if saved {
            self.unasked(device, made, &view, synced)
        } else {
            Vec::new()
        };
        let sent = Copy {
            stored: self.events.len(),
            parts,
            unasked,
            knew: synced.1.uploads,
            before: self.uploads.len(),
            ..Copy::new(device, made, view)
        };
        if saved {
            self.uploads.push(sent);
        } else {
            self.tried.push(sent);
        }
    }

    /// An answer counts even if that sync failed, once a later one brings or
    /// sends the very version the person asked for. An answer or edit that
    /// followed it on this device replaces it.
    pub(super) fn answered(&mut self, device: usize, made: usize, view: &View) {
        for (cell, all) in &self.cells {
            let last = all.iter().rev().find(|e| {
                let event = &self.events[**e];
                **e < made && event.device == device && !event.implied && !event.given_up
            });
            let Some(&e) = last else { continue };
            let event = &mut self.events[e];
            event.unanswered &= view.get(cell) != event.value.as_ref();
            if event.unanswered {
                continue;
            }
            // Whoever started from a backup of this device had its answer.
            for &copied in all {
                let copy = &mut self.events[copied];
                let same = |(answer, until)| answer == e && made <= until;
                copy.unanswered &= !copy.carried.is_some_and(same);
            }
        }
    }

    pub(super) fn agreed(&mut self, device: usize, synced: Synced, view: &View) -> Seen {
        self.answered(device, self.events.len(), view);
        // Without an upload, this device took everything from the file.
        let taken = self.unasked(device, self.events.len(), view, synced);
        if let Some(server) = self.uploads.last_mut() {
            server.unasked.extend(taken);
        }
        let made = self.events.len();
        self.agreed.push(Copy::new(device, made, view.clone()));
        self.now()
    }

    pub(super) fn gave_up(&mut self, device: usize, since: usize) {
        for event in &mut self.events[since..] {
            event.given_up |= event.device == device;
        }
        for sent in &mut self.uploads {
            sent.forgotten |= sent.device == device && sent.made >= since;
        }
        self.copies.remove(&device);
        self.waited_for.remove(&device);
    }

    /// A backup keeps the note about an upload with answers. If that upload
    /// arrived, the restored copy takes the server's side without asking again.
    pub(super) fn answered_before(
        &mut self,
        device: usize,
        restored: usize,
        source: usize,
        open: Range<usize>,
    ) {
        let mut carried = Vec::new();
        for (cell, all) in &self.cells {
            let mut before = all.iter().rev().filter(|e| **e < open.end);
            let last = before.find(|e| self.events[**e].device == source);
            let Some(&e) = last.filter(|e| open.contains(e) && self.events[**e].theirs) else {
                continue;
            };
            let shown = all.last().copied().filter(|e| *e >= restored);
            carried.push((cell.clone(), e, shown));
        }
        for (cell, e, shown) in carried {
            let value = self.events[e].value.clone();
            let mut sent = self.uploads.iter().filter(|s| s.device == source);
            let arrived = sent.any(|s| {
                (e + 1..=open.end).contains(&s.made) && s.view.get(&cell) == value.as_ref()
            });
            let event = Event {
                value,
                parents: shown.into_iter().chain([e]).collect(),
                device,
                unanswered: !arrived,
                theirs: true,
                from: self.events[e].from.clone(),
                carried: Some((e, open.end)),
                label: "an answer in the backup".into(),
                ..Event::default()
            };
            self.add(&cell, event);
        }
    }

    /// What a backup brought back can have reached the server before it was
    /// made, with only the reply lost. The backup has the note about that. It
    /// can also have got there in a later try, which is the same upload if
    /// nothing changed in between.
    pub(super) fn knew(&mut self, device: usize, first: usize, source: usize, at: Seen) {
        if source != device {
            self.copies.insert(device, (source, at.events));
        }
        let noted = self.noted(source, at);
        if let Some(&last) = noted.iter().max() {
            self.waited_for.insert(device, last);
        }
        for (cell, all) in &self.cells {
            for &e in all.iter().filter(|e| **e >= first) {
                let value = self.events[e].value.as_ref();
                let mut noted = noted.iter().map(|&sent| &self.uploads[sent]);
                self.events[e].known = noted.any(|sent| sent.view.get(cell) == value);
            }
        }
    }

    /// The limit of a backup made between a lost reply and the next completed
    /// sync. Its note says what that upload brought, so something that its
    /// person had deleted since then is also deleted on the restored copy. If
    /// they took the deletion back later, nothing tells the copy. Its review
    /// counts the deletion, but doesn't ask.
    pub(super) fn deleted_before(
        &mut self,
        device: usize,
        source: usize,
        at: Seen,
        (synced, seen): Synced,
    ) {
        let noted = self.noted(source, at).into_iter();
        let Some(sent) = noted.filter(|&i| i >= seen.uploads).max() else {
            return;
        };
        let mut deleted = Vec::new();
        let new = self.uploads[sent].view.keys();
        for cell in new.filter(|cell| !synced.contains_key(*cell)) {
            let mut own = self.own(source, cell).into_iter();
            let last = own.rfind(|&e| e < at.events).map(|e| &self.events[e]);
            if let Some(last) = last.filter(|last| last.value.is_none()) {
                deleted.push((cell.clone(), last.parents.clone()));
            }
        }
        for (cell, parents) in deleted {
            let event = Event {
                parents,
                device,
                // It may go out again, but nobody asked for that.
                theirs: true,
                label: "a deletion in the backup".into(),
                ..Event::default()
            };
            self.add(&cell, event);
        }
    }

    /// The uploads that a backup from this device knows about.
    fn noted(&self, source: usize, at: Seen) -> Vec<usize> {
        let failed = self.tried.iter();
        let failed = failed.filter(|t| t.device == source && t.stored <= at.events);
        let again = failed.filter_map(|t| {
            let sent = self.uploads.get(t.before)?;
            (sent.device == source && sent.view == t.view).then_some(t.before)
        });
        let before = (0..at.uploads).filter(|&i| self.uploads[i].device == source);
        again.chain(before).collect()
    }

    /// The limit of a restored backup. It can't tell that something new was
    /// entered and sent after it was made. If the person enters that again and
    /// deletes it before the first sync, the server has a record that this
    /// copy knows nothing about, and the review lists it as a download. The
    /// phone's file doesn't have the last sync, and neither does a backup from
    /// before the first one was completed. There it goes for everything that
    /// the backup has no note about.
    pub(super) fn forgot(&self, device: usize, copy: &Restored, key: &str) -> bool {
        let known = |had: &BTreeSet<String>| {
            let sent = self.sent_by(copy.source, key);
            had.contains(key) || sent.is_empty() || self.noted_any(copy, &sent)
        };
        self.dropped(device, copy, key) && !copy.had.as_ref().is_some_and(known)
    }

    /// The backup lists what was waiting then. If the person deletes that on
    /// the copy and the server has it, only a question can settle it.
    pub(super) fn waited(&self, device: usize, copy: &Restored, key: &str) -> bool {
        let mut since = self.uploads[copy.uploads..].iter();
        copy.waiting.contains(key)
            && self.dropped(device, copy, key)
            && !self.noted_any(copy, &self.sent_by(copy.source, key))
            && !since.any(|sent| sent.device == device)
    }

    /// The person deleted this on a restored copy, which hasn't sent it since.
    /// On a phone it can also have been before the backup, if nobody was sent
    /// that. The file only lacks the record then.
    fn dropped(&self, device: usize, copy: &Restored, key: &str) -> bool {
        let deleted = self.cells.iter().any(|(cell, all)| {
            let mut own = all.iter().map(|&e| (e, &self.events[e]));
            let told = |e: usize| {
                let synced = |s: &Copy| s.device == copy.source && s.made > e;
                self.sent(cell, e) || self.agreed.iter().any(synced)
            };
            record(cell) == key
                && own.any(|(e, event)| {
                    let since = e >= copy.events && event.device == device;
                    let before = copy.had.is_none()
                        && e < copy.at.events
                        && event.device == copy.source
                        && !told(e);
                    event.value.is_none() && !event.given_up && (since || before)
                })
        });
        let sent = self.sent_by(device, key);
        deleted && sent.last().is_none_or(|&last| last < copy.uploads)
    }

    /// The uploads of this device that had this record.
    fn sent_by(&self, device: usize, key: &str) -> Vec<usize> {
        let has = |view: &View| view.keys().any(|cell| record(cell) == key);
        let all = self.uploads.iter().enumerate();
        let sent = all.filter(|(_, sent)| sent.device == device && has(&sent.view));
        sent.map(|(i, _)| i).collect()
    }

    /// The backup has the note about one of these uploads, which nobody had
    /// confirmed by then.
    fn noted_any(&self, copy: &Restored, sent: &[usize]) -> bool {
        let noted = self.noted(copy.source, copy.at);
        sent.iter().any(|i| *i >= copy.since && noted.contains(i))
    }

    /// The phone keeps one amount of water a day, so it shows what it hasn't
    /// synced as one pour. After a lost reply it sends only the part that the
    /// server doesn't have yet. The parts must add up to what it showed.
    pub(super) fn split_water(
        &mut self,
        device: usize,
        synced: Synced,
        before: &View,
        after: &View,
    ) {
        let pour = |cell: &str| -> Option<(String, i64)> {
            let (time, ml) = cell.strip_suffix("|pours")?.rsplit_once(' ')?;
            Some((time.to_owned(), ml.parse().ok()?))
        };
        let new: Vec<_> = after.keys().filter(|k| !before.contains_key(*k)).collect();
        for cell in &new {
            let Some((time, ml)) = pour(cell) else {
                continue;
            };
            let mut gone = before.keys().filter(|k| !after.contains_key(*k));
            let Some(shown) = gone.find(|k| pour(k).is_some_and(|(at, _)| at == time)) else {
                continue;
            };
            // Already noted, unless the person chose the whole amount again.
            let latest = |cell: &str| self.own(device, cell).pop();
            let standing = |e: usize| self.events[e].value.is_some();
            let taken_back = latest(cell).is_some_and(|e| !standing(e));
            let again = latest(shown).is_some_and(standing);
            if !taken_back && !again && !self.matching(cell, after.get(*cell)).is_empty() {
                continue;
            }
            let day = record(cell);
            let mut parts = vec![*cell];
            parts.extend(
                new.iter()
                    .copied()
                    .filter(|k| record(k) == day && *k != *cell && !self.own(device, k).is_empty()),
            );
            let ml_in = |cells: &[&String]| -> i64 {
                let pours = cells.iter().filter_map(|k| pour(k));
                pours.map(|pour| pour.1).sum()
            };
            // It can't tell that the last amount it knows as synced was
            // replaced since, so it may show the rest on top of that.
            let gone = before.keys().filter(|k| !after.contains_key(*k));
            let gone: Vec<_> = gone.filter(|k| record(k) == day).collect();
            let sum = ml_in(&parts);
            let whole = [vec![shown], gone];
            let Some(whole) = whole.into_iter().find(|cells| ml_in(cells) == sum) else {
                continue;
            };
            let label = format!("the phone split {sum} ml, of which {ml} ml are new");
            let pick = |view: &View, cells: &[&String]| -> View {
                let cells = cells.iter();
                cells.map(|k| ((*k).clone(), view[*k].clone())).collect()
            };
            let (old, split) = (pick(before, &whole), pick(after, &parts));
            // Only later edits change these parts together.
            self.splits
                .retain(|(d, s, _)| *d != device || !whole.contains(&s));
            self.edited(device, synced, &old, &split, false, &label);
            for shown in whole {
                let sent = parts.iter().map(|k| (device, shown.clone(), (*k).clone()));
                self.splits.extend(sent);
            }
        }
    }

    pub(super) fn now(&self) -> Seen {
        Seen {
            events: self.events.len(),
            uploads: self.uploads.len(),
        }
    }

    /// Every value in a diary must come from a person.
    pub(super) fn known(&self, view: &View) -> Result<()> {
        for (cell, value) in view {
            ensure!(
                !self.matching(cell, Some(value)).is_empty(),
                "Nobody entered {value:?} in {cell}{}",
                self.story(cell)
            );
        }
        Ok(())
    }

    fn ancestors(&self, start: &[usize]) -> HashSet<usize> {
        let (mut found, mut left) = (HashSet::new(), start.to_vec());
        while let Some(e) = left.pop() {
            if !self.events[e].unanswered && found.insert(e) {
                left.extend(&self.events[e].parents);
            }
        }
        found
    }

    /// Everything that these saves replaced.
    fn replaced(&self, by: impl Iterator<Item = usize>, void: &HashSet<usize>) -> HashSet<usize> {
        let mut replaced = HashSet::new();
        let mut left: Vec<_> = by.flat_map(|e| self.events[e].parents.clone()).collect();
        while let Some(e) = left.pop() {
            let event = &self.events[e];
            // An edit that reached the server was made on top of this one, so
            // both count, even if the device was given up later. One that was
            // undone in between makes no difference.
            let passed = event.given_up || void.contains(&e);
            if replaced.insert(e) && passed && !event.unanswered {
                left.extend(&event.parents);
            }
        }
        replaced
    }

    /// Everything that people replaced, without the edits that an answer for
    /// the server's side overruled. If nobody was asked, that can only be a
    /// deletion before a first contact.
    fn overwritten(&self, counts: &[usize], void: &HashSet<usize>) -> HashSet<usize> {
        let mut answers = counts.to_vec();
        answers.retain(|&e| {
            let event = &self.events[e];
            let deleted = |parent: &usize| self.events[*parent].value.is_none();
            event.theirs && (!event.implied || event.parents.iter().all(deleted))
        });
        let overruled = self.ancestors(&answers);
        let edits = counts.iter().copied();
        let edits = edits.filter(|e| !self.events[*e].theirs && !overruled.contains(e));
        self.replaced(edits, void)
    }

    /// The server's copy only counts for whoever set it. An edit that replaced
    /// that one replaces this answer too, also if it never saw it.
    fn stands(&self, e: usize, overwritten: &HashSet<usize>) -> bool {
        let from = &self.events[e].from;
        let source = |&e: &usize| !overwritten.contains(&e) && self.stands(e, overwritten);
        from.is_empty() || from.iter().any(source)
    }

    /// Nothing that a person saved and nobody replaced may be missing.
    pub(super) fn verify(&self, end: &View) -> Result<()> {
        self.known(end)?;
        let mut problems = String::new();
        let cells = self.cells.iter().rev();
        let mut cells: Vec<_> = cells.map(|(c, all)| (c, all, HashSet::new())).collect();
        while let Some((cell, all, dropped)) = cells.pop() {
            let last = end.get(cell);
            let mut void = dropped.clone();
            // Undone before any upload with it arrived. If the server got the
            // same change from somebody else, this device can take it for its
            // own, and the undo becomes an edit of it.
            let mut revived = Vec::new();
            let gone = |e: usize| {
                let event = &self.events[e];
                event.unanswered || (event.given_up && !self.sent(cell, e))
            };
            let undone = |e: usize| self.events[e].undone.iter();
            let undoes = |e: usize| {
                let mut all = successors(Some(e), |&e| self.events[e].again).flat_map(undone);
                undone(e).len() > 0 && !all.any(|&u| self.sent(cell, u))
            };
            for &e in all {
                let event = &self.events[e];
                if gone(e) {
                    void.insert(e);
                }
                if undoes(e) {
                    void.insert(e);
                    void.extend(&event.undone);
                    // This is what the person had before those, so it counts
                    // again, unless it had taken something back itself.
                    let mut back = event.again.filter(|_| !gone(e));
                    while let Some(older) = back.filter(|&older| undoes(older)) {
                        void.insert(older);
                        void.extend(&self.events[older].undone);
                        back = self.events[older].again;
                    }
                    if let Some(older) = back.filter(|&older| !gone(older)) {
                        void.remove(&older);
                    }
                    let copies = || self.tried.iter().chain(&self.uploads);
                    let tried = |u: &usize| copies().any(|sent| self.carries(sent, cell, *u));
                    revived.retain(|e| !event.undone.contains(e));
                    if event.value.as_ref() == last && event.undone.iter().any(tried) {
                        revived.push(e);
                    }
                }
            }
            let mut counts = all.clone();
            counts.retain(|e| !void.contains(e));
            let replaced = self.replaced(counts.iter().copied(), &void);
            let overwritten = self.overwritten(&counts, &void);
            let mut latest = counts.clone();
            latest.retain(|e| !replaced.contains(e));
            if fact(cell) && last.is_none() {
                // Removed from the library, and nothing refers to it.
                let live = format!("{}|live", record(cell));
                if !end.contains_key(&live) && !self.matching(&live, None).is_empty() {
                    continue;
                }
            }
            let mut current: Vec<usize> = latest
                .iter()
                .copied()
                .filter(|&e| self.events[e].value.as_ref() == last)
                .filter(|&e| self.stands(e, &overwritten))
                .collect();
            current.append(&mut revived);
            let origin = self.ancestors(&current);
            // Removing a value doesn't affect one that somebody else entered
            // independently.
            let separate = |e: usize| {
                self.events[e].value.is_none()
                    && !current.is_empty()
                    && (origin.is_disjoint(&self.ancestors(&[e])) || self.covered(cell, e, &void))
            };
            // The edits that gave way to the surviving one like that, or that
            // it took over. They had replaced others before.
            let mut gone = latest.clone();
            gone.retain(|&e| {
                let event = &self.events[e];
                let taken = || current.iter().any(|&edit| self.took_over(cell, edit, e));
                let other = !event.theirs && event.device != SERVER && !current.contains(&e);
                other && (separate(e) || taken())
            });
            let before = self.ancestors(&gone);
            let mut lost = Vec::new();
            for &e in latest.iter().filter(|e| !self.events[**e].theirs) {
                let event = &self.events[e];
                let same = event.value.as_ref() == last;
                // This device and the server agreed on the value, and then the
                // surviving edit replaced the same one. A merge of three
                // copies can't see that two people had set it.
                let agreed = || self.agreed.iter().any(|copy| self.carries(copy, cell, e));
                // Or somebody removed that row, and the surviving one is from
                // another import of it.
                let gone_too = before.iter().filter(|_| cell.ends_with("|minutes"));
                let returned = (self.sent(cell, e) || agreed() || event.known)
                    && (origin.iter().chain(gone_too))
                        .any(|&a| self.events[a].value == event.value);
                // The surviving edit was made by somebody who had that upload,
                // or by somebody who took over an edit of such a person.
                let there = |a: &usize| origin.contains(a) || before.contains(a);
                let repeated = || self.repeats(cell, e).iter().any(there);
                let taken = || gone.iter().any(|&edit| self.took_over(cell, edit, e));
                let excused = same || separate(e) || returned;
                if !excused && !repeated() && !taken() {
                    lost.push(e);
                }
            }
            let settled = lost.iter().copied().filter(|&e| self.events[e].settled);
            let settled: HashSet<_> = settled.collect();
            if !settled.is_empty() {
                cells.push((cell, all, &dropped | &settled));
                continue;
            }
            if cell.ends_with("|created") && last.is_some() {
                // Every row has one time, unless it was imported more than
                // once. Then it only has to be from one of the imports.
                lost.clear();
            }
            for e in lost {
                writeln!(problems, "LOST {cell}: {:?} (#{e})", self.events[e].value)?;
            }
            let explained = last.is_none() && latest.is_empty();
            if current.is_empty() && !explained {
                writeln!(problems, "STALE {cell}: ended as {last:?}")?;
            }
            if problems.len() > 4000 {
                break;
            }
        }
        let first = problems.lines().next().unwrap_or_default().to_owned();
        let named = first
            .split_once(' ')
            .and_then(|(_, s)| s.split_once(": "))
            .map_or("", |s| s.0);
        ensure!(problems.is_empty(), "{problems}{}", self.story(named));
        Ok(())
    }

    fn story(&self, cell: &str) -> String {
        let mut text = format!("\nHistory of {cell}:");
        for &e in self.cells.get(cell).into_iter().flatten() {
            let event = &self.events[e];
            let _ = write!(
                text,
                "\n  #{e} device {} set {:?} over {:?} ({}){}{}{}{}",
                event.device,
                event.value,
                event.parents,
                event.label,
                if event.theirs {
                    ", the server's copy"
                } else {
                    ""
                },
                if event.unanswered {
                    ", never took effect"
                } else {
                    ""
                },
                if event.undone.is_empty() {
                    ""
                } else {
                    ", back to the synced value"
                },
                if event.given_up { ", given up" } else { "" },
            );
        }
        for (list, what) in [(&self.uploads, "saved"), (&self.tried, "not saved")] {
            for copy in list {
                let Copy { device, made, .. } = copy;
                let value = copy.view.get(cell);
                let _ = write!(text, "\n  {what}: device {device} after #{made}");
                if copy.stored > *made {
                    let _ = write!(text, ", arrived after #{}", copy.stored);
                }
                let _ = write!(text, ": {value:?}");
            }
        }
        text
    }
}

/// One note on several devices. A test says what the sync made of it.
struct Note {
    all: Oracle,
    /// What each device shows, and what it last received.
    devices: Vec<(View, View, Seen)>,
}

impl Note {
    /// Every device has this note already.
    fn on(devices: usize, text: &str) -> Self {
        let mut note = Self {
            all: Oracle::default(),
            devices: vec![Default::default(); devices],
        };
        note.types(0, text);
        for device in 0..devices {
            note.syncs(device, text);
        }
        note
    }

    fn view(text: &str) -> View {
        let text = Some(text).filter(|text| !text.is_empty());
        let note = text.map(|text| ("note/2026-03-04".to_owned(), text.to_owned()));
        note.into_iter().collect()
    }

    fn uploads(&self) -> usize {
        self.all.uploads.len()
    }

    fn types(&mut self, device: usize, text: &str) {
        self.changes(device, text, false);
    }

    fn changes(&mut self, device: usize, text: &str, automatic: bool) {
        let (shown, synced, seen) = &mut self.devices[device];
        let new = Self::view(text);
        let synced = (&*synced, *seen);
        self.all
            .edited(device, synced, shown, &new, automatic, "changed");
        *shown = new;
    }

    /// This upload arrives, but not the reply.
    fn sends(&mut self, device: usize, text: &str) {
        let (_, synced, seen) = &self.devices[device];
        let (synced, made) = ((synced, *seen), self.all.now().events);
        self.all
            .uploaded(device, synced, made, 0..0, Self::view(text), true);
    }

    /// A completed sync, with an upload if it changes the server's note.
    fn syncs(&mut self, device: usize, text: &str) {
        let view = Self::view(text);
        if self.all.uploads.last().map(|last| &last.view) != Some(&view) {
            self.sends(device, text);
        }
        let (_, synced, seen) = &self.devices[device];
        let seen = self.all.agreed(device, (synced, *seen), &view);
        self.devices[device] = (view.clone(), view, seen);
    }

    /// This device's version stays, or the server's. Returns the upload that
    /// says so.
    fn answers(&mut self, device: usize, ours: bool, asked: bool) -> (Answers, usize, View) {
        let there = self.all.uploads[self.uploads() - 1].view.clone();
        let (shown, synced, seen) = &self.devices[device];
        let cell = "note/2026-03-04".to_owned();
        let choice = Choice {
            here: shown.get(&cell).cloned(),
            there: there.get(&cell).cloned(),
            cell,
            ours,
            asked,
        };
        let answers = self.all.chose(device, (synced, *seen), vec![choice]);
        let next = if ours { shown.clone() } else { there };
        (answers, self.all.now().events, next)
    }

    /// That upload arrives, but not the reply.
    fn arrives(&mut self, device: usize, (answers, made, view): (Answers, usize, View)) {
        self.all.took_effect(&answers, &view);
        let (_, synced, seen) = &self.devices[device];
        self.all
            .uploaded(device, (synced, *seen), made, 0..0, view, true);
    }

    /// The server's version stays, because the person chose it or without a
    /// question, as at a first contact. If that upload arrives, its reply gets
    /// lost.
    fn gives_way(&mut self, device: usize, asked: bool, arrives: bool) {
        let sent = self.answers(device, false, asked);
        if arrives {
            self.arrives(device, sent);
        }
    }

    fn put_back(&mut self, text: &str, by_hand: Option<usize>) {
        self.all.restored(Self::view(text), by_hand);
    }

    /// This device becomes what the first one was `at` that time.
    fn restores(
        &mut self,
        device: usize,
        backup: (View, View, Seen),
        at: Seen,
        phone: bool,
    ) -> Restored {
        let (shown, synced, seen) = &backup;
        let since = if device == 0 { at.events } else { 0 };
        self.all.gave_up(device, since);
        let now = self.all.now();
        let since = Seen {
            events: now.events,
            ..*seen
        };
        self.all
            .edited(device, (synced, since), synced, shown, false, "restored");
        self.all.knew(device, now.events, 0, at);
        if !phone {
            self.all.deleted_before(device, 0, at, (synced, *seen));
        }
        let [synced_then, shown_then] = [synced, shown].map(records);
        let copy = Restored {
            source: 0,
            at,
            had: (!phone).then(|| &synced_then | &shown_then),
            waiting: if phone {
                BTreeSet::new()
            } else {
                &shown_then - &synced_then
            },
            since: seen.uploads,
            events: now.events,
            uploads: now.uploads,
        };
        self.devices[device] = backup;
        copy
    }

    fn ends(&mut self, text: &str) -> Result<()> {
        for device in 0..self.devices.len() {
            self.syncs(device, text);
        }
        self.all.verify(&Self::view(text))
    }
}

/// The glasses of one day.
fn day(pours: &[(&str, u32)]) -> View {
    let cell = |(at, ml): &(&str, u32)| format!("water/2026-03-04|{at} {ml}|pours");
    pours.iter().map(|p| (cell(p), number(1.0))).collect()
}

/// The phone shows 100 ml as synced. It sent 9 ml instead, didn't hear back,
/// and then the person set 154 ml or 400 ml.
#[test]
fn a_phone_splits_water_without_changing_the_amount() -> Result<()> {
    let result = |shown: &[(&str, u32)], sent: &[(&str, u32)]| {
        let mut all = Oracle::default();
        let (none, first, second) = (View::new(), day(&[("08:00", 100)]), day(&[("09:00", 9)]));
        let synced = (&first, all.now());
        all.edited(0, synced, &none, &first, false, "poured");
        all.edited(0, synced, &first, &second, false, "corrected");
        all.edited(0, synced, &second, &day(shown), false, "poured");
        all.split_water(0, synced, &day(shown), &day(sent));
        all.verify(&day(sent))
    };
    let shown = [("08:00", 100), ("10:00", 300)];
    result(&shown, &shown)?;
    result(&shown, &[("09:00", 9), ("10:00", 391)])?;
    result(&[("10:00", 154)], &[("09:00", 9), ("10:00", 145)])?;
    for (shown, last) in [(&shown[..], 291), (&shown, 400), (&[("10:00", 154)], 154)] {
        let sent = [("09:00", 9), ("10:00", last)];
        ensure!(result(shown, &sent).is_err(), "Another amount: {last}");
    }
    Ok(())
}

/// The person corrects the day's water again and again, and no upload gets a
/// reply, also if it goes out twice. The phone shows one amount and sends the
/// rest of it as a new glass. No glass that the server has may be missing from
/// the last amount.
#[test]
fn a_glass_counts_after_several_lost_replies() -> Result<()> {
    let result = |tries: usize, end: &[(&str, u32)]| {
        let mut all = Oracle::default();
        let (none, never) = (View::new(), all.now());
        let mut shown = View::new();
        for (amount, sent) in [
            (("08:00", 100), &[("08:00", 100)][..]),
            (("09:00", 150), &[("08:00", 100), ("09:00", 50)]),
            (("10:00", 200), &[]),
            (
                ("11:00", 300),
                &[("08:00", 100), ("09:00", 50), ("11:00", 150)],
            ),
        ] {
            let before = std::mem::replace(&mut shown, day(&[amount]));
            all.edited(0, (&none, never), &before, &shown, false, "corrected");
            for _ in 0..tries * usize::from(!sent.is_empty()) {
                let made = all.now().events;
                all.split_water(0, (&none, never), &shown, &day(sent));
                let parts = made..all.now().events;
                all.uploaded(0, (&none, never), made, parts, day(sent), true);
            }
        }
        all.verify(&day(end))
    };
    for tries in [1, 2] {
        result(tries, &[("08:00", 100), ("09:00", 50), ("11:00", 150)])?;
        for wrong in [
            &[("09:00", 50), ("11:00", 150)][..],
            &[("08:00", 100), ("11:00", 150)],
            &[("08:00", 100), ("09:00", 50)],
            &[("10:00", 200)],
        ] {
            ensure!(
                result(tries, wrong).is_err(),
                "Another amount after {tries} tries: {wrong:?}"
            );
        }
    }
    Ok(())
}

/// A person enters what this device had already sent without being told. That
/// edit may only disappear under one by somebody who had the upload, even if
/// everybody has seen the same value long ago.
#[test]
fn a_repeated_value_is_only_replaced_by_somebody_who_saw_it() -> Result<()> {
    let result = |saw_it: bool| {
        let mut note = Note::on(3, "");
        note.types(1, "New");
        note.syncs(1, "New");
        note.types(1, "Old");
        for device in [1, 0, 2] {
            note.syncs(device, "Old");
        }
        note.types(1, "New");
        note.syncs(1, "New");
        if saw_it {
            note.syncs(2, "New");
        }
        // Device 0 shows the old note. Its upload has the new one, and the
        // reply gets lost.
        note.sends(0, "New");
        let typed = note.all.now().events;
        note.types(0, "New");
        note.types(2, "Other");
        note.syncs(2, "Other");
        (note.ends("Other"), format!("Some(\"New\") (#{typed})"))
    };
    result(true).0?;
    let (found, lost) = result(false);
    let problems = found.unwrap_err().to_string();
    ensure!(problems.contains(&lost), "{problems}");
    Ok(())
}

/// The one limit: a device sends its changes again, over what somebody else
/// did about them. It takes a lost reply and a server's file that was put back
/// by hand to before that upload. Without either of these, or once the device
/// was told, the other person's work must survive.
#[test]
fn work_is_only_covered_after_a_lost_reply_and_a_file_put_back_by_hand() -> Result<()> {
    // An edit, something new, two edits, and an edit before the deletion.
    let edits = [
        ("Old", vec!["New"]),
        ("", vec!["New"]),
        ("Old", vec!["Between", "New"]),
        ("Old", vec!["Between", ""]),
    ];
    for (old, typed) in edits {
        let result = |case: &str| {
            let mut note = Note::on(2, old);
            let mut copied = note.uploads();
            for text in &typed {
                note.types(0, text);
            }
            let new = typed[typed.len() - 1];
            if case == "the reply came" {
                note.syncs(0, new);
            } else {
                note.sends(0, new);
            }
            note.syncs(1, new);
            note.types(1, old);
            if case == "the file still names the upload" {
                note.syncs(1, old);
                copied = note.uploads();
            }
            let by_hand = case != "the server restored it";
            note.put_back(old, by_hand.then_some(copied));
            note.syncs(1, old);
            note.syncs(0, new);
            if case == "the device was told since" {
                note.syncs(1, new);
                note.types(1, old);
                note.syncs(1, old);
                note.syncs(0, new);
            }
            note.ends(new)
        };
        result("the one limit")?;
        for case in [
            "the reply came",
            "the file still names the upload",
            "the server restored it",
            "the device was told since",
        ] {
            ensure!(result(case).is_err(), "{case}: {old:?}, {typed:?}");
        }
    }
    Ok(())
}

/// The same limit the other way round: a device added something and removed it
/// again. Another device brings it back and changes it, so the first one can't
/// recognize it.
#[test]
fn a_removal_is_only_undone_by_a_change_to_what_was_brought_back() -> Result<()> {
    let result = |case: &str| {
        let mut note = Note::on(2, "");
        let mut copied = note.uploads();
        note.types(0, "New");
        note.sends(0, "New");
        note.syncs(1, "New");
        let named = case == "the file still names the upload";
        if named {
            copied = note.uploads();
        }
        note.types(0, "");
        if case == "the reply came" {
            note.syncs(0, "");
        }
        let by_hand = case != "the server restored it";
        note.put_back(if named { "New" } else { "" }, by_hand.then_some(copied));
        note.syncs(1, "New");
        let mut end = "New";
        if case != "nobody changed it" {
            end = "Changed";
            note.types(1, end);
            note.syncs(1, end);
        }
        note.syncs(0, end);
        if case == "the device was told since" {
            note.types(0, "");
            note.syncs(0, "");
        }
        note.ends(end)
    };
    result("the one limit")?;
    for case in [
        "nobody changed it",
        "the reply came",
        "the file still names the upload",
        "the server restored it",
        "the device was told since",
    ] {
        ensure!(result(case).is_err(), "{case}");
    }
    Ok(())
}

/// A backup has the note about a failed upload. The same upload went out again
/// later, unchanged, and arrived. So the backup knows what others replaced.
/// Once the server went on in between, that was another upload.
#[test]
fn a_backup_only_knows_the_upload_that_its_note_is_about() -> Result<()> {
    let result = |between: bool| {
        let mut note = Note::on(2, "Old");
        note.types(0, "New");
        let (shown, synced, seen) = note.devices[0].clone();
        let at = note.all.now();
        note.all
            .uploaded(0, (&synced, seen), at.events, 0..0, shown.clone(), false);
        note.types(1, "Between");
        note.types(1, "Old");
        if between {
            note.sends(1, "Old");
        }
        note.sends(0, "New");
        note.syncs(1, "New");
        note.types(1, "Other");
        note.syncs(1, "Other");
        note.syncs(0, "Other");
        note.all.gave_up(0, at.events);
        let since = Seen {
            events: note.all.now().events,
            ..seen
        };
        note.all
            .edited(0, (&synced, since), &synced, &shown, false, "restored");
        note.all.knew(0, since.events, 0, at);
        note.devices[0] = (shown, synced, since);
        note.syncs(0, "Other");
        note.ends("Other")
    };
    result(false)?;
    ensure!(result(true).is_err(), "Nobody was asked");
    Ok(())
}

/// Three people deleted or changed the same note. The server's version only
/// stays if each of them chose it. A first contact brings a deleted one back
/// without asking.
#[test]
fn every_edit_needs_its_own_answer() -> Result<()> {
    let result = |asked: [Option<bool>; 3]| {
        let mut note = Note::on(4, "");
        note.types(0, "New");
        for device in 0..4 {
            note.syncs(device, "New");
        }
        for (device, text) in [(1, ""), (2, "Other"), (3, "")] {
            note.types(device, text);
        }
        for (device, asked) in (1..).zip(asked) {
            if let Some(asked) = asked {
                note.gives_way(device, asked, true);
            }
        }
        note.ends("New")
    };
    let (chose, unasked) = (Some(true), Some(false));
    result([chose; 3])?;
    result([unasked, chose, chose])?;
    for wrong in [[chose, chose, None], [chose, unasked, chose]] {
        ensure!(
            result(wrong).is_err(),
            "Nobody asked one of them: {wrong:?}"
        );
    }
    Ok(())
}

/// The person deletes the note and then takes the server's after all. That
/// upload never arrives, so they answer again. Then they delete the note once
/// more, and only a first contact may bring it back without asking.
#[test]
fn a_lost_answer_doesnt_count_for_a_later_deletion() -> Result<()> {
    for first_contact in [true, false] {
        let mut note = Note::on(2, "Old");
        note.types(0, "");
        note.gives_way(0, true, false);
        note.gives_way(0, true, true);
        note.syncs(0, "Old");
        note.types(0, "");
        if first_contact {
            note.gives_way(0, false, true);
        }
        note.syncs(0, "Old");
        let result = note.ends("Old");
        ensure!(
            result.is_ok() == first_contact,
            "{first_contact}: {result:?}"
        );
    }
    Ok(())
}

/// The upload with an answer gets no reply, so the person is asked again. The
/// last answer counts, also if the first upload arrives before or after it.
#[test]
fn the_last_answer_counts() -> Result<()> {
    for mine in ["", "Mine"] {
        for (first, last) in [(true, true), (true, false), (false, true), (false, false)] {
            for arrives in ["never", "before", "after"] {
                for end in [mine, "Theirs"] {
                    let mut note = Note::on(2, "Old");
                    note.types(1, "Theirs");
                    note.syncs(1, "Theirs");
                    note.types(0, mine);
                    let right = if last { mine } else { "Theirs" };
                    let mut sent = Some(note.answers(0, first, true));
                    let (answers, _, _) = note.answers(0, last, true);
                    if let Some(sent) = sent.take_if(|_| arrives == "before") {
                        note.arrives(0, sent);
                    }
                    note.all.took_effect(&answers, &Note::view(right));
                    note.syncs(0, right);
                    if let Some(sent) = sent.take_if(|_| arrives == "after") {
                        note.arrives(0, sent);
                    }
                    let result = note.ends(end);
                    ensure!(
                        result.is_ok() == (end == right),
                        "{mine:?}, {first} then {last}, the first arrives {arrives}, {end:?}: {result:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

/// The server has this device's note, but the reply got lost. The person
/// deletes it, types it again and so on. What they did last counts.
#[test]
fn a_deletion_counts_again_when_the_person_goes_back_to_it() -> Result<()> {
    let typed = ["", "New", "", "New", ""];
    for steps in 1..=typed.len() {
        for end in ["New", ""] {
            let mut note = Note::on(2, "");
            note.types(0, "New");
            note.sends(0, "New");
            for text in &typed[..steps] {
                note.types(0, text);
            }
            let result = note.ends(end);
            let right = end == typed[steps - 1];
            ensure!(
                result.is_ok() == right,
                "{steps} steps, {end:?}: {result:?}"
            );
        }
    }
    Ok(())
}

/// A device deleted a note that a restored server still has. At their first
/// contact the server's version stays, but the reply gets lost. The person
/// types something and takes it back, which takes nothing else back.
#[test]
fn nobody_takes_back_what_they_were_never_shown() -> Result<()> {
    let result = |case: &str| {
        let mut note = Note::on(2, "Old");
        note.types(0, "");
        note.syncs(0, "");
        note.syncs(1, "");
        note.put_back("Old", None);
        note.gives_way(0, false, case != "it never arrived");
        if case == "it was on the screen" {
            note.syncs(0, "Old");
        }
        note.types(0, "Text");
        if case != "the text stayed" {
            note.types(0, "");
        }
        note.ends("Old")
    };
    result("the reply was lost")?;
    for case in [
        "it never arrived",
        "it was on the screen",
        "the text stayed",
    ] {
        ensure!(result(case).is_err(), "{case}");
    }
    Ok(())
}

/// Somebody takes the server's note, but the reply gets lost. They type
/// something and take it back. The screen is as it was when they answered, so
/// that doesn't take the answer back. Going back further does.
#[test]
fn an_answer_stays_when_the_screen_is_as_it_was_then() -> Result<()> {
    let result = |edited: bool, end: &str| {
        let mut note = Note::on(2, "Old");
        note.types(1, "New");
        note.syncs(1, "New");
        if edited {
            note.types(0, "Mine");
        }
        note.gives_way(0, true, true);
        note.types(0, "Text");
        note.types(0, "Old");
        note.ends(end)
    };
    result(false, "New")?;
    ensure!(result(false, "Old").is_err(), "The answer is gone");
    ensure!(result(true, "New").is_err(), "They went back further");
    Ok(())
}

/// Somebody deletes a note, and somebody else brings the same one back. An
/// edit of the old one replaces it. A device that had passed the deletion on
/// without being told adds nothing by deleting the note as well.
#[test]
fn an_edit_can_take_over_a_note_that_was_deleted_in_between() -> Result<()> {
    let result = |case: &str| {
        let mut note = Note::on(4, "Old");
        note.types(2, "New");
        if case == "its upload still had the note" {
            note.sends(3, "Old");
        }
        note.types(0, "");
        note.syncs(0, "");
        if case != "its upload still had the note" {
            note.sends(3, "");
        }
        note.syncs(1, "");
        if case != "nobody brought it back" {
            note.types(1, "Old");
            note.syncs(1, "Old");
        }
        if case == "the device was told" {
            note.syncs(3, "Old");
        }
        note.syncs(2, "New");
        note.types(3, "");
        note.ends("New")
    };
    result("the device passed it on")?;
    for case in [
        "its upload still had the note",
        "nobody brought it back",
        "the device was told",
    ] {
        ensure!(result(case).is_err(), "{case}");
    }
    Ok(())
}

/// Somebody changes a note and changes it back. A device that only knows the
/// first version, from a sync or from an upload of its own, deletes that. Then
/// somebody else's own note arrives.
#[test]
fn a_deletion_can_take_over_a_note_that_was_changed_back() -> Result<()> {
    let result = |case: &str| {
        let mut note = Note::on(3, "");
        note.types(2, "Other");
        note.types(0, "Old");
        if case == "its upload got no reply" {
            note.sends(0, "Old");
        } else {
            note.syncs(0, "Old");
        }
        note.syncs(1, "Old");
        note.types(1, "New");
        note.syncs(1, "New");
        if case == "it had received the change" {
            note.syncs(0, "New");
        }
        note.types(1, "Old");
        note.syncs(1, "Old");
        if case != "nobody deleted it" {
            note.types(0, "");
            note.syncs(0, "");
        }
        note.syncs(2, "Other");
        note.ends("Other")
    };
    result("it only knows the first version")?;
    result("its upload got no reply")?;
    for case in ["it had received the change", "nobody deleted it"] {
        ensure!(result(case).is_err(), "{case}");
    }
    Ok(())
}

/// The person deletes a note on a restored copy before its first sync, and
/// the server has one for that day.
#[test]
fn a_restored_copy_only_forgets_what_its_backup_cant_know() -> Result<()> {
    let result = |case: &str, phone: bool| {
        let mut note = Note::on(2, "");
        let later = case == "it was sent after the backup";
        let waiting = ["it was waiting", "it was sent again"].contains(&case);
        if !later {
            note.types(0, "New");
        }
        match case {
            "the last sync had it" => note.syncs(0, "New"),
            "an upload had arrived" => {
                note.sends(0, "New");
                note.types(0, "");
            }
            _ => {}
        }
        let (backup, at) = (note.devices[0].clone(), note.all.now());
        if later {
            note.types(0, "New");
        }
        if later || waiting {
            note.syncs(0, "New");
        }
        note.syncs(1, "New");
        let empty = backup.0.is_empty();
        let copy = note.restores(0, backup, at, phone);
        let key = "note/2026-03-04";
        if empty {
            note.types(0, "New");
        }
        if case == "it was sent again" {
            note.sends(0, "New");
        }
        note.types(0, "");
        let waited = note.all.waited(0, &copy, key);
        assert_eq!(waited, case == "it was waiting" && !phone, "{case}");
        if note.all.forgot(0, &copy, key) {
            note.gives_way(0, false, true);
        } else if waited {
            return Err(anyhow!("Only an answer settles it"));
        }
        note.ends("New")
    };
    result("it was sent after the backup", false)?;
    let known = [
        "it was waiting",
        "the last sync had it",
        "an upload had arrived",
    ];
    for case in known.iter().chain(&["it was sent after the backup"]) {
        result(case, true).with_context(|| format!("On a phone: {case}"))?;
    }
    for case in known.iter().chain(&["it was sent again"]) {
        ensure!(result(case, false).is_err(), "{case}");
    }
    let sent_again = result("it was sent again", true);
    ensure!(sent_again.is_err(), "The phone sent it again");
    Ok(())
}

/// The person deletes a note while a phone sends it, and then exports a
/// backup. The file doesn't say that anything was deleted.
#[test]
fn a_phones_backup_doesnt_say_what_was_deleted_before_it() -> Result<()> {
    let result = |case: &str, phone: bool| {
        let mut note = Note::on(2, "");
        note.types(0, "New");
        note.sends(0, "New");
        let edited = case == "it was changed";
        note.types(0, if edited { "Other" } else { "" });
        match case {
            "the deletion was sent" => note.sends(0, ""),
            "the deletion was synced" => note.syncs(0, ""),
            "it was entered again" => note.types(0, "Other"),
            _ => {}
        }
        let (backup, at) = (note.devices[0].clone(), note.all.now());
        note.syncs(1, "New");
        let copy = note.restores(0, backup, at, phone);
        if note.all.forgot(0, &copy, "note/2026-03-04") {
            note.gives_way(0, false, true);
        }
        note.ends("New")
    };
    result("it was deleted", true)?;
    ensure!(result("it was deleted", false).is_err(), "On a computer");
    for case in [
        "the deletion was sent",
        "the deletion was synced",
        "it was entered again",
        "it was changed",
    ] {
        ensure!(result(case, true).is_err(), "{case}");
    }
    Ok(())
}

/// Two people delete the same note. The second one's upload arrives, but not
/// the reply, and then they take their deletion back, perhaps twice. Somebody
/// else may have changed the note before they hear of any of this.
#[test]
fn a_deletion_that_was_sent_after_the_same_one_can_be_taken_back() -> Result<()> {
    let result = |first: bool, second: bool, twice: bool, last: &str| {
        let mut note = Note::on(3, "Old");
        note.types(2, last);
        note.types(0, "");
        if first {
            note.syncs(0, "");
        }
        note.types(1, "");
        if second {
            note.sends(1, "");
        }
        note.types(1, "Old");
        if twice {
            note.types(1, "");
            note.types(1, "Old");
        }
        note.syncs(1, "Old");
        note.syncs(2, last);
        note.ends(last)
    };
    for last in ["Old", "Other"] {
        for twice in [false, true] {
            let case = format!("{last}, twice: {twice}");
            result(true, true, twice, last).context(case.clone())?;
            let never = result(true, false, twice, last);
            ensure!(never.is_err(), "The second never arrived. {case}");
            let unsent = result(false, true, twice, last);
            ensure!(unsent.is_err(), "The first wasn't sent yet. {case}");
        }
    }
    Ok(())
}

/// An automatic template puts a meal back that somebody had cut from the day.
/// It never brings back what it only added itself.
#[test]
fn an_automatic_template_can_change_a_day_back() -> Result<()> {
    let result = |synced: bool, template: Option<usize>| {
        let mut note = Note::on(2, "Old");
        note.types(0, "New");
        if synced {
            note.syncs(0, "New");
            note.syncs(1, "New");
        }
        if let Some(device) = template {
            note.changes(device, "Old", true);
        }
        note.ends("Old")
    };
    result(false, Some(0))?;
    result(true, Some(0))?;
    result(true, Some(1))?;
    ensure!(result(false, Some(1)).is_err(), "It changed nothing there");
    ensure!(result(false, None).is_err(), "Not sent, no template");
    ensure!(result(true, None).is_err(), "Synced, no template");

    let mut note = Note::on(2, "");
    note.changes(0, "Added", true);
    note.syncs(0, "Added");
    note.types(0, "");
    note.syncs(0, "");
    note.changes(1, "Added", true);
    note.ends("")
}

/// A note reaches the server, but not the reply. The person deletes it, makes a
/// backup and takes the deletion back. On a restored copy it's still deleted.
#[test]
fn a_restored_copy_repeats_a_deletion_that_was_taken_back() -> Result<()> {
    let result = |case: &str, device: usize, phone: bool, end: &str| {
        let mut note = Note::on(3, "");
        note.types(0, "New");
        if case != "it never arrived" {
            note.sends(0, "New");
        }
        if case != "nobody deleted it" {
            note.types(0, "");
        }
        if case == "the deletion was sent" {
            note.sends(0, "");
        }
        let (backup, at) = (note.devices[0].clone(), note.all.now());
        let changed = case == "another note followed";
        let last = if changed { "Other" } else { "New" };
        if case != "nobody deleted it" {
            note.types(0, last);
        }
        note.sends(0, last);
        note.syncs(0, last);
        note.syncs(1, last);
        note.restores(device, backup, at, phone);
        note.ends(end)
    };
    for device in [0, 2] {
        result("it was deleted", device, false, "")?;
        let kept = result("it was deleted", device, false, "New");
        ensure!(kept.is_err(), "Nobody was asked");
        let phone = result("it was deleted", device, true, "");
        ensure!(phone.is_err(), "On a phone");
        for case in [
            "it never arrived",
            "nobody deleted it",
            "the deletion was sent",
            "another note followed",
        ] {
            let lost = result(case, device, false, "");
            ensure!(lost.is_err(), "{device}: {case}");
        }
    }
    // Somebody was asked about that deletion and kept the note. The next upload
    // had it again.
    let mut note = Note::on(3, "");
    note.types(0, "New");
    note.sends(0, "New");
    note.syncs(1, "New");
    note.types(0, "");
    note.sends(0, "");
    let answer = note.answers(1, true, true);
    note.arrives(1, answer);
    note.sends(0, "New");
    let (backup, at) = (note.devices[0].clone(), note.all.now());
    note.restores(2, backup, at, false);
    note.ends("New")?;

    // The backup lists it as waiting if the last completed sync had it.
    let mut note = Note::on(1, "Old");
    note.types(0, "New");
    note.sends(0, "New");
    note.types(0, "");
    let (backup, at) = (note.devices[0].clone(), note.all.now());
    note.restores(0, backup, at, false);
    let mut events = note.all.events.iter();
    ensure!(!events.any(|event| event.label.contains("in the backup")));

    // This backup has the note, only with another text.
    let mut note = Note::on(1, "");
    note.types(0, "New");
    note.sends(0, "New");
    note.types(0, "Newer");
    let (backup, at) = (note.devices[0].clone(), note.all.now());
    note.syncs(0, "Newer");
    note.restores(0, backup, at, false);
    note.ends("Newer")
}

/// A copy of another computer's diary leaves out what was waiting there, but
/// the reply gets lost. The person deletes it from the screen as well. The first
/// computer still has it, and sends it. If it had sent it before the backup,
/// the deletion counts.
#[test]
fn a_copy_only_deletes_its_own_version_of_a_note() -> Result<()> {
    let result = |waiting: bool| {
        let mut note = Note::on(2, "");
        note.types(0, "New");
        if !waiting {
            note.syncs(0, "New");
        }
        let (backup, at) = (note.devices[0].clone(), note.all.now());
        note.restores(1, backup, at, false);
        if waiting {
            note.gives_way(1, true, true);
            note.syncs(0, "New");
        }
        note.types(1, "");
        note.ends("New")
    };
    result(true)?;
    ensure!(result(false).is_err(), "It was sent before the backup");
    Ok(())
}

/// Nobody had sent anything when these devices last synced.
#[test]
fn a_file_put_back_by_hand_can_be_older_than_every_upload_a_device_has_seen() -> Result<()> {
    let result = |by_hand: bool| {
        let mut note = Note {
            all: Oracle::default(),
            devices: vec![Default::default(); 2],
        };
        let copied = note.uploads();
        note.types(0, "New");
        note.sends(0, "New");
        note.syncs(1, "New");
        note.types(1, "");
        note.put_back("", by_hand.then_some(copied));
        note.syncs(1, "");
        note.syncs(0, "New");
        note.ends("New")
    };
    result(true)?;
    ensure!(result(false).is_err(), "Nobody was asked");
    Ok(())
}

/// Nothing arrived before. The server's file is again what somebody made a
/// change to, so that change replaces it as usual. A restored diary must not
/// be replaced without a question.
#[test]
fn a_change_goes_on_top_of_a_file_put_back_by_hand() -> Result<()> {
    let result = |by_hand: bool| {
        let mut note = Note::on(3, "Old");
        note.types(1, "Other");
        note.types(0, "New");
        note.syncs(0, "New");
        let copied = note.uploads();
        note.types(0, "Old");
        note.put_back("New", by_hand.then_some(copied));
        note.syncs(0, "Old");
        note.syncs(1, "Other");
        note.ends("Other")
    };
    result(true)?;
    ensure!(result(false).is_err(), "Nobody was asked");
    Ok(())
}
