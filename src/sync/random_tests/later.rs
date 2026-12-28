//! One device already runs a later version, which adds kinds of records and
//! fields that nobody here knows. They have to go around like everything else
//! until the later version changes them, or a person deletes their record.
use super::probes::{automatic, day, eat, on, reviewed};
use super::*;
use serde_json::Map;
use std::io::{Read, Write};

/// The later version, as the server sees it.
struct Later<'a> {
    server: &'a Server,
    token: String,
}

impl<'a> Later<'a> {
    fn new(server: &'a Server) -> Result<Self> {
        let token = server.pair()?;
        Ok(Self { server, token })
    }

    fn saves(
        &self,
        schema: u32,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<()>,
    ) -> Result<()> {
        let mut diary = self.server.diary()?;
        let last = diary["history"].as_array().and_then(|ids| ids.last());
        let last = last.cloned();
        let fields = diary.as_object_mut().context("diary")?;
        fields.remove("history");
        fields.extend(last.map(|id| ("parent".into(), id)));
        fields.insert("next".into(), json!(history::new_id()));
        fields.insert("schema".into(), json!(schema));
        change(diary["records"].as_object_mut().context("records")?)?;
        let body = diary.to_string();
        let address = self.server.url.trim_start_matches("http://");
        let mut stream = std::net::TcpStream::connect(address)?;
        write!(
            stream,
            "PUT /v1/diary HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.token,
            body.len()
        )?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply)?;
        ensure!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        self.server.take_sent();
        Ok(())
    }

    fn changes(&self, change: impl FnOnce(&mut Map<String, Value>) -> Result<()>) -> Result<()> {
        self.saves(SCHEMA, change)
    }
}

fn records(server: &Server) -> Result<Value> {
    Ok(server.diary()?["records"].take())
}

/// The key of the only record of a kind.
fn only(records: &Value, kind: &str) -> Result<String> {
    let all = records.as_object().context("records")?;
    let mut keys = all.keys().filter(|key| key.starts_with(kind));
    let key = keys.next().with_context(|| format!("no {kind}"))?;
    ensure!(keys.next().is_none(), "more than one {kind}");
    Ok(key.clone())
}

/// A device that joins the server's diary, whatever it runs on.
fn join(server: &Server, device: &Device) -> Result<()> {
    let token = server.pair()?;
    let Some(phone) = &device.phone else {
        connection::connect_with_token(device.dir.path(), &server.url, &token)?;
        return reviewed(device, None).map(drop);
    };
    phone.call("pair", json!({"server": server.url, "token": token}))?;
    phone.exchange(How::Preview)?;
    phone.exchange(How::Apply(None, "phone".into())).map(drop)
}

/// Sync by itself where the app does that, or like a person who picks a side.
/// Returns whether there was a question.
fn sync(device: &Device, side: Resolution) -> Result<bool> {
    let choose = |report: &Report| (!report.conflicts.is_empty()).then_some(Choices::All(side));
    let Some(phone) = &device.phone else {
        if automatic(device)?.applied {
            return Ok(false);
        }
        let dir = device.dir.path();
        let id = connection::pairing_id(dir)?.context("pairing")?;
        let preview = connection::preview_paired(&open(dir)?, dir, &id)?;
        let how = choose(&preview);
        let report =
            connection::exchange_choices(&open(dir)?, dir, true, how, Some(&preview.preview_id))?;
        ensure!(report.applied);
        return Ok(true);
    };
    if phone.exchange(How::Auto)?.applied {
        return Ok(false);
    }
    let preview = phone.exchange(How::Preview)?;
    let how = How::Apply(choose(&preview), preview.preview_id.clone());
    ensure!(phone.exchange(how)?.applied);
    Ok(true)
}

/// Both sides understand the same records, however they write a number.
fn same(device: &Device, server: &Server) -> Result<()> {
    let read = |v: Value| -> Result<Records> { Ok(serde_json::from_value(v)?) };
    let (here, there) = (read(device.records()?)?, read(records(server)?)?);
    for key in here.keys().chain(there.keys()) {
        ensure!(
            here.get(key) == there.get(key),
            "{key} is {:?} here and {:?} on the server",
            here.get(key),
            there.get(key)
        );
    }
    Ok(())
}

fn devices(server: &Server) -> Result<Vec<Device>> {
    let mut devices = vec![Device::new()?, Device::new()?];
    if shared_catalog().is_some() {
        devices.insert(0, Device::phone()?);
    }
    for device in &devices {
        join(server, device)?;
    }
    Ok(devices)
}

/// The later version adds to every record that can have more, and has records
/// of its own. This device changes the same meal and never asks anything.
#[test]
fn an_edit_on_each_side_keeps_what_only_a_later_version_knows() -> Result<()> {
    let server = Server::start()?;
    let laptop = Device::new()?;
    let id = eat(&laptop, "Lunch")?;
    on(&laptop, |db| {
        db.create_custom_food("Granola", 450.0, 10.0, 60.0, 15.0)?;
        db.save_day_as_template(day(), "Usual day")?;
        db.add_activity(day(), "Walk", 100, true)?;
        db.save_profile(&crate::db::UserProfile {
            age: Some(32),
            ..Default::default()
        })
        .map(drop)
    })?;
    join(&server, &laptop)?;
    let desktop = Device::new()?;
    join(&server, &desktop)?;
    let later = Later::new(&server)?;
    let kinds = ["entry", "activity", "food", "template", "profile"];
    let mut keys = BTreeMap::new();
    let start = records(&server)?;
    for kind in kinds {
        keys.insert(kind, only(&start, kind)?);
    }
    let added = |n: u32| {
        json!({"n": n, "half": 0.5, "whole": 2.0, "text": "é \"quoted\"", "none": null,
            "list": [1, {"a": []}], "off": false})
    };
    let plan = format!("plan/{}", uuid::Uuid::new_v4());
    later.changes(|all| {
        for (kind, key) in &keys {
            all[key][kind]["added"] = added(1);
        }
        let entry = &mut all[&keys["entry"]]["entry"];
        entry["item"]["added"] = json!("item");
        entry["item"]["meal"] = json!("Breakfast");
        all.insert(plan.clone(), json!({"plan": added(1)}));
        all.insert("goal".into(), json!({"goal": [1.5, null]}));
        Ok(())
    })?;
    // The same meal, activity and profile, and another record of each kind.
    on(&laptop, |db| {
        db.update_diary_entry_serving(id, 2.0, 222.0)?;
        db.save_note(day(), "From the laptop")
    })?;
    let report = automatic(&laptop)?;
    ensure!(report.applied && report.conflicts.is_empty());
    let has = |n: u32| -> Result<()> {
        let now = records(&server)?;
        for (kind, key) in &keys {
            let found = &now[key][kind]["added"];
            let expected = added(n);
            // A whole number may lose its zero.
            ensure!(
                serde_json::from_value::<records::Extra>(json!({ "v": found }))?
                    == serde_json::from_value(json!({ "v": expected }))?,
                "{key} has {found}"
            );
        }
        ensure!(now[&plan]["plan"]["n"] == n);
        ensure!(now["goal"] == json!({"goal": [1.5, null]}));
        Ok(())
    };
    has(1)?;
    let entry = records(&server)?[&keys["entry"]]["entry"]["item"].clone();
    ensure!(entry["grams"] == 222.0 && entry["meal"] == "Breakfast" && entry["added"] == "item");
    // A device that only passes them on changes nothing.
    ensure!(automatic(&desktop)?.applied);
    for device in [&laptop, &desktop] {
        let report = automatic(device)?;
        ensure!(report.applied && report.uploaded + report.downloaded == 0);
        same(device, &server)?;
    }
    // The next change goes over the one this device still has.
    later.changes(|all| {
        for (kind, key) in &keys {
            all[key][kind]["added"] = added(2);
        }
        all[&plan]["plan"] = added(2);
        Ok(())
    })?;
    on(&desktop, |db| db.log_weight(day(), 70.0, None).map(drop))?;
    ensure!(automatic(&desktop)?.applied);
    has(2)?;
    ensure!(automatic(&laptop)?.applied);
    has(2)?;
    same(&laptop, &server)
}

/// Deleting works in both directions. Only what this app shows is a question.
#[test]
fn a_later_version_can_take_its_records_away_again() -> Result<()> {
    let server = Server::start()?;
    let laptop = Device::new()?;
    let id = eat(&laptop, "Lunch")?;
    join(&server, &laptop)?;
    let later = Later::new(&server)?;
    let key = only(&records(&server)?, "entry")?;
    later.changes(|all| {
        all[&key]["entry"]["added"] = json!([1]);
        all.insert("mood/2026-03-04".into(), json!({"mood": 3}));
        all.insert("mood/2026-03-05".into(), json!({"mood": 4}));
        Ok(())
    })?;
    ensure!(automatic(&laptop)?.applied);
    later.changes(|all| {
        all.remove("mood/2026-03-04");
        Ok(())
    })?;
    // Nobody could tell from a review what was removed.
    ensure!(automatic(&laptop)?.applied);
    same(&laptop, &server)?;
    ensure!(records(&server)?.get("mood/2026-03-04").is_none());
    // A meal that comes back has everything it had.
    on(&laptop, |db| db.delete_diary_entry(id).map(drop))?;
    ensure!(sync(&laptop, Resolution::Local)?);
    let gone = records(&server)?;
    ensure!(gone.get(&key).is_none() && gone["mood/2026-03-05"]["mood"] == 4);
    on(&laptop, |db| db.restore_diary_entries(&[id]).map(drop))?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(records(&server)?[&key]["entry"]["added"] == json!([1]));
    // A backup has all of it as well.
    let copy = probes::backup(&laptop)?;
    let restored = Device::with(folder()?, None, None);
    let from = copy.dir.path().join("copy/diary.sqlite3");
    std::fs::copy(from, restored.dir.path().join("diary.sqlite3"))?;
    *restored.window.lock().unwrap() = Some(open(restored.dir.path())?);
    same(&restored, &server)
}

/// A food stays for as long as something from a later version names it.
#[test]
fn a_later_version_can_need_a_food() -> Result<()> {
    let server = Server::start()?;
    let laptop = Device::new()?;
    let food = on(&laptop, |db| {
        db.create_custom_food("Granola", 450.0, 10.0, 60.0, 15.0)
    })?;
    join(&server, &laptop)?;
    let later = Later::new(&server)?;
    let key = only(&records(&server)?, "food")?;
    let plan = json!({"plan": {"meals": [{"food": key, "grams": 30}]}});
    later.changes(|all| {
        all.insert("plan/1".into(), plan.clone());
        Ok(())
    })?;
    ensure!(automatic(&laptop)?.applied);
    on(&laptop, |db| db.delete_custom_food(food).map(drop))?;
    for _ in 0..2 {
        ensure!(automatic(&laptop)?.applied);
        let now = records(&server)?;
        ensure!(now["plan/1"] == plan);
        ensure!(now[&key]["food"]["retired"] == true, "{now}");
        same(&laptop, &server)?;
    }
    // Then the plan goes, and nothing needs the food anymore.
    later.changes(|all| {
        all.remove("plan/1");
        Ok(())
    })?;
    sync(&laptop, Resolution::Remote)?;
    ensure!(records(&server)?.get(&key).is_none());
    // A plan can also name a food that is gone.
    later.changes(|all| {
        all.insert("plan/1".into(), plan.clone());
        Ok(())
    })?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(records(&server)?.get(&key).is_none());
    same(&laptop, &server)
}

/// Two diaries can have different versions of a record that this app can't
/// show. A person still gets to pick one.
#[test]
fn an_unknown_record_in_question_can_be_answered() -> Result<()> {
    for side in [Resolution::Local, Resolution::Remote] {
        let (first, second) = (Server::start()?, Server::start()?);
        let laptop = Device::new()?;
        eat(&laptop, "Lunch")?;
        join(&first, &laptop)?;
        for (server, mood) in [(&first, 1), (&second, 2)] {
            Later::new(server)?.changes(|all| {
                all.insert(
                    "mood/2026-03-04".into(),
                    json!({"mood": {"a": mood, "é": 1}}),
                );
                Ok(())
            })?;
        }
        ensure!(automatic(&laptop)?.applied);
        let dir = laptop.dir.path();
        connection::disconnect(dir)?;
        connection::connect_with_token(dir, &second.url, &second.pair()?)?;
        let id = connection::pairing_id(dir)?.context("pairing")?;
        let preview = connection::preview_paired(&open(dir)?, dir, &id)?;
        ensure!(preview.conflicts == ["mood/2026-03-04"]);
        let shown = &preview.differences["mood/2026-03-04"];
        ensure!(shown.len() == 1 && shown[0].local.contains('1') && shown[0].remote.contains('2'));
        ensure!(reviewed(&laptop, Some(Choices::All(side)))?.applied);
        let expected = if side == Resolution::Local { 1 } else { 2 };
        ensure!(records(&second)?["mood/2026-03-04"]["mood"]["a"] == expected);
        same(&laptop, &second)?;
    }
    Ok(())
}

/// A change that this version would get wrong stops it, and nothing else does.
#[test]
fn a_breaking_change_stops_every_device() -> Result<()> {
    let server = Server::start()?;
    let devices = devices(&server)?;
    let later = Later::new(&server)?;
    later.saves(SCHEMA + 1, |all| {
        all.insert("note/2026-03-04".into(), json!({"note": {"rich": "text"}}));
        Ok(())
    })?;
    let saved = server.backup()?;
    for device in &devices {
        let before = device.records()?;
        let error = sync(device, Resolution::Local).unwrap_err().to_string();
        ensure!(error.contains("Update Nutriterm on this"), "{error}");
        ensure!(error.contains("The diary here is unchanged"), "{error}");
        ensure!(device.records()? == before);
    }
    ensure!(server.backup()? == saved);
    Ok(())
}

/// What the later version has written, and what it wrote before that.
type Written = BTreeMap<String, Vec<Map<String, Value>>>;

fn write(rng: &mut Rng, count: &mut u32, written: &mut Written, all: &mut Map<String, Value>) {
    *count += 1;
    let n = *count;
    let foods = all.keys().filter(|key| key.starts_with("food/"));
    let foods: Vec<String> = foods.cloned().collect();
    let value = match (rng.below(5), rng.pick(&foods)) {
        (0, _) => json!(n),
        (1, _) => json!([null, f64::from(n) / 3.0, "é"]),
        (2, Some(food)) => json!({"n": n, "food": food}),
        _ => json!({"n": n, "list": [{"a": n}]}),
    };
    let fields = |record: &Value| {
        let record: Record = serde_json::from_value(record.clone()).unwrap();
        record.unused()
    };
    let own: Vec<String> = all
        .keys()
        .filter(|key| !records::understood(key))
        .cloned()
        .collect();
    match (rng.below(6), rng.pick(&own)) {
        (0, Some(key)) => {
            all.remove(key);
        }
        (1, Some(key)) => {
            let kind = key.split('/').next().unwrap();
            all[key][kind] = value;
        }
        (0..=2, _) => {
            let kind = *rng.pick(&["plan", "mood"]).unwrap();
            all.insert(format!("{kind}/{n}"), json!({ kind: value }));
        }
        _ => {
            let open = ["entry", "activity", "food", "template", "profile"];
            let keys: Vec<String> = all
                .keys()
                .filter(|key| open.iter().any(|kind| key.starts_with(kind)))
                .cloned()
                .collect();
            let Some(key) = rng.pick(&keys) else {
                return;
            };
            let kind = key.split('/').next().unwrap();
            let mut data = &mut all[key][kind];
            if kind == "entry" && rng.chance(50) {
                data = &mut data["item"];
            }
            let name = *rng.pick(&["added", "second_field", "Größe"]).unwrap();
            if data.get(name).is_some() && rng.chance(30) {
                data.as_object_mut().unwrap().remove(name);
            } else {
                data[name] = value;
            }
            written
                .entry(key.clone())
                .or_default()
                .push(fields(&all[key]));
        }
    }
}

/// Everything is still there. A record that was gone in between can come back
/// as somebody had it at the time.
fn intact(
    written: &Written,
    own: &Map<String, Value>,
    gone: &BTreeSet<String>,
    server: &Server,
) -> Result<()> {
    let all: Records = serde_json::from_value(records(server)?)?;
    for (key, record) in &all {
        let has = record.unused();
        if !records::understood(key) {
            continue;
        }
        let known = written.get(key).map_or(&[][..], |list| list);
        let current = known.last().cloned().unwrap_or_default();
        ensure!(
            has == current || gone.contains(key) && (has.is_empty() || known.contains(&has)),
            "{key} has {has:?} and should have {current:?}"
        );
    }
    let theirs: Records = serde_json::from_value(Value::Object(own.clone()))?;
    let there: BTreeMap<_, _> = all
        .iter()
        .filter(|(key, _)| !records::understood(key))
        .collect();
    ensure!(
        there == theirs.iter().collect(),
        "the server has {there:?} instead of {theirs:?}"
    );
    Ok(())
}

fn run(seed: u64, steps: usize) -> Result<()> {
    let _ids = ids::Seeded::new(seed);
    let mut rng = Rng::new(seed);
    let server = Server::start()?;
    let mut devices = devices(&server)?;
    let later = Later::new(&server)?;
    let today = chrono::Local::now().date_naive();
    let mut person = Person {
        rng: Rng::new(seed ^ 0x1A7E),
        days: (-2..=1)
            .map(|n| today + chrono::Duration::days(n))
            .collect(),
        count: 0,
        catalog: shared_catalog().map_or(vec![1, 2, 3], |(_, ids)| ids.clone()),
    };
    let (mut written, mut own, mut gone) = (Written::new(), Map::new(), BTreeSet::new());
    let (mut count, mut asked) = (0, 0);
    for step in 0..steps {
        let i = rng.below(devices.len());
        match rng.below(10) {
            0..=4 => {
                let device = &mut devices[i];
                if let Some(phone) = &device.phone {
                    person.count += 1;
                    let seed = rng.below(1 << 31);
                    phone.call(
                        "edit",
                        json!({"seed": seed, "count": person.count, "meal": null}),
                    )?;
                } else {
                    let mut window = device.window.lock().unwrap();
                    // A refused edit changes nothing.
                    let db = window.as_mut().context("window")?;
                    let _ = person.act(db, &mut device.undo);
                }
            }
            5 | 6 => {
                later.changes(|all| {
                    write(&mut rng, &mut count, &mut written, all);
                    let keys = all.iter().filter(|(key, _)| !records::understood(key));
                    own = keys.map(|(key, v)| (key.clone(), v.clone())).collect();
                    Ok(())
                })?;
            }
            _ => {
                let side = [Resolution::Local, Resolution::Remote][rng.below(2)];
                let fault = rng.chance(20);
                server.arm(0, fault.then_some(Fault::Lost), None);
                let done = sync(&devices[i], side);
                server.arm(0, None, None);
                server.take_sent();
                if !fault {
                    asked += usize::from(done.with_context(|| format!("step {step}"))?);
                    same(&devices[i], &server).with_context(|| format!("step {step}"))?;
                }
                let now = records(&server)?;
                gone.extend(
                    written
                        .keys()
                        .filter(|key| now.get(*key).is_none())
                        .cloned(),
                );
                intact(&written, &own, &gone, &server).with_context(|| format!("step {step}"))?;
            }
        }
    }
    for _ in 0..2 {
        for device in &devices {
            sync(device, Resolution::Remote)?;
            server.take_sent();
        }
    }
    for device in &devices {
        ensure!(!sync(device, Resolution::Remote)?, "it still asks");
        same(device, &server)?;
    }
    intact(&written, &own, &gone, &server)?;
    ensure!(count > 0 || steps < 20, "The later version did nothing");
    if std::env::var_os("NUTRITERM_SYNC_LOG").is_some() {
        println!(
            "seed {seed}: {count} additions, {asked} reviews, {} gone",
            gone.len()
        );
    }
    Ok(())
}

#[test]
fn random_devices_pass_on_what_a_later_version_added() {
    let list = std::env::var("NUTRITERM_LATER_SEEDS").unwrap_or("0..40".into());
    let (first, last) = list.split_once("..").unwrap_or((&list, ""));
    let first: u64 = first.parse().unwrap();
    let last = last.parse().unwrap_or(first + 1);
    let failures: Vec<_> = (first..last)
        .filter_map(|seed| Some((seed, run(seed, 60).err()?)))
        .collect();
    for (seed, error) in &failures {
        println!("seed {seed}: {error:#}");
    }
    assert!(failures.is_empty(), "{} failed", failures.len());
}
