use super::*;

#[test]
fn plain_http_works_on_this_computer_and_at_home() {
    for url in [
        "https://example.test",
        "https://example.test/prefix/",
        "http://127.0.0.1:8080",
        "http://localhost",
        "http://[::1]:80",
        "http://192.168.1.20:8174",
        "http://100.101.102.103:8174",
        "http://[fd00::1]:8174",
        "http://nas:8174",
        "http://nas.local:8174/nutriterm",
    ] {
        assert!(validate_url(url).is_ok(), "{url}");
        assert_eq!(server_url(url).unwrap(), url.trim_end_matches('/'));
    }
    for url in [
        "http://example.test",
        "http://8.8.8.8:8174",
        "http://127.0.0.1.example.test",
        "http://192.168.1.20.example.test",
        "http://134744072",
    ] {
        let error = validate_url(url).unwrap_err().to_string();
        assert!(error.contains("needs HTTPS"), "{url}: {error}");
        assert!(server_url(url).is_err(), "{url}");
    }
    for url in [
        "http://localhost:password",
        "http://localhost:90000",
        "http://192.168.1.20:0",
        "http://[::1].example.test",
        "https://user@example.test",
        "http://user@192.168.1.20",
        "https://example.test?foo",
        "https://example.test#foo",
        "http://localhost\\@example.test",
        "http://192.168.1.20/../v1",
        "file:///data",
        "ftp://192.168.1.20",
        "",
    ] {
        assert!(validate_url(url).is_err(), "{url}");
        assert!(server_url(url).is_err(), "{url}");
    }
}

#[test]
fn an_address_without_a_scheme_gets_the_one_that_fits() -> Result<()> {
    for (typed, url) in [
        ("192.168.1.20:8174", "http://192.168.1.20:8174"),
        (" nas.local:8174/ ", "http://nas.local:8174"),
        ("nas", "http://nas"),
        ("localhost:8174", "http://localhost:8174"),
        ("[fd00::1]:8174", "http://[fd00::1]:8174"),
        ("sync.example.org", "https://sync.example.org"),
        ("8.8.8.8:8174", "https://8.8.8.8:8174"),
    ] {
        assert_eq!(server_url(typed)?, url);
    }
    assert!(server_url(&"a".repeat(3000)).is_err());
    Ok(())
}

use chrono::NaiveDate;

fn database() -> Result<Database> {
    let db = Database::open_in_memory()?;
    db.rebuild_fts_index()?;
    store::initialize(&db.conn)?;
    Ok(db)
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2040, 3, 7).unwrap()
}

fn sample(db: &Database) -> Result<()> {
    let d = day();
    let ingredient = db.create_custom_food("Sample grain", 365.7, 14.0, 63.2, 5.88)?;
    let recipe = db.create_recipe("Breakfast bowl", &[(ingredient, 72.5)], 2.0)?;
    db.add_diary_entry(d, "Breakfast", recipe, 1.5, Some("serving"), 54.375)?;
    db.add_meal("Second breakfast")?;
    db.ensure_daily_meals(d)?;
    let template = db.save_day_as_template(d, "Training day")?;
    db.set_default_day_template(Some(template))?;
    db.conn.execute("INSERT INTO day_template_applications(date,template_id,applied_at) VALUES (?1,?2,CURRENT_TIMESTAMP)",params![d.to_string(),template])?;
    db.add_activity(d, "Walk", 100, true)?;
    db.log_water(d, 250)?;
    db.log_water(d, 300)?;
    db.log_sleep(d, 7.25)?;
    db.log_weight(d, 70.3, Some("sample"))?;
    db.log_body_fat(d, 20.34, None)?;
    db.save_note(d, "A & B < C\n✓")?;
    db.set_setting_i64("water_target_ml", 2450)?;
    db.set_setting("web_appearance", "local-only")?;
    db.set_setting("private_device_key", "local-only")?;
    assert!(db.set_custom_target(1004, Some(82.0), None));
    db.save_profile(&crate::db::UserProfile {
        age: Some(32),
        ..Default::default()
    })?;
    Ok(())
}

fn merge(
    base: &Records,
    local: &Records,
    remote: &Records,
    choice: Option<Resolution>,
) -> Result<(Records, Report)> {
    choose_records(base, local, remote, choice.map(Choices::All))
}

#[test]
fn barcode_sync_preserves_exact_codes_without_changing_brands() -> Result<()> {
    let a = database()?;
    let b = database()?;
    sample(&a)?;
    let grain = a.search_foods("Sample grain", 1)[0].0;
    crate::barcode::assign(&a.conn, grain, "00036000291452")?;
    let before = store::read(&a.conn)?;
    let copy: Records = serde_json::from_slice(&serde_json::to_vec(&before)?)?;
    store::apply(&b.conn, &Records::new(), &copy)?;
    assert_eq!(store::read(&b.conn)?, before);
    let hit = &b.search_foods("036000291452", 1)[0];
    assert_eq!(hit.1, "Sample grain");
    assert!(hit.2.is_none());
    a.conn
        .execute("DELETE FROM food_barcodes WHERE food_id=?1", [grain])?;
    let after = store::read(&a.conn)?;
    store::apply(&b.conn, &copy, &after)?;
    assert!(b.search_foods("036000291452", 1).is_empty());
    Ok(())
}

/// The computer imports a diary, and one row of it is changed on the other
/// device. Then the computer imports the same files again.
#[test]
fn a_row_corrected_on_another_device_leaves_its_import() -> Result<()> {
    use crate::import_csv::{parse_import, persist, ImportSource};
    let source = ImportSource::Cronometer;
    let files = [
        (
            "servings.csv",
            "Day,Food Name,Amount,Energy (kcal),Meal\n\
             2026-02-03,Oats,1 bowl,300,Lunch\n\
             2026-02-03,Milk,1 glass,120,Lunch\n\
             2026-02-03,Apple,1 medium,95,Lunch\n",
        ),
        (
            "exercises.csv",
            "Day,Exercise,Minutes,Calories Burned\n\
             2026-02-03,Walk,30,-120\n\
             2026-02-03,Swim,40,-300\n",
        ),
        (
            "biometrics.csv",
            "Day,Metric,Unit,Amount\n\
             2026-02-03,Weight,kg,70\n\
             2026-02-03,Body Fat,%,18.5\n",
        ),
        ("notes.csv", "Day,Note\n2026-02-03,\"As imported\"\n"),
    ];
    let files = files.map(|(name, text)| (name.to_owned(), text.to_owned()));
    let data = parse_import(source, files.into());
    let tables = [
        "diary_entries",
        "activity_entries",
        "weight_log",
        "body_fat_log",
        "daily_notes",
    ];
    // What the other device changes, whether that stays, and how many rows
    // the second import says it kept. It only counts its own days.
    let food = "food_id=(SELECT id FROM foods WHERE description='Rice')";
    let changes = [
        (0, "gram_weight=250", true, 1),
        (0, "serving_qty=2", true, 1),
        (0, "serving_unit='cup'", true, 1),
        (0, "meal='Dinner'", true, 1),
        (0, "date='2026-02-05'", true, 0),
        (0, food, true, 1),
        (0, "sort_order=7", false, 0),
        (1, "name='Hike'", true, 1),
        (1, "kcal=250", true, 1),
        (1, "included=0", true, 1),
        (1, "duration_minutes=45", true, 1),
        (1, "activity_catalog_id=3", true, 1),
        (1, "date='2026-02-05'", true, 0),
        (1, "sort_order=7", false, 0),
        (2, "weight=71", true, 1),
        (2, "note='After lunch'", true, 1),
        (3, "body_fat_pct=20", true, 1),
        (3, "note='After lunch'", true, 1),
        (4, "note='My own words'", true, 1),
    ];
    let mut wrong = vec![];
    for (table, change, stays, counted) in changes {
        let (mut computer, other) = (database()?, database()?);
        let mode = persist::ImportMode::Replace;
        persist::persist_import(&mut computer, source, mode, &data)?;
        let base = store::read(&computer.conn)?;
        store::apply(&other.conn, &Records::new(), &base)?;
        other.create_custom_food("Rice", 130.0, 2.7, 28.0, 0.3)?;
        let table = tables[table];
        let sql =
            format!("UPDATE {table} SET {change} WHERE rowid=(SELECT min(rowid) FROM {table})");
        assert_eq!(other.conn.execute(&sql, [])?, 1, "{change}");
        let corrected = store::read(&other.conn)?;
        store::apply(&computer.conn, &base, &corrected)?;
        assert_eq!(store::read(&computer.conn)?, corrected);

        let count = |db: &Database, table: &str, which: &str| -> Result<i64> {
            let sql = format!("SELECT count(*) FROM {table} WHERE deleted_at IS NULL AND {which}");
            Ok(db.conn.query_row(&sql, [], |row| row.get(0))?)
        };
        let before = count(&computer, table, change)?;
        assert!(before > 0);
        let kept = persist::persist_import(&mut computer, source, mode, &data)?.kept;
        for (table, rows) in tables.into_iter().zip([3, 2, 1, 1, 1]) {
            assert_eq!(count(&computer, table, "true")?, rows, "{table}: {change}");
        }
        let stayed = count(&computer, table, change)? == before;
        let kept = [
            kept.diary_entries,
            kept.activity_entries,
            kept.weight_log,
            kept.body_fat_log,
            kept.daily_notes,
        ];
        let kept: usize = kept.iter().sum();
        if (stayed, kept) != (stays, counted) {
            wrong.push(format!("{table}: {change}, stayed {stayed}, kept {kept}"));
        }
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    Ok(())
}

#[test]
fn conflict_details_identify_food_serving_and_changed_profile_fields() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let before = store::read(&db.conn)?;
    let mut after = before.clone();
    let key = before.keys().find(|k| k.starts_with("entry/")).unwrap();
    if let Some(Record::Entry(e)) = after.get_mut(key) {
        e.item.grams = 101.0;
    }
    let detail = differences::compare(&db.conn, &before, &after, key);
    assert!(detail[0].local.contains("Breakfast bowl"));
    assert!(detail.iter().any(|d| d.remote.contains("101 g")));
    let deleted = differences::compare(&db.conn, &before, &Records::new(), key);
    assert!(deleted.iter().all(|d| d.remote == "Deleted"));
    if let Some(Record::Profile(p)) = after.get_mut("profile") {
        p.age = Some(55);
    }
    let diff = differences::compare(&db.conn, &before, &after, "profile");
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0].field, "Age");
    Ok(())
}

/// The sync review used to call them entry/3f1c6a5e and so on.
#[test]
fn a_conflict_is_named_after_what_it_holds() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let records = store::read(&db.conn)?;
    let titles = records
        .keys()
        .map(|key| differences::title(&db.conn, &records, &Records::new(), key))
        .collect::<BTreeSet<_>>();
    let on = day().format("%b %-d, %Y");
    for name in [
        &format!("Breakfast bowl · Breakfast · {on}"),
        &format!("Walk · {on}"),
        &format!("Water · {on}"),
        &format!("Weight · {on}"),
        &format!("Body fat · {on}"),
        &format!("Sleep · {on}"),
        &format!("Note · {on}"),
        &format!("Meals · {on}"),
        &format!("Day template · {on}"),
        "Total Fat target",
        "Water goal",
        "Profile",
        "Default meals",
        "Default template",
        "Sample grain",
        "Training day",
    ] {
        assert!(titles.contains(name), "{name} is not in {titles:?}");
    }
    assert!(titles.iter().all(|t| !t.contains('/')), "{titles:?}");

    // A record deleted here goes by the server's copy. This year needs no year.
    let key = records.keys().find(|k| k.starts_with("entry/")).unwrap();
    let mut remote = records.clone();
    if let Some(Record::Entry(e)) = remote.get_mut(key) {
        e.date = format!("{}-03-04", chrono::Local::now().format("%Y"));
    }
    let deleted = differences::title(&db.conn, &Records::new(), &remote, key);
    assert_eq!(deleted, "Breakfast bowl · Breakfast · Mar 4");
    let later = differences::title(&db.conn, &records, &records, "mood/2020-02-03");
    assert_eq!(later, "Other data · Feb 3, 2020");
    Ok(())
}

#[test]
fn independent_fields_commute_but_related_changes_need_a_decision() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let base = store::read(&db.conn)?;
    let mut l = base.clone();
    let mut r = base.clone();
    for (key, rec) in &mut l {
        match (rec, r.get_mut(key).unwrap()) {
            (Record::Entry(a), Record::Entry(b)) => {
                a.item.meal = "Dinner".into();
                b.item.quantity = 2.0;
                b.item.grams = 72.5;
            }
            (Record::Profile(a), Record::Profile(b)) => {
                a.age = Some(40);
                b.tef_enabled = Some(true);
            }
            (Record::Activity(a), Record::Activity(b)) => {
                a.included = false;
                b.kcal = 200;
            }
            (Record::Weight(v, _), Record::Weight(_, n)) => {
                *v = 65.0;
                *n = Some("updated".into());
            }
            _ => {}
        }
    }
    let (next, report) = merge(&base, &l, &r, None)?;
    assert_eq!(report.auto_merged, 4);
    assert!(report.conflicts.is_empty());
    assert_eq!(next, merge(&base, &r, &l, None)?.0);
    let other = database()?;
    store::apply(&other.conn, &Records::new(), &next)?;
    assert_eq!(store::read(&other.conn)?, next);
    let row = other.get_diary_entries(day())?.remove(0);
    assert_eq!((row.meal.as_str(), row.gram_weight), ("Dinner", 72.5));
    for rec in l.values_mut() {
        if let Record::Entry(e) = rec {
            e.item.unit = Some("slice".into());
        }
    }
    let (_, report) = merge(&base, &l, &r, None)?;
    assert_eq!(report.conflicts.len(), 1);
    assert!(report.conflicts[0].starts_with("entry/"));
    Ok(())
}

#[test]
fn quick_calories_merge_as_one_food_and_two_independent_entries() -> Result<()> {
    let a = database()?;
    let b = database()?;
    let base = store::read(&a.conn)?;
    a.add_quick_calories(day(), "Lunch", 120.)?;
    b.add_quick_calories(day(), "Dinner", 80.)?;
    let local = store::read(&a.conn)?;
    let remote = store::read(&b.conn)?;
    let (next, report) = merge(&base, &local, &remote, None)?;
    assert!(report.conflicts.is_empty());
    let mut foods = next.values().filter_map(|record| match record {
        Record::Food(food) => Some(food),
        _ => None,
    });
    assert!(foods.next().unwrap().created_at.is_none());
    assert!(foods.next().is_none());
    store::apply(&a.conn, &local, &next)?;
    let entries = a.get_diary_entries(day())?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].food_id, entries[1].food_id);
    Ok(())
}

#[test]
fn three_devices_converge_after_interleaved_offline_edits() -> Result<()> {
    let peers = [database()?, database()?, database()?];
    let mut remote = store::read(&peers[0].conn)?;
    let mut bases = vec![remote.clone(); peers.len()];
    let mut sync = |i: usize| -> Result<()> {
        let conn = &peers[i].conn;
        let local = store::read(conn)?;
        let (next, report) = merge(&bases[i], &local, &remote, Some(Resolution::Remote))?;
        // Only the shared note is edited in place. Every other change is additive.
        assert!(report.conflicts.iter().all(|key| key.starts_with("note/")));
        store::apply(conn, &local, &next)?;
        assert_eq!(store::read(conn)?, next);
        bases[i] = next.clone();
        remote = next;
        Ok(())
    };
    // A fixed seed makes failures replayable. Editing and syncing different
    // peers lets a device stay offline while others exchange several updates.
    let mut seed = 7123u32;
    for n in 0..60 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let db = &peers[seed as usize % peers.len()];
        let date = day() + chrono::Duration::days(i64::from(seed >> 30));
        db.save_note(date, &format!("Revision {n}"))?;
        db.log_water(date, 100 + n)?;
        db.add_activity(date, &format!("Walk {n}"), 90, true)?;
        sync((seed >> 16) as usize % peers.len())?;
    }
    for _ in 0..2 {
        for i in 0..peers.len() {
            sync(i)?;
        }
    }
    let mut pours = Vec::new();
    let mut activities = 0;
    for value in remote.values() {
        match value {
            Record::Activity(_) => activities += 1,
            Record::Water(rows) => pours.extend(rows.iter().map(|row| row.0)),
            _ => (),
        }
    }
    pours.sort_unstable();
    assert_eq!(pours, (100..160).collect::<Vec<_>>());
    assert_eq!(activities, 60);
    for peer in peers {
        assert_eq!(store::read(&peer.conn)?, remote);
    }
    Ok(())
}

#[test]
fn a_second_automatic_stamp_respects_the_first_devices_edits() -> Result<()> {
    let a = database()?;
    let b = database()?;
    let tomorrow = chrono::Local::now().date_naive();
    let today = tomorrow.pred_opt().unwrap();
    let food = a.create_custom_food("Berries", 20.0, 1.0, 2.0, 1.0)?;
    for meal in ["Breakfast", "Lunch", "Afternoon"] {
        a.add_diary_entry(today, meal, food, 1.0, None, 80.0)?;
    }
    let template = a.save_day_as_template(today, "Weekday")?;
    a.set_default_day_template(Some(template))?;
    let base = store::read(&a.conn)?;
    store::apply(&b.conn, &Records::new(), &base)?;
    assert_eq!(a.maybe_apply_default_template(tomorrow)?, Some(3));
    let stamped = a.get_diary_entries(tomorrow)?;
    for row in &stamped {
        match row.meal.as_str() {
            "Breakfast" => a.update_diary_entry_serving(row.id, 2.0, 160.0)?,
            "Lunch" => assert!(a.delete_diary_entry(row.id)?),
            _ => (),
        }
    }
    assert!(a.rename_daily_meal(tomorrow, "Afternoon", "Tea")?);
    let edited = store::read(&a.conn)?;
    assert_eq!(b.maybe_apply_default_template(tomorrow)?, Some(3));
    let fresh = store::read(&b.conn)?;
    for (l, r) in [(&fresh, &edited), (&edited, &fresh)] {
        let (merged, report) = merge(&base, l, r, None)?;
        assert!(report.conflicts.is_empty());
        assert_eq!(merged, edited);
    }
    for row in a.get_diary_entries(tomorrow)? {
        a.delete_diary_entry(row.id)?;
    }
    let cleared = store::read(&a.conn)?;
    assert_eq!(merge(&base, &fresh, &cleared, None)?.0, cleared);
    // Without a shared stamp there is no evidence for a deletion.
    let untouched = store::read(&b.conn)?;
    assert_eq!(merge(&base, &base, &untouched, None)?.0, untouched);
    Ok(())
}

/// One device fills a day with the default template by itself. On the other
/// one the person used a template by hand, and removed nothing.
#[test]
fn a_template_used_by_hand_doesnt_remove_the_automatic_one() -> Result<()> {
    let a = database()?;
    let b = database()?;
    let tomorrow = chrono::Local::now().date_naive();
    let today = tomorrow.pred_opt().unwrap();
    let food = a.create_custom_food("Berries", 20.0, 1.0, 2.0, 1.0)?;
    a.add_diary_entry(today, "Lunch", food, 1.0, None, 80.0)?;
    let snack = a.save_day_as_template(today, "Snack")?;
    a.add_diary_entry(today, "Breakfast", food, 1.0, None, 30.0)?;
    let usual = a.save_day_as_template(today, "Weekday")?;
    a.set_default_day_template(Some(usual))?;
    let base = store::read(&a.conn)?;
    store::apply(&b.conn, &Records::new(), &base)?;
    assert_eq!(b.maybe_apply_default_template(tomorrow)?, Some(2));
    assert_eq!(a.apply_day_template(snack, tomorrow, false)?, 1);
    let (automatic, by_hand) = (store::read(&b.conn)?, store::read(&a.conn)?);
    let mut both = automatic.clone();
    both.extend(by_hand.clone());
    for (l, r) in [(&automatic, &by_hand), (&by_hand, &automatic)] {
        let (merged, report) = merge(&base, l, r, None)?;
        assert!(report.conflicts.is_empty());
        assert_eq!(merged, both);
    }
    store::apply(&a.conn, &by_hand, &both)?;
    assert_eq!(a.day_counts(tomorrow)?.foods, 3);
    // Earlier versions marked such a day too. Once a device has that mark
    // from a sync, it proves nothing and removes nothing.
    let mark = format!("applied/{tomorrow}");
    assert!(!by_hand.contains_key(&mark) && automatic.contains_key(&mark));
    let (mut base, mut by_hand) = (base, by_hand);
    base.insert(mark.clone(), Record::Applied(true));
    by_hand.insert(mark, Record::Applied(true));
    for (l, r) in [(&automatic, &by_hand), (&by_hand, &automatic)] {
        assert_eq!(merge(&base, l, r, None)?.0, both);
    }
    Ok(())
}

#[test]
fn concurrent_food_and_activity_ties_follow_the_shared_identity() -> Result<()> {
    let a = database()?;
    let b = database()?;
    let d = day();
    a.create_custom_food("Grain", 100.0, 1.0, 2.0, 3.0)?;
    let base = store::read(&a.conn)?;
    store::apply(&b.conn, &Records::new(), &base)?;
    for (db, grams, name) in [(&a, 20.0, "Walk"), (&b, 50.0, "Ride")] {
        let food =
            db.conn
                .query_row("SELECT id FROM foods WHERE description='Grain'", [], |r| {
                    r.get(0)
                })?;
        db.add_diary_entry(d, "Lunch", food, 1.0, None, grams)?;
        db.add_activity(d, name, 50, true)?;
    }
    let left = store::read(&a.conn)?;
    let right = store::read(&b.conn)?;
    let (merged, report) = merge(&base, &left, &right, None)?;
    assert!(report.conflicts.is_empty());
    store::apply(&a.conn, &left, &merged)?;
    store::apply(&b.conn, &right, &merged)?;
    let rows = a.get_diary_entries(d)?;
    let peers = b.get_diary_entries(d)?;
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].id, peers[0].id);
    assert_eq!(rows[0].gram_weight, peers[0].gram_weight);
    let first = &a.daily_activities(d)[0];
    let other = &b.daily_activities(d)[0];
    assert_ne!(first.id, other.id);
    assert_eq!(first.name, other.name);
    b.swap_diary_sort_order(peers[0].id, peers[1].id)?;
    assert_eq!(b.get_diary_entries(d)?[0].gram_weight, rows[1].gram_weight);
    Ok(())
}

#[test]
fn a_legacy_phone_recipe_combines_weights_before_applying() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let expected = store::read(&db.conn)?;
    let mut phone = expected.clone();
    for rec in phone.values_mut() {
        if let Record::Food(food) = rec {
            if let Some((ingredient, grams, _)) = food.ingredients.first_mut() {
                *grams -= 40.0;
                let id = ingredient.clone();
                food.ingredients.push((id, 40.0, 1));
            }
        }
    }
    assert_ne!(phone, expected);
    let empty = Records::new();
    let (merged, report) = merge(&empty, &empty, &phone, None)?;
    assert!(report.conflicts.is_empty());
    assert_eq!(merged, expected);
    let peer = database()?;
    store::apply(&peer.conn, &empty, &merged)?;
    assert_eq!(store::read(&peer.conn)?, expected);
    let mut edited = expected.clone();
    for rec in edited.values_mut() {
        if let Record::Food(food) = rec {
            food.description.push('!');
        }
    }
    assert_eq!(merge(&phone, &edited, &expected, None)?.0, edited);
    Ok(())
}

#[test]
fn only_concurrent_append_only_water_logs_join() -> Result<()> {
    let key = format!("water/{}", day());
    let pours = |amounts: &[u32]| {
        let log = amounts
            .iter()
            .map(|n| (*n, "12:00:00".to_string()))
            .collect();
        Records::from([(key.clone(), Record::Water(log))])
    };
    let base = pours(&[250]);
    let local = pours(&[250, 300]);
    let remote = pours(&[250, 500]);
    let (merged, report) = merge(&base, &local, &remote, None)?;
    assert_eq!(merged, pours(&[250, 500, 300]));
    assert!(report.conflicts.is_empty());
    assert_eq!((report.uploaded, report.downloaded), (1, 1));
    let empty = Records::new();
    assert_eq!(
        merge(&empty, &local, &remote, None)?.0,
        pours(&[250, 500, 250, 300])
    );
    assert_eq!(merge(&base, &local, &local, None)?.0, local);
    for undo in [empty, pours(&[100]), pours(&[100, 300])] {
        let (_, preview) = merge(&base, &undo, &remote, None)?;
        assert_eq!(preview.conflicts, std::slice::from_ref(&key));
        assert_eq!(
            merge(&base, &undo, &remote, Some(Resolution::Local))?.0,
            undo
        );
    }
    Ok(())
}

/// Two devices have copies of the same diary, with glasses that neither had
/// sent. The computer's nanoseconds and the phone's milliseconds tell which
/// glass it is. Noon and other whole seconds don't.
#[test]
fn the_same_glass_counts_once_and_every_other_one_stays() -> Result<()> {
    let key = format!("water/{}", day());
    let log = |parts: &[&[(u32, &str)]]| {
        let pours = parts.concat().into_iter();
        let pours = pours.map(|(ml, at)| (ml, at.to_owned())).collect();
        Records::from([(key.clone(), Record::Water(pours))])
    };
    let a = (150, "2026-03-04T08:15:30.123456789+00:00");
    let b = (20, "2026-03-04T08:20:00.500Z");
    let c = (30, "2026-03-04T09:20:00.654321+00:00");
    let later = (150, "2026-03-04T08:15:30.223456789+00:00");
    let noon = (150, "2026-03-04 12:00:00");
    let second = (150, "2026-03-04T08:15:30Z");
    // This device's new glasses, the server's, and what this one adds to them.
    let cases: [(&[_], &[_], &[_]); 11] = [
        (&[a, b], &[a], &[b]),
        (&[a], &[a, b], &[]),
        (&[a, b], &[c, a], &[b]),
        (&[a, b, c], &[c, b, a], &[]),
        // The same amount later, or another amount at the same time.
        (&[a], &[later], &[a]),
        (&[a], &[(20, a.1)], &[a]),
        // One side has it twice.
        (&[a, a], &[c, a], &[a]),
        (&[a, b], &[a, a], &[b]),
        // Everybody's glasses could have these times.
        (&[noon], &[noon, b], &[noon]),
        (&[second], &[second, b], &[second]),
        // Only the last sync has it, not the server's new glasses.
        (&[a], &[b], &[a]),
    ];
    for start in [&[][..], &[a, noon]] {
        for (here, there, added) in cases {
            let (base, all) = (log(&[start]), log(&[start, there, added]));
            let (merged, report) = merge(&base, &log(&[start, here]), &log(&[start, there]), None)?;
            assert_eq!(merged, all, "{here:?} here and {there:?} there");
            assert!(report.conflicts.is_empty());
        }
    }
    Ok(())
}

pub(super) fn choose_records(
    base: &Records,
    local: &Records,
    remote: &Records,
    choice: Option<Choices>,
) -> Result<(Records, Report)> {
    let mut report = Report {
        uploaded: 0,
        downloaded: 0,
        removed_local: 0,
        removed_remote: 0,
        conflicts: vec![],
        titles: BTreeMap::new(),
        differences: BTreeMap::new(),
        auto_merged: 0,
        optional_foods: 0,
        revision: 1,
        preview_id: String::new(),
        applied: false,
    };
    let mut merged = plan(
        base,
        local,
        remote,
        &BTreeSet::new(),
        choice.as_ref(),
        &mut report,
    )?;
    if report.conflicts.is_empty() || choice.is_some() {
        records::preserve_history(&[local, remote, base], remote, &mut merged)?;
        records::validate(&merged)?;
    }
    Ok((merged, report))
}

#[test]
fn each_decision_must_match_a_preview_conflict() -> Result<()> {
    let note = "note/2031-04-20";
    let next = "note/2031-04-21";
    let notes = |a: &str, b: &str| {
        Records::from([
            (note.into(), Record::Note(a.into())),
            (next.into(), Record::Note(b.into())),
        ])
    };
    let base = notes("old", "old");
    let local = notes("one", "two");
    let remote = notes("three", "four");
    let mut rows = BTreeMap::from([(note.to_owned(), Resolution::Local)]);
    let apply = |rows| choose_records(&base, &local, &remote, Some(Choices::Each(rows)));
    assert!(apply(rows.clone()).is_err());
    rows.insert(next.into(), Resolution::Remote);
    assert_eq!(apply(rows.clone())?.0, notes("one", "four"));
    rows.insert("unknown".into(), Resolution::Local);
    assert!(apply(rows).is_err());
    Ok(())
}

#[test]
fn a_meal_time_conflict_keeps_renamed_food_with_the_chosen_slot() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let base = store::read(&db.conn)?;
    let peer = database()?;
    store::apply(&peer.conn, &Records::new(), &base)?;
    assert!(db.rename_daily_meal(day(), "Breakfast", "Brunch")?);
    db.log_water(day(), 100)?;
    crate::desktop::dispatch(
        &peer,
        "setDailyMealTime",
        serde_json::json!([day(), "Breakfast", "08:40"]),
    )?;
    let local = store::read(&db.conn)?;
    let remote = store::read(&peer.conn)?;
    for (left, right, choice) in [
        (&local, &remote, Resolution::Remote),
        (&remote, &local, Resolution::Local),
    ] {
        let (_, preview) = merge(&base, left, right, None)?;
        assert_eq!(preview.conflicts.len(), 2);
        let mixed = Choices::Each(BTreeMap::from([
            (preview.conflicts[0].clone(), Resolution::Local),
            (preview.conflicts[1].clone(), Resolution::Remote),
        ]));
        assert!(choose_records(&base, left, right, Some(mixed)).is_err());
        let (preferred, _) = merge(&base, left, right, Some(choice))?;
        let mut expected = remote.clone();
        let water = format!("water/{}", day());
        expected.insert(water.clone(), local[&water].clone());
        assert_eq!(preferred, expected);
    }
    let (renamed, _) = merge(&base, &local, &remote, Some(Resolution::Local))?;
    assert_eq!(renamed, local);
    Ok(())
}

/// A day with these meals, or none of its own if null, and foods by number.
fn meals_of(slots: serde_json::Value, foods: &[(u32, &str)]) -> Records {
    use serde_json::json;
    let date = day().to_string();
    let mut records = json!({});
    if !slots.is_null() {
        records[format!("layout/{date}")] = json!({"layout": slots});
    }
    for (id, meal) in foods {
        records[food_key(*id)] = json!({"entry": {
            "date": date, "created_at": format!("{date}T08:00:00Z"),
            "item": {"meal": meal, "quantity": 1.0, "unit": null, "grams": 100.0, "order": 0,
                "food": {"catalog": {"source": "foundation", "id": "1", "facts": "0".repeat(64)}}}}});
    }
    serde_json::from_value(records).unwrap()
}

fn food_key(id: u32) -> String {
    format!("entry/00000000-0000-4000-8000-{id:012}")
}

/// What a computer makes of the two sides, from either end.
fn settled(base: &Records, a: &Records, b: &Records) -> Result<Records> {
    let (one, asked) = merge(base, a, b, None)?;
    assert!(asked.conflicts.is_empty(), "{:?}", asked.conflicts);
    assert_eq!(merge(base, b, a, None)?.0, one);
    Ok(one)
}

#[test]
fn meals_added_on_two_devices_all_stay_with_their_food() -> Result<()> {
    use serde_json::json;
    let usual = || json!(["Breakfast", "Lunch", "Dinner", "Snacks"]);
    for (base, a, b, all) in [
        (
            usual(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch", "Tea"]),
        ),
        // Neither had saved the meals of this day before.
        (
            json!(null),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch", "Tea"]),
        ),
        // The same new name, and each side's own order.
        (
            usual(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea", "Apple"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Soup", "Tea"]),
            json!([
                "Breakfast",
                "Lunch",
                "Dinner",
                "Snacks",
                "Soup",
                "Tea",
                "Apple"
            ]),
        ),
        // Two of the same names, added in another order.
        (
            usual(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea", "Apple"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Apple", "Tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Apple", "Tea"]),
        ),
        (
            usual(),
            json!(["Tea", "Breakfast", "Lunch", "Dinner", "Snacks"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch", "Tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Brunch", "Tea"]),
        ),
        (
            usual(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea", "tea"]),
        ),
        // The order of these names differs between UTF-8 and UTF-16.
        (
            usual(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "🍜"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "\u{ff21}"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "\u{ff21}", "🍜"]),
        ),
        // One side also changed a time, and the other set one for its meal.
        (
            json!(["Breakfast", ["Lunch", "12:00"], "Dinner"]),
            json!(["Breakfast", ["Lunch", "12:30"], "Dinner", "Tea"]),
            json!([
                ["Brunch", "10:00"],
                "Breakfast",
                ["Lunch", "12:00"],
                "Dinner"
            ]),
            json!([
                ["Brunch", "10:00"],
                "Breakfast",
                ["Lunch", "12:30"],
                "Dinner",
                "Tea"
            ]),
        ),
        (
            json!(["Breakfast", "Lunch"]),
            json!(["Breakfast", "Lunch", ["Tea", "16:00"]]),
            json!(["Breakfast", "Pie", "Lunch", "Tea"]),
            json!(["Breakfast", "Pie", "Lunch", ["Tea", "16:00"]]),
        ),
    ] {
        let last = |slots: &serde_json::Value| {
            let slot = slots.as_array().unwrap().last().unwrap().clone();
            slot.get(0).unwrap_or(&slot).as_str().unwrap().to_owned()
        };
        let (here, there) = (last(&a), last(&b));
        let shared = meals_of(base, &[(1, "Lunch"), (2, "Lunch")]);
        // Both moved a shared food as well, one of them into a new meal.
        let a = meals_of(a, &[(1, &here), (2, "Lunch"), (3, &here)]);
        let b = meals_of(b, &[(1, "Lunch"), (2, "Breakfast"), (4, &there)]);
        let foods = [(1, &*here), (2, "Breakfast"), (3, &*here), (4, &*there)];
        assert_eq!(settled(&shared, &a, &b)?, meals_of(all, &foods));
    }
    Ok(())
}

#[test]
fn three_devices_that_added_meals_agree_in_any_order() -> Result<()> {
    use serde_json::json;
    let base = meals_of(json!(["Breakfast", "Lunch"]), &[]);
    let sides = [
        meals_of(json!(["Breakfast", "Lunch", "Tea", "Apple"]), &[(1, "Tea")]),
        meals_of(json!(["Breakfast", "Zoo", "Bun", "Lunch"]), &[(2, "Bun")]),
        meals_of(json!(["Breakfast", "Pie", "Lunch", "Cake"]), &[(3, "Pie")]),
    ];
    let all = json!([
        "Breakfast",
        "Pie",
        "Zoo",
        "Bun",
        "Lunch",
        "Cake",
        "Tea",
        "Apple"
    ]);
    let foods = [(1, "Tea"), (2, "Bun"), (3, "Pie")];
    for [x, y, z] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let two = settled(&base, &sides[x], &sides[y])?;
        let three = settled(&base, &two, &sides[z])?;
        assert_eq!(three, meals_of(all.clone(), &foods));
    }
    Ok(())
}

#[test]
fn only_added_meals_are_kept_without_a_question() -> Result<()> {
    use serde_json::json;
    let layout = format!("layout/{}", day());
    let shared = json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea"]);
    let added = json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea", "Pie"]);
    let many = |name: &str| {
        let more = (0..5_000).map(|i| format!("{name} {i}"));
        json!(["Breakfast".to_owned()]
            .into_iter()
            .chain(more)
            .collect::<Vec<_>>())
    };
    for (base, a, b, why) in [
        (
            shared.clone(),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Supper"]),
            added.clone(),
            "renamed",
        ),
        (
            shared.clone(),
            json!(["Breakfast", "Lunch", "Dinner", "Tea", "Bun"]),
            added.clone(),
            "removed",
        ),
        (
            shared.clone(),
            json!(["Lunch", "Breakfast", "Dinner", "Snacks", "Tea", "Bun"]),
            added.clone(),
            "moved",
        ),
        (
            json!([["Breakfast", "08:00"], "Lunch"]),
            json!([["Breakfast", "08:30"], "Lunch", "Bun"]),
            json!(["Breakfast", "Lunch", "Pie"]),
            "two times",
        ),
        (
            json!(["Breakfast"]),
            json!(["Breakfast", ["Pie", "15:00"]]),
            json!(["Breakfast", ["Pie", "16:00"]]),
            "two times for a new meal",
        ),
        // One of the usual meals is missing on a day that neither had saved.
        (
            json!(null),
            json!(["Breakfast", "Lunch", "Dinner", "Supper"]),
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Pie"]),
            "renamed on a new day",
        ),
        (
            json!(["Breakfast"]),
            many("A"),
            many("B"),
            "more than a phone can read",
        ),
    ] {
        let base = meals_of(base, &[]);
        let a = meals_of(a, &[(1, "Breakfast")]);
        let b = meals_of(b, &[(2, "Breakfast")]);
        for (l, r) in [(&a, &b), (&b, &a)] {
            let asked = merge(&base, l, r, None)?.1.conflicts;
            assert!(asked.contains(&layout), "{why}: {asked:?}");
        }
    }
    // A meal that no list had yet, only a food in it.
    let base = meals_of(json!(null), &[(1, "Tea")]);
    let a = meals_of(
        json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Supper"]),
        &[(1, "Supper")],
    );
    let b = meals_of(added, &[(1, "Tea"), (2, "Pie")]);
    let linked = [food_key(1), food_key(2), layout];
    // At a first sync, the same food in two different new meals tells.
    for base in [base, Records::new()] {
        for (l, r) in [(&a, &b), (&b, &a)] {
            assert_eq!(merge(&base, l, r, None)?.1.conflicts, linked);
        }
    }
    Ok(())
}

#[test]
fn days_start_from_the_usual_meals_or_on_a_phone_from_the_default_ones() -> Result<()> {
    use serde_json::json;
    let usual = |mut records: Records, names: serde_json::Value| -> Result<Records> {
        records.insert(
            "meals".into(),
            serde_json::from_value(json!({"meals": names}))?,
        );
        Ok(records)
    };
    let own = json!(["Meal 1", "Meal 2"]);
    let base = usual(Records::new(), own.clone())?;
    let phone = usual(
        meals_of(
            json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Tea"]),
            &[(1, "Tea")],
        ),
        own.clone(),
    )?;
    let computer = usual(
        meals_of(json!(["Meal 1", "Meal 2", "Pie"]), &[(2, "Pie")]),
        own.clone(),
    )?;
    let all = json!([
        "Breakfast",
        "Lunch",
        "Dinner",
        "Meal 1",
        "Meal 2",
        "Pie",
        "Snacks",
        "Tea"
    ]);
    let both = usual(meals_of(all, &[(1, "Tea"), (2, "Pie")]), own.clone())?;
    assert_eq!(settled(&base, &phone, &computer)?, both);
    // Without one of the usual meals, it may have been renamed.
    let renamed = usual(meals_of(json!(["Meal 1", "Tea"]), &[(1, "Tea")]), own)?;
    let more = json!(["Breakfast", "Lunch", "Dinner", "Snacks", "Late"]);
    let base = usual(Records::new(), more.clone())?;
    for (a, b) in [
        (renamed, computer),
        (
            usual(phone, more.clone())?,
            usual(meals_of(more.clone(), &[(3, "Late")]), more)?,
        ),
    ] {
        let asked = merge(&base, &a, &b, None)?.1.conflicts;
        assert!(asked.contains(&format!("layout/{}", day())), "{asked:?}");
    }
    Ok(())
}

#[test]
fn meals_added_after_a_lost_reply_stay_too() -> Result<()> {
    use serde_json::json;
    let key = format!("layout/{}", day());
    let base = meals_of(json!(["Breakfast", "Lunch"]), &[]);
    let had = meals_of(json!(["Breakfast", "Lunch", "Tea"]), &[(1, "Tea")]);
    let theirs = meals_of(json!(["Breakfast", "Lunch", "Pie"]), &[(2, "Pie")]);
    let sent = settled(&base, &had, &theirs)?;
    for ids in [false, true] {
        let mut device = Interrupted::new(ids, &base);
        device.save(&theirs, history::new_id());
        let id = device.send(&had, &sent, &[])?;
        device.save(&sent, id);
        let more = meals_of(
            json!(["Breakfast", "Lunch", "Tea", "Bun"]),
            &[(1, "Tea"), (3, "Bun")],
        );
        let (base, here, asked) = device.recover(&more)?;
        assert!(asked.is_empty(), "{asked:?}");
        assert_eq!(
            settled(&base, &here, &sent)?,
            meals_of(
                json!(["Breakfast", "Lunch", "Pie", "Tea", "Bun"]),
                &[(1, "Tea"), (2, "Pie"), (3, "Bun")],
            )
        );
        // This also looks like one meal less and one more.
        let renamed = meals_of(json!(["Breakfast", "Lunch", "Bun"]), &[(1, "Bun")]);
        assert!(device.recover(&renamed)?.2.contains(&key));
        // It adds the other device's meal as well. Then someone adds one more,
        // or takes that one out.
        let both = json!(["Breakfast", "Lunch", "Tea", "Pie"]);
        let both = meals_of(both, &[(1, "Tea")]);
        for (list, out) in [
            (json!(["Breakfast", "Lunch", "Pie", "Tea", "Bun"]), false),
            (json!(["Breakfast", "Lunch", "Tea"]), true),
            (json!(null), true),
        ] {
            let mut device = device.clone();
            assert!(device.recover(&both)?.2.is_empty());
            let after = meals_of(list, &[(1, "Tea"), (2, "Lunch")]);
            device.save(&after, history::new_id());
            let (base, here, asked) = device.recover(&both)?;
            // Without ids, nothing tells that the upload arrived.
            assert_eq!(asked.contains(&key), out || !ids, "{asked:?}");
            if ids && !out {
                assert_eq!(settled(&base, &here, &after)?, after);
            }
        }
    }
    Ok(())
}

#[test]
fn meal_time_roundtrips_and_preserves_legacy_layouts() -> Result<()> {
    use serde_json::json;
    let a = database()?;
    let b = database()?;
    let key = format!("layout/{}", day());
    a.ensure_daily_meals(day())?;
    let legacy = store::read(&a.conn)?;
    let old = json!({"layout":["Breakfast","Lunch","Dinner","Snacks"]});
    assert_eq!(serde_json::to_value(&legacy[&key])?, old);
    store::apply(&b.conn, &Records::new(), &legacy)?;
    let set = |time: Option<&str>| {
        crate::desktop::dispatch(&a, "setDailyMealTime", json!([day(), "Dinner", time]))
    };
    set(Some("18:45"))?;
    let wire = serde_json::to_vec(&store::read(&a.conn)?)?;
    let timed = serde_json::from_slice::<Records>(&wire)?;
    records::validate(&timed)?;
    let slots = serde_json::to_value(&timed[&key])?["layout"].take();
    assert_eq!(slots[2], json!(["Dinner", "18:45"]));
    assert!(serde_json::from_value::<Vec<String>>(slots).is_err());
    store::apply(&b.conn, &legacy, &timed)?;
    assert_eq!(store::read(&b.conn)?, timed);
    for bad in [
        json!([["Breakfast", "24:01"]]),
        json!(["Lunch", ["Lunch", "12:05"]]),
    ] {
        let mut invalid = timed.clone();
        invalid.insert(key.clone(), serde_json::from_value(json!({"layout":bad}))?);
        assert!(records::validate(&invalid).is_err());
    }
    set(None)?;
    let cleared = store::read(&a.conn)?;
    assert_eq!(cleared, legacy);
    store::apply(&b.conn, &timed, &cleared)?;
    assert_eq!(store::read(&b.conn)?, legacy);
    Ok(())
}

#[test]
fn roundtrip_with_colliding_local_ids_then_delete_and_restore() -> Result<()> {
    let a = database()?;
    let b = database()?;
    sample(&a)?;
    let other = b.create_custom_food("Other food", 100.0, 1.0, 1.0, 1.0)?;
    b.add_diary_entry(day(), "Lunch", other, 1.0, None, 100.0)?;
    b.add_activity(day(), "Stretch", 12, false)?;
    let local = store::read(&b.conn)?;
    let remote = store::read(&a.conn)?;
    let bytes = serde_json::to_vec(&remote)?;
    assert!(!std::str::from_utf8(&bytes)?.contains("local-only"));
    assert_eq!(remote, serde_json::from_slice::<Records>(&bytes)?);
    let (merged, report) = merge(&Records::new(), &local, &remote, None)?;
    assert!(report.conflicts.is_empty());
    store::apply(&b.conn, &local, &merged)?;
    assert_eq!(store::read(&b.conn)?, merged);
    assert_eq!(b.get_note(day()), a.get_note(day()));
    assert_eq!(b.get_setting("web_appearance"), None);
    let ids: i64 = b.conn.query_row(
        "SELECT count(DISTINCT food_id) FROM diary_entries WHERE deleted_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(ids, 2);
    let empty = Records::new();
    store::apply(&b.conn, &merged, &empty)?;
    assert_eq!(store::read(&b.conn)?, empty);
    store::apply(&b.conn, &empty, &merged)?;
    assert_eq!(store::read(&b.conn)?, merged);
    Ok(())
}

#[test]
fn new_diary_values_are_syncable_or_rejected_before_the_write() -> Result<()> {
    let db = database()?;
    let d = day();
    let food = db.create_custom_food("Grain", 100.0, 1.0, 2.0, 3.0)?;
    let original = store::read(&db.conn)?;
    for bad in ["abc", "-5", "2.5", "4294967296"] {
        assert!(db.set_setting("water_target_ml", bad).is_err());
    }
    for bad in ["bad\u{1b}text", "bad\0text", "bad\u{7f}text"] {
        assert!(db.save_note(d, bad).is_err());
        assert!(db.create_custom_food(bad, 10.0, 1.0, 1.0, 1.0).is_err());
        assert!(db.create_recipe(bad, &[(food, 20.0)], 1.0).is_err());
        assert!(db.add_meal(bad).is_err());
        assert!(db.add_activity(d, bad, 50, true).is_err());
        assert!(db.log_weight(d, 70.0, Some(bad)).is_err());
        assert!(db.log_body_fat(d, 20.0, Some(bad)).is_err());
    }
    assert!(db
        .add_diary_entry(d, "Lunch", food, 0.0, None, 50.0)
        .is_err());
    assert!(db.save_day_as_template(d, "Empty").is_err());
    assert_eq!(store::read(&db.conn)?, original);
    let pasted = "a\u{b}b\u{c}c\u{85}d";
    crate::desktop::dispatch(&db, "saveNote", serde_json::json!([d, pasted]))?;
    assert_eq!(db.get_note(d).as_deref(), Some("a\nb\nc\nd"));
    db.log_weight(d, 70.0, Some(pasted))?;
    db.log_body_fat(d, 20.0, Some(pasted))?;
    let mut rows = store::read(&db.conn)?;
    records::validate(&rows)?;
    let key = format!("note/{d}");
    rows.insert(key.clone(), Record::Note("secret\u{1b}".into()));
    let error = records::validate(&rows).unwrap_err().to_string();
    assert!(error.contains(&key));
    assert!(!error.contains("secret"));
    Ok(())
}

#[test]
fn sync_preserves_template_scope_and_recipe_mode_even_for_a_single_meal() -> Result<()> {
    let left = database()?;
    sample(&left)?;
    left.save_template(day(), "One meal", Some("Breakfast"))?;
    let rows = store::read(&left.conn)?;
    let right = database()?;
    store::apply(&right.conn, &Records::new(), &rows)?;
    let list = right.list_day_templates()?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, "day");
    assert_eq!(list[1].kind, "meal");
    let recipe = right.get_diary_entries(day())?[0].food_id;
    assert_eq!(
        right.get_setting(&format!("recipe_servings/{recipe}")),
        Some("2".into())
    );
    assert_eq!(store::read(&right.conn)?, rows);
    Ok(())
}

#[test]
fn finished_recipe_weights_round_trip_without_becoming_automatic() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let mut rows = store::read(&db.conn)?;
    let key = rows
        .iter()
        .find_map(|(k, v)| match v {
            Record::Food(f) if f.recipe => Some(k.clone()),
            _ => None,
        })
        .unwrap();
    let set = |rows: &mut Records, count: Option<f64>, grams: f64| {
        if let Some(Record::Food(f)) = rows.get_mut(&key) {
            f.servings = count;
            f.yield_grams = Some(grams);
        }
    };
    set(&mut rows, Some(2.), 60.);
    assert!(records::validate(&rows).is_err());
    set(&mut rows, None, 0.);
    assert!(records::validate(&rows).is_err());
    set(&mut rows, None, 60.);
    let wire = serde_json::to_vec(&rows)?;
    let rows: Records = serde_json::from_slice(&wire)?;
    records::validate(&rows)?;
    let other = database()?;
    store::apply(&other.conn, &Records::new(), &rows)?;
    let recipe = other.get_diary_entries(day())?[0].food_id;
    assert_eq!(
        other
            .get_setting(&format!("recipe_yield/{recipe}"))
            .as_deref(),
        Some("60")
    );
    assert_eq!(
        other.get_setting(&format!("recipe_servings/{recipe}")),
        None
    );
    assert_eq!(store::read(&other.conn)?, rows);
    Ok(())
}

#[test]
fn retiring_a_legacy_recipe_keeps_only_an_independent_weight_backfill() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let mut base = store::read(&db.conn)?;
    let (key, recipe) = base
        .iter_mut()
        .find_map(|(k, v)| match v {
            Record::Food(f) if f.recipe => Some((k.clone(), f)),
            _ => None,
        })
        .unwrap();
    recipe.servings = None;
    recipe.yield_grams = None;
    let mut old = recipe.clone();
    old.retired = true;
    let mut retirement = base.clone();
    retirement.insert(key.clone(), Record::Food(old.clone()));
    let mut filled = base.clone();
    let Some(Record::Food(food)) = filled.get_mut(&key) else {
        unreachable!()
    };
    food.yield_grams = Some(60.0);
    old.yield_grams = Some(60.0);
    for (local, remote) in [(&retirement, &filled), (&filled, &retirement)] {
        let (merged, report) = merge(&base, local, remote, None)?;
        assert!(report.conflicts.is_empty());
        assert_eq!(report.auto_merged, 1);
        assert_eq!(merged[&key], Record::Food(old.clone()));
        records::validate(&merged)?;
    }
    assert!(independent::merge(None, retirement.get(&key), filled.get(&key)).is_none());
    if let Some(Record::Food(f)) = filled.get_mut(&key) {
        f.ingredients[0].1 += 5.0;
    }
    assert_eq!(merge(&base, &retirement, &filled, None)?.1.conflicts, [key]);
    Ok(())
}

#[test]
fn shared_input_boundaries_use_characters_and_keep_saved_values() -> Result<()> {
    let db = database()?;
    let d = day();
    db.add_daily_meal(d, &"🍐".repeat(60))?;
    assert!(db.add_daily_meal(d, &"🍐".repeat(61)).is_err());
    let food = db.create_custom_food(&"é".repeat(180), 100.0, 1.0, 2.0, 3.0)?;
    assert!(db
        .create_custom_food(&"é".repeat(181), 100., 1., 2., 3.)
        .is_err());
    db.add_diary_entry(d, "Lunch", food, 1., None, 50.)?;
    db.save_day_as_template(d, &"T".repeat(120))?;
    assert!(db.save_day_as_template(d, &"T".repeat(121)).is_err());
    db.add_activity(d, &"b".repeat(250), 1, true)?;
    assert!(db.add_activity(d, &"b".repeat(251), 1, true).is_err());
    let note = "🍐".repeat(10000);
    db.save_note(d, &note)?;
    assert!(db.save_note(d, &format!("{note}a")).is_err());
    assert_eq!(db.get_note(d), Some(note));
    for v in ["1", "1000000"] {
        db.set_setting("water_target_ml", v)?;
    }
    for v in ["0", "1000001"] {
        assert!(db.set_setting("water_target_ml", v).is_err());
    }
    for n in [-1, 0, 1000000, 1000001] {
        let saved = db.save_profile(&crate::db::UserProfile {
            calorie_target: Some(n),
            ..Default::default()
        });
        assert_eq!(saved.is_ok(), (0..=1000000).contains(&n));
    }
    Ok(())
}

#[test]
fn a_diary_over_old_phone_limits_roundtrips() -> Result<()> {
    let db = database()?;
    let d = day();
    let meal = "M".repeat(60);
    let food = db.create_custom_food("Grain", 100.0, 1.0, 2.0, 3.0)?;
    db.add_daily_meal(d, &meal)?;
    for _ in 0..201 {
        db.add_diary_entry(d, &meal, food, 1.0, None, 50.0)?;
    }
    db.save_day_as_template(d, &"T".repeat(120))?;
    db.add_activity(d, &"A".repeat(250), 50, true)?;
    db.save_note(d, &"n".repeat(10000))?;
    db.log_water(d, 21000)?;
    db.save_profile(&crate::db::UserProfile {
        height_cm: Some(40.0),
        calorie_target: Some(0),
        ..Default::default()
    })?;
    for target in ["0", "20001"] {
        // Simulate an older writer. New input has its own stricter limits.
        let mut rows = store::read(&db.conn)?;
        for rec in rows.values_mut() {
            match rec {
                Record::Layout(slots) => {
                    for slot in slots {
                        if slot.fields().0 == meal {
                            *slot = records::MealSlot::Untimed("M".repeat(120));
                        }
                    }
                }
                Record::Entry(e) => e.item.meal = "M".repeat(120),
                Record::Template(t) => {
                    for item in &mut t.items {
                        item.meal = "M".repeat(120);
                    }
                    t.name = "T".repeat(200);
                }
                Record::Activity(a) => a.name = "A".repeat(300),
                Record::Note(n) => *n = "n".repeat(65536),
                _ => {}
            }
        }
        rows.insert(
            "setting/water_target_ml".into(),
            Record::Setting(target.into()),
        );
        records::validate(&rows)?;
        let other = database()?;
        store::apply(&other.conn, &Records::new(), &rows)?;
        assert_eq!(store::read(&other.conn)?, rows);
    }
    Ok(())
}

#[test]
fn catalog_lookup_does_not_assume_an_integer_id_matches() -> Result<()> {
    let a = database()?;
    let b = database()?;
    for (db, id) in [(&a, 31), (&b, 63)] {
        db.conn.execute(
            "INSERT INTO food_sources(code,name) VALUES ('sample','Sample')",
            [],
        )?;
        db.conn.execute(
            "INSERT INTO foods(id,description,source_id,source_food_id) VALUES (?1,'oats',1,'ref')",
            [id],
        )?;
    }
    a.add_diary_entry(day(), "Breakfast", 31, 1.0, None, 100.0)?;
    let remote = store::read(&a.conn)?;
    let missing = database()?;
    let error = store::apply(&missing.conn, &Records::new(), &remote)
        .map_err(store::import_error)
        .unwrap_err()
        .to_string();
    assert!(error.contains("sample food ref"), "{error}");
    assert!(error.contains("oats"), "{error}");
    // A peer with a translation, or a snapshot from before the label
    // existed, must still match without generating a change to sync.
    let mut legacy = serde_json::to_value(&remote)?;
    let key = remote.keys().find(|k| k.starts_with("entry/")).unwrap();
    let catalog = legacy[key]["entry"]["item"]["food"]["catalog"]
        .as_object_mut()
        .unwrap();
    assert_eq!(catalog.remove("label"), Some(serde_json::json!("oats")));
    assert_eq!(serde_json::from_value::<Records>(legacy)?, remote);
    b.conn
        .execute("UPDATE foods SET description='Avoine' WHERE id=63", [])?;
    assert!(error.contains("Breakfast"), "{error}");
    assert!(error.contains(&day().to_string()), "{error}");
    let hidden = store::import_error(anyhow::anyhow!("database details"));
    assert!(!hidden.to_string().contains("database details"));
    store::apply(&b.conn, &Records::new(), &remote)?;
    assert_eq!(store::read(&b.conn)?, remote);
    Ok(())
}

#[test]
fn different_sugar_labels_roundtrip_but_grams_and_milligrams_do_not() -> Result<()> {
    let cli = database()?;
    cli.insert_custom_food(
        "Fruit",
        [None, None, None, None, None, Some(8.25), None],
        None,
    )?;
    let remote = store::read(&cli.conn)?;
    for units in ["G", "g", "MG"] {
        let desktop = database()?;
        desktop.conn.execute(
            "INSERT INTO nutrients(id,name,unit) VALUES (2000,'Sugars, Total',?1)",
            [units],
        )?;
        let tx = desktop.conn.unchecked_transaction()?;
        let result = store::apply(&tx, &Records::new(), &remote);
        if units == "MG" {
            assert!(result.is_err());
            tx.rollback()?;
            assert!(store::read(&desktop.conn)?.is_empty());
        } else {
            result?;
            tx.commit()?;
            assert_eq!(store::read(&desktop.conn)?, remote);
        }
    }
    Ok(())
}

#[test]
fn repeated_food_facts_refresh_on_each_snapshot() -> Result<()> {
    let db = database()?;
    db.ensure_core_macro_nutrients()?;
    db.conn.execute_batch(
        "INSERT INTO food_sources(code,name) VALUES ('sample','Sample');
         INSERT INTO foods(id,description,source_id,source_food_id) VALUES (32,'sample',1,'1234');
         INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (32,1008,280);",
    )?;
    for meal in ["Lunch", "Dinner"] {
        db.add_diary_entry(day(), meal, 32, 1.0, None, 100.0)?;
    }
    db.save_day_as_template(day(), "Repeated food")?;
    let before = store::read(&db.conn)?;
    db.conn
        .execute("UPDATE food_nutrients SET amount=310 WHERE food_id=32", [])?;
    let after = store::read(&db.conn)?;
    for (key, record) in &before {
        if matches!(record, Record::Entry(_) | Record::Template(_)) {
            assert_ne!(&after[key], record);
        }
    }
    records::validate(&after)?;
    Ok(())
}

#[test]
fn catalog_barcode_requires_matching_nutrient_facts() -> Result<()> {
    let a = database()?;
    let b = database()?;
    for (db, kcal) in [(&a, 280.0), (&b, 310.0)] {
        db.ensure_core_macro_nutrients()?;
        db.conn.execute_batch(
            "INSERT INTO food_sources(code,name) VALUES ('off','Open Food Facts');
             INSERT INTO foods(id,description,source_id,source_food_id) VALUES (32,'sample',1,'1234');"
        )?;
        db.conn.execute(
            "INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (32,1008,?1)",
            [kcal],
        )?;
    }
    a.add_diary_entry(day(), "Lunch", 32, 1.0, None, 100.0)?;
    let remote = store::read(&a.conn)?;
    assert!(store::apply(&b.conn, &Records::new(), &remote).is_err());
    assert!(store::read(&b.conn)?.is_empty());

    // Disjoint entries using contradictory facts can't silently coexist.
    b.add_diary_entry(day(), "Dinner", 32, 1.0, None, 100.0)?;
    let mut merged = store::read(&b.conn)?;
    merged.extend(remote.clone());
    assert!(records::validate(&merged).is_err());
    b.conn
        .execute("UPDATE food_nutrients SET amount=280 WHERE food_id=32", [])?;
    let local = store::read(&b.conn)?;
    let mut matched = local.clone();
    matched.extend(remote);
    records::validate(&matched)?;
    store::apply(&b.conn, &local, &matched)?;
    assert_eq!(store::read(&b.conn)?, matched);
    Ok(())
}

#[test]
fn an_offline_log_keeps_retired_recipe_facts() -> Result<()> {
    let a = database()?;
    let grain = a.create_custom_food("Sample grain", 365.7, 14.0, 63.2, 5.88)?;
    let recipe = a.create_recipe("Sample bowl", &[(grain, 70.0)], 1.0)?;
    let base = store::read(&a.conn)?;
    a.add_diary_entry(day(), "Breakfast", recipe, 1.0, None, 70.0)?;
    let local = store::read(&a.conn)?;
    let (merged, report) = merge(&base, &local, &Records::new(), None)?;
    assert!(report.conflicts.is_empty());
    assert_eq!(
        merged
            .values()
            .filter(|v| matches!(v,Record::Food(f) if f.retired))
            .count(),
        2
    );
    let b = database()?;
    store::apply(&b.conn, &Records::new(), &merged)?;
    assert_eq!(store::read(&b.conn)?, merged);
    Ok(())
}

#[test]
fn concurrent_delete_and_update_needs_explicit_choice() -> Result<()> {
    let key = "note/2040-03-07".to_string();
    let base = Records::from([(key.clone(), Record::Note("one".into()))]);
    let local = Records::from([(key.clone(), Record::Note("two".into()))]);
    let remote = Records::from([("sleep/2040-03-07".into(), Record::Sleep(8.0))]);
    let (_, report) = merge(&base, &local, &remote, None)?;
    assert_eq!(report.conflicts, vec![key.clone()]);
    let (keep, _) = merge(&base, &local, &remote, Some(Resolution::Local))?;
    assert_eq!(keep.len(), 2);
    assert_eq!(keep[&key], local[&key]);
    let (remove, _) = merge(&base, &local, &remote, Some(Resolution::Remote))?;
    assert_eq!(remove, remote);
    Ok(())
}

/// What a later version may add, and what it may not. See self-host/README.md.
#[test]
fn only_new_kinds_and_new_fields_are_passed_along() -> Result<()> {
    use serde_json::{json, Value};
    let db = database()?;
    sample(&db)?;
    let known = serde_json::to_value(store::read(&db.conn)?)?;
    let kind = |kind: &str| -> String {
        let keys = known.as_object().unwrap().keys();
        let mut keys = keys.filter(|key| key.starts_with(kind));
        keys.next().unwrap().clone()
    };
    let read = |change: &dyn Fn(&mut Value)| -> Result<Value> {
        let mut all = known.clone();
        change(&mut all);
        let records: Records = serde_json::from_value(all.clone())?;
        records::validate(&records)?;
        // Another device stores all of it and gives it back.
        let other = database()?;
        store::apply(&other.conn, &Records::new(), &records)?;
        let back = store::read(&other.conn)?;
        ensure!(back == records);
        ensure!(serde_json::to_value(back)? == all);
        Ok(all)
    };
    for key in ["entry", "activity", "food", "template", "profile"] {
        read(&|all| all[&kind(key)][key]["added"] = json!({"a": [1, null, "é"]}))?;
    }
    read(&|all| all[&kind("entry")]["entry"]["item"]["added"] = json!(0.25))?;
    read(&|all| all["plan"] = json!({"plan": {"any": ["thing"]}}))?;
    read(&|all| all["plan/a/b"] = json!({ "plan": null }))?;
    // The rest needs a higher number for the format.
    let unreadable: [&dyn Fn(&mut Value); 12] = [
        &|all| all["setting/theme"] = json!({"setting": "1"}),
        &|all| all["note/2040-01-01/a"] = json!({"note": "a"}),
        &|all| all["note/2040-01-01"] = json!({"note": {"text": "a"}}),
        &|all| all["note/2040-01-01"] = json!({"note": "a", "added": 1}),
        &|all| all["note/2040-01-01"] = json!({"text": "a"}),
        &|all| all["plan/1"] = json!({"other": 1}),
        &|all| all["plan/1"] = json!({"plan": 1, "other": 1}),
        &|all| all["plan/1"] = json!({}),
        &|all| all["plan/1"] = json!({"plan": "invalid \u{1b}"}),
        &|all| all["plan/1"] = json!({"plan": {"\u{1b}": 1}}),
        &|all| all["plan/\u{1b}"] = json!({"plan": 1}),
        &|all| all[&kind("template")]["template"]["items"][0]["added"] = json!(1),
    ];
    for (i, change) in unreadable.iter().enumerate() {
        assert!(read(change).is_err(), "{i}");
    }
    Ok(())
}

/// Every field that a later version added is merged for itself. Its values
/// never make this app ask about a meal.
#[test]
fn added_fields_merge_apart_from_the_known_ones() -> Result<()> {
    use serde_json::{json, Value};
    let db = database()?;
    sample(&db)?;
    let known = store::read(&db.conn)?;
    let key = known.keys().find(|k| k.starts_with("entry/")).unwrap();
    let with = |grams: f64, added: Value| -> Result<Records> {
        let mut record = serde_json::to_value(&known[key])?;
        record["entry"]["item"]["grams"] = json!(grams);
        record["entry"]
            .as_object_mut()
            .unwrap()
            .extend(added.as_object().unwrap().clone());
        let mut all = known.clone();
        all.insert(key.clone(), serde_json::from_value(record)?);
        Ok(all)
    };
    let base = with(1.0, json!({"a": 1, "b": 1, "c": 1}))?;
    let ours = with(2.0, json!({"a": 2, "b": 1}))?;
    let theirs = with(1.0, json!({"a": 1, "b": 2, "c": 1, "d": 2}))?;
    let both = with(2.0, json!({"a": 2, "b": 2, "d": 2}))?;
    for (l, r) in [(&ours, &theirs), (&theirs, &ours)] {
        let (merged, report) = merge(&base, l, r, None)?;
        assert_eq!((merged, report.conflicts.len()), (both.clone(), 0));
    }
    // A choice is about what the person sees. The fields still merge.
    let theirs = with(3.0, json!({"a": 1, "b": 2, "c": 1, "d": 2}))?;
    let (_, report) = merge(&base, &ours, &theirs, None)?;
    assert_eq!(report.conflicts, std::slice::from_ref(key));
    let detail = differences::compare(&db.conn, &ours, &theirs, key);
    assert!(detail.iter().any(|d| d.field == "D" && d.remote == "2"));
    for (side, grams) in [(Resolution::Local, 2.0), (Resolution::Remote, 3.0)] {
        let (merged, _) = merge(&base, &ours, &theirs, Some(side))?;
        assert_eq!(merged, with(grams, json!({"a": 2, "b": 2, "d": 2}))?);
    }
    // Without a history, one side can simply not know a field yet.
    let (old, new) = (with(1.0, json!({}))?, with(1.0, json!({"a": 1}))?);
    for (l, r) in [(&old, &new), (&new, &old)] {
        let (merged, report) = merge(&Records::new(), l, r, None)?;
        assert_eq!((&merged, report.conflicts.len()), (&new, 0));
    }
    let other = with(1.0, json!({"a": 2}))?;
    let (_, report) = merge(&Records::new(), &other, &new, None)?;
    assert_eq!(report.conflicts.len(), 1);
    Ok(())
}

#[test]
fn rejects_unknown_settings_and_invalid_text() {
    for (key, value) in [
        ("setting/theme", Record::Setting("1".into())),
        ("note/2040-02-31", Record::Note("invalid date".into())),
        ("note/2040-01-01", Record::Note("invalid \x1b".into())),
        ("note/2040-01-01", Record::Sleep(8.0)),
        ("default", Record::Default("missing".into())),
    ] {
        assert!(records::validate(&Records::from([(key.to_owned(), value)])).is_err());
    }
}

#[test]
fn selecting_a_template_deleted_elsewhere_is_a_resolvable_conflict() -> Result<()> {
    let mut base = Records::new();
    let key = format!("template/{}", uuid::Uuid::new_v4());
    base.insert(
        key.clone(),
        Record::Template(records::Template {
            kind: None,
            name: "Test".into(),
            created_at: "2040-03-07".into(),
            items: vec![],
            extra: records::Extra::default(),
        }),
    );
    let mut local = base.clone();
    local.insert("default".into(), Record::Default(key.clone()));
    let remote = Records::new();
    let (_, report) = merge(&base, &local, &remote, None)?;
    assert_eq!(report.conflicts, vec!["default".to_string(), key]);
    assert_eq!(
        merge(&base, &local, &remote, Some(Resolution::Local))?.0,
        local
    );
    assert_eq!(
        merge(&base, &local, &remote, Some(Resolution::Remote))?.0,
        remote
    );
    // Both records deleted by one device, no concurrent edit.
    let (after, report) = merge(&local, &local, &remote, None)?;
    assert!(report.conflicts.is_empty() && after.is_empty());
    Ok(())
}

// A fresh, loopback-only connection for each step of an exchange. All diary
// data and credentials are disposable. No requests leave the test process.
fn reply(
    listener: &std::net::TcpListener,
    responses: Vec<(&'static str, String)>,
) -> Result<std::thread::JoinHandle<Result<Vec<String>>>> {
    reply_with(listener, responses, || Ok(()))
}

pub(super) fn unpacked(gzip: bool, body: Vec<u8>) -> Result<Vec<u8>> {
    if !gzip {
        return Ok(body);
    }
    let mut plain = Vec::new();
    std::io::copy(&mut flate2::read::GzDecoder::new(&body[..]), &mut plain)?;
    Ok(plain)
}

// The thread returns each request it received, headers and body together.
fn reply_with(
    listener: &std::net::TcpListener,
    responses: Vec<(&'static str, String)>,
    mut during_put: impl FnMut() -> Result<()> + Send + 'static,
) -> Result<std::thread::JoinHandle<Result<Vec<String>>>> {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = listener.try_clone()?;
    Ok(std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            let mut input = BufReader::new(&stream);
            let mut n = 0;
            let mut request = String::new();
            for line in input.by_ref().lines() {
                let line = line?;
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    n = value.trim().parse::<usize>()?;
                }
                request += &line;
                request.push('\n');
            }
            let mut received = vec![0; n];
            input.read_exact(&mut received)?;
            let gzip = request.contains("content-encoding: gzip");
            let received = unpacked(gzip, received)?;
            requests.push(request + std::str::from_utf8(&received)?);
            if n != 0 {
                during_put()?;
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(requests)
    }))
}

#[test]
fn a_newer_format_is_never_merged_or_replaced() -> Result<()> {
    use serde_json::json;
    let db = database()?;
    db.save_note(day(), "local")?;
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let (token, pairing) = ("e".repeat(64), uuid::Uuid::new_v4().to_string());
    let id = uuid::Uuid::new_v4().to_string();
    let sync =
        |apply, preview: Option<&str>| exchange(&db, &url, &token, &pairing, apply, None, preview);
    // Before 1.0 a diary didn't state its format. Read it, and upload ours.
    let old = json!({"diary_id":id, "revision":4,
        "records":{"note/2040-05-01":{"note":"earlier"}}})
    .to_string();
    let tag = format!("W/\"{}\"", "ab".repeat(32));
    let ack = json!({"diary_id":id, "revision":5, "etag":tag}).to_string();
    let same: &str = format!("304 Not Modified\r\nETag: {tag}").leak();
    let handle = reply(
        &server,
        vec![
            ("200 OK", old.clone()),
            ("200 OK", old),
            ("200 OK", ack),
            (same, String::new()),
        ],
    )?;
    let check = sync(false, None)?;
    assert_eq!((check.uploaded, check.downloaded), (1, 1));
    assert!(sync(true, Some(&check.preview_id))?.applied);
    // The upload's validator covers the baseline, so nothing downloads again.
    assert_eq!(store::cached(&db.conn, &pairing)?.unwrap().0, tag);
    let idle = sync(true, None)?;
    assert!(idle.applied);
    assert_eq!((idle.uploaded, idle.downloaded, idle.revision), (0, 0, 5));
    let requests = handle.join().unwrap()?;
    for (i, request) in requests.iter().enumerate() {
        assert_eq!(
            request.to_ascii_lowercase().contains("nutriterm-ack: etag"),
            i == 2
        );
    }
    let body: serde_json::Value = serde_json::from_str(requests[2].lines().last().unwrap())?;
    // This server has no ids, so older apps can still use it as well.
    assert_eq!(
        (&body["schema"], &body["revision"]),
        (&json!(WITHOUT_IDS), &json!(4))
    );
    assert!(body.get("parent").is_none() && body.get("next").is_none());
    assert!(requests[3]
        .to_ascii_lowercase()
        .contains(&format!("if-none-match: {}", tag.to_ascii_lowercase())));

    // The records in a newer format can be unreadable here. Say what helps.
    let before = store::read(&db.conn)?;
    let newer = json!({"diary_id":id, "revision":6, "schema":SCHEMA + 1, "extra":[],
        "records":{"future/1":{"future":true}}})
    .to_string();
    for apply in [false, true] {
        let handle = reply(&server, vec![("200 OK", newer.clone())])?;
        let error = sync(apply, None).unwrap_err().to_string();
        assert!(error.contains("Update Nutriterm"), "{error}");
        handle.join().unwrap()?;
    }
    // Another app sharing this diary can have saved the newer baseline.
    db.conn.execute(
        "UPDATE sync_diaries SET state=?1 WHERE diary_id=?2",
        params![newer.into_bytes(), id],
    )?;
    let current = json!({"diary_id":id, "revision":7, "schema":SCHEMA, "records":{}});
    let handle = reply(&server, vec![("200 OK", current.to_string())])?;
    let error = sync(true, None).unwrap_err().to_string();
    assert!(error.contains("Update Nutriterm"), "{error}");
    handle.join().unwrap()?;
    assert_eq!(store::read(&db.conn)?, before);

    for schema in [json!(0), json!(-1), json!("2"), json!(null), json!(1.5)] {
        let bad = json!({"diary_id":id, "revision":1, "schema":schema, "records":{}});
        let error = parse::<State>(bad.to_string().as_bytes(), "bad").unwrap_err();
        assert_eq!(error.to_string(), "bad");
    }
    Ok(())
}

#[test]
fn editing_while_the_server_is_accepting_a_put_keeps_the_newer_edit() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().to_path_buf();
    let db = Database::open(Some(&dir))?;
    store::initialize(&db.conn)?;
    let other = Database::open(Some(&dir))?;
    other.conn.busy_timeout(std::time::Duration::from_secs(1))?;
    db.save_note(day(), "earlier")?;
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let token = "b".repeat(64);
    use crate::connection;
    let file = dir.join("test-device");
    std::fs::write(&file, &token)?;
    connection::connect(&dir, &url, &file)?;
    let pairing = connection::pairing_id(&dir)?.unwrap();
    let second = dir.clone();
    let current = pairing.clone();
    let mut remote = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 5,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let before = ("200 OK", serde_json::to_string(&remote)?);
    remote.records = store::read(&db.conn)?;
    remote.revision += 1;
    let ack = serde_json::json!({"diary_id":remote.diary_id, "revision":6});
    let handle = reply_with(
        &server,
        vec![
            before.clone(),
            before,
            ("200 OK", ack.to_string()),
            ("200 OK", serde_json::to_string(&remote)?),
        ],
        move || {
            assert!(connection::disconnect_paired(&second, &current).is_err());
            assert!(connection::disconnect(&second).is_err());
            let error = connection::exchange_paired(&other, &second, &current).unwrap_err();
            assert!(error.to_string().contains("already in progress"));
            other.save_note(day(), "later")
        },
    )?;
    let check = connection::preview_paired(&db, &dir, &pairing)?;
    let error = connection::exchange(&db, &dir, true, None, Some(&check.preview_id)).unwrap_err();
    assert!(error.to_string().contains("diary changed during sync"));
    let retry = connection::preview_paired(&db, &dir, &pairing)?;
    handle.join().unwrap()?;
    connection::disconnect_paired(&dir, &pairing)?;
    assert!(connection::server(&dir)?.is_none());
    assert!(retry.conflicts.is_empty());
    assert_eq!((retry.uploaded, retry.downloaded), (1, 0));
    assert_eq!(db.get_note(day()).as_deref(), Some("later"));
    Ok(())
}

#[test]
fn preview_is_bound_to_both_sides_and_stale_put_rolls_back() -> Result<()> {
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let token = "a".repeat(64);
    let pairing = uuid::Uuid::new_v4().to_string();
    let db = database()?;
    db.log_sleep(day(), 7.0)?;
    let mut remote = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 2,
        schema: SCHEMA,
        id: None,
        records: Records::from([("note/2040-03-07".into(), Record::Note("remote".into()))]),
    };
    let get = ("200 OK", serde_json::to_string(&remote)?);
    let handle = reply(
        &server,
        vec![
            get.clone(),
            get.clone(),
            get.clone(),
            ("409 Conflict", "private text".into()),
        ],
    )?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert_eq!(
        (check.uploaded, check.downloaded, check.applied),
        (1, 1, false)
    );
    assert!(db.get_note(day()).is_none());
    db.log_sleep(day(), 8.0)?;
    assert!(exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id)
    )
    .is_err());
    db.log_sleep(day(), 7.0)?;
    let err = exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("changed") && !err.contains("private text") && !err.contains(&token));
    handle.join().unwrap()?;
    assert!(db.get_note(day()).is_none());
    remote.revision += 1;
    let newer = reply(&server, vec![("200 OK", serde_json::to_string(&remote)?)])?;
    assert!(exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id)
    )
    .is_err());
    newer.join().unwrap()?;
    assert!(db.get_note(day()).is_none());
    let next = reply(&server, vec![("200 OK", serde_json::to_string(&remote)?)])?;
    let retry = exchange(&db, &url, &token, &pairing, false, None, None)?;
    next.join().unwrap()?;
    assert!(retry.conflicts.is_empty());
    assert_eq!((retry.uploaded, retry.downloaded), (1, 1));
    Ok(())
}

/// One device that gets no reply to its uploads, and a server with or
/// without revision ids.
#[derive(Clone)]
struct Interrupted {
    ids: Option<Vec<String>>,
    revision: u64,
    server: Records,
    base: Records,
    note: Option<Vec<u8>>,
}

impl Interrupted {
    fn new(ids: bool, base: &Records) -> Self {
        Self {
            ids: ids.then(|| vec![history::new_id()]),
            revision: 1,
            server: base.clone(),
            base: base.clone(),
            note: None,
        }
    }

    fn history(&self) -> history::History {
        history::History::received(self.revision, self.ids.clone()).unwrap()
    }

    fn verdict(&self) -> Result<pending::Verdict> {
        let note = pending::Note::parse(self.note.as_deref())?;
        Ok(note.judge(&self.history(), &self.server))
    }

    /// The upload is on its way. Save the result with the returned id.
    fn send(&mut self, local: &Records, next: &Records, asked: &[String]) -> Result<String> {
        let (base, ..) = self.recover(local)?;
        let upload = self.verdict()?.stage(&pending::Upload {
            server: &self.history(),
            base: &base,
            local,
            remote: &self.server,
            next,
            asked,
        })?;
        self.note = Some(upload.note);
        assert_eq!(upload.next.is_some(), self.ids.is_some());
        Ok(upload.next.unwrap_or_default())
    }

    fn save(&mut self, records: &Records, id: String) {
        self.server = records.clone();
        self.revision += 1;
        if let Some(ids) = &mut self.ids {
            ids.push(id);
        }
    }

    /// The baseline and this device's records after another look at the
    /// server, and what a person still has to answer.
    fn recover(&self, local: &Records) -> Result<(Records, Records, BTreeSet<String>)> {
        let mut base = Cow::Borrowed(&self.base);
        let mut local = Cow::Borrowed(local);
        let asked = self.verdict()?.replay(&self.server, &mut base, &mut local);
        Ok((base.into_owned(), local.into_owned(), asked))
    }
}

#[test]
fn a_confirmed_row_is_the_base_even_if_another_peer_changes_it_again() -> Result<()> {
    let key = format!("note/{}", day());
    let rows = |s: &str| Records::from([(key.clone(), Record::Note(s.into()))]);
    for ids in [false, true] {
        let mut device = Interrupted::new(ids, &Records::new());
        let mut local = rows("first");
        let id = device.send(&local, &local, &[])?;
        device.save(&local, id);
        local.insert(
            format!("note/{}", day().succ_opt().unwrap()),
            Record::Note("second".into()),
        );
        let id = device.send(&local, &local, &[])?;
        device.save(&local, id);
        let mut peer = local.clone();
        peer.extend(rows("peer"));
        device.save(&peer, history::new_id());
        let (base, here, asked) = device.recover(&local)?;
        assert!(asked.is_empty());
        let (merged, report) = merge(&base, &here, &peer, None)?;
        assert!(report.conflicts.is_empty());
        assert_eq!(merged, peer);
        local.extend(rows("independent edit"));
        let (base, here, _) = device.recover(&local)?;
        assert_eq!(
            merge(&base, &here, &peer, None)?.1.conflicts,
            std::slice::from_ref(&key)
        );
    }
    Ok(())
}

#[test]
fn an_upload_is_judged_by_the_servers_history() -> Result<()> {
    let key = format!("note/{}", day());
    let rows = |s: &str| Records::from([(key.clone(), Record::Note(s.into()))]);
    let (old, mine) = (rows("old"), rows("mine"));
    let start = |asked: &[String]| -> Result<(Interrupted, String)> {
        let mut device = Interrupted::new(true, &old);
        let id = device.send(&mine, &mine, asked)?;
        Ok((device, id))
    };
    let answered = [key.clone()];
    for asked in [&[][..], &answered] {
        // The server never moved, so the upload can still arrive.
        let (device, id) = start(asked)?;
        assert_eq!(
            device.recover(&mine)?,
            (old.clone(), mine.clone(), asked.iter().cloned().collect())
        );
        // Sent again as it was, it's the same upload.
        let mut again = Interrupted {
            note: device.note.clone(),
            ids: device.ids.clone(),
            ..Interrupted::new(true, &old)
        };
        assert_eq!(again.send(&mine, &mine, &[])?, id);
        assert_ne!(again.send(&rows("other"), &rows("other"), &[])?, id);
        // Whichever of the two arrives is the new baseline.
        again.save(&mine, id);
        assert_eq!(again.recover(&rows("other"))?.0, mine);
        // It arrived, and somebody put the old note back.
        let (mut device, id) = start(asked)?;
        device.save(&mine, id);
        device.save(&old, history::new_id());
        assert_eq!(
            device.recover(&mine)?,
            (mine.clone(), mine.clone(), BTreeSet::new())
        );
        // Another upload took its place. Only an answer needs another look.
        let (mut device, _) = start(asked)?;
        device.save(&rows("theirs"), history::new_id());
        assert_eq!(
            device.recover(&mine)?,
            (old.clone(), mine.clone(), asked.iter().cloned().collect())
        );
    }
    // What was taken back stays so when the upload arrives after all.
    let (mut device, id) = start(&[])?;
    device.note = device.verdict()?.completed()?;
    device.save(&mine, id);
    assert_eq!(device.recover(&old)?, (mine, old, BTreeSet::new()));
    Ok(())
}

/// Every upload arrives, and the device never hears of any. The note has each
/// change once, and it only keeps the last uploads apart.
#[test]
fn syncs_that_keep_failing_dont_fill_the_note() -> Result<()> {
    let rows = |days: std::ops::Range<u64>, text: &str| -> Records {
        days.map(|n| (format!("note/{}", day() + chrono::Days::new(n)), text))
            .map(|(key, text)| (key, Record::Note(text.into())))
            .collect()
    };
    let old = rows(0..200, "old");
    let mut device = Interrupted::new(true, &old);
    // Somebody else changed these, and this device doesn't show that yet.
    let theirs = rows(150..200, "theirs");
    let mut server = old.clone();
    server.extend(theirs.clone());
    device.save(&server, history::new_id());
    let mut local = old;
    local.extend(rows(0..50, "mine"));
    for n in 50..100 {
        local.extend(rows(n..n + 1, "mine"));
        let mut next = local.clone();
        next.extend(theirs.clone());
        let id = device.send(&local, &next, &[])?;
        device.save(&next, id);
        let note: serde_json::Value = serde_json::from_slice(device.note.as_deref().unwrap())?;
        let uploads = note["attempts"].as_array().unwrap();
        let count = |what: &str| -> usize {
            let all = uploads.iter().map(|u| u[what].as_object().unwrap().len());
            all.sum()
        };
        // What the first one said about theirs is still true.
        let mine = usize::try_from(n)? + 1;
        assert_eq!((count("sent"), count("had")), (mine + 50, 50));
        assert!(uploads.len() <= 9, "{} uploads", uploads.len());
        assert_eq!(
            device.recover(&local)?,
            (next.clone(), next, BTreeSet::new())
        );
    }
    Ok(())
}

#[test]
fn a_note_from_before_ids_still_recovers() -> Result<()> {
    use serde_json::json;
    let (note, water) = (format!("note/{}", day()), format!("water/{}", day()));
    let list = |amounts: &[u32]| -> Record {
        Record::Water(amounts.iter().map(|&ml| (ml, "12:00".into())).collect())
    };
    let mut device = Interrupted::new(false, &Records::new());
    device.note = Some(serde_json::to_vec(&json!({
        "parent": 1,
        "confirmed": {"sent": {&note: {"note": "sent earlier"}}, "water": {}},
        "sent": {&water: list(&[200, 100])}, "water": {&water: list(&[100])},
    }))?);
    let row = |record| (note.clone(), record);
    let earlier = row(Record::Note("sent earlier".into()));
    let mine = Records::from([earlier.clone(), (water.clone(), list(&[100, 400]))]);
    device.save(
        &Records::from([
            row(Record::Note("theirs".into())),
            (water.clone(), list(&[200, 100, 300])),
        ]),
        String::new(),
    );
    let (base, here, asked) = device.recover(&mine)?;
    assert!(asked.is_empty());
    assert_eq!(
        base,
        Records::from([earlier.clone(), (water.clone(), list(&[200, 100]))])
    );
    assert_eq!(
        here,
        Records::from([earlier, (water, list(&[200, 100, 400]))])
    );
    device.note = Some(b"{}".to_vec());
    assert!(device.verdict().is_err());
    Ok(())
}

#[test]
fn put_ack_works_without_a_saved_tag_and_ignores_legacy_headers() -> Result<()> {
    use serde_json::json;
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let token = "a".repeat(64);
    let client = network::Client::new(&format!("http://{}", listener.local_addr()?), &token)?;
    let header: &str = format!("200 OK\r\nETag: W/\"{}\"", "ab".repeat(32)).leak();
    for hint in [None, Some(json!("bogus")), Some(json!(7))] {
        let mut body = json!({"diary_id":state.diary_id, "revision":2});
        if let Some(hint) = hint {
            body["etag"] = hint;
        }
        let server = reply(&listener, vec![(header, body.to_string())])?;
        assert!(matches!(client.put(&state, None, false), Ok((2, None))));
        server.join().unwrap()?;
    }
    Ok(())
}

#[test]
fn an_upload_is_compressed_only_for_a_server_that_can_unpack_it() -> Result<()> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let token = "b".repeat(64);
    let client = network::Client::new(&format!("http://{}", listener.local_addr()?), &token)?;
    let note = "Oats and berries. ".repeat(500);
    for id in [None, Some(history::new_id())] {
        let gzip = id.is_some();
        let state = State {
            diary_id: uuid::Uuid::new_v4().to_string(),
            revision: 1,
            schema: SCHEMA,
            id: id.clone(),
            records: Records::from([(format!("note/{}", day()), Record::Note(note.clone()))]),
        };
        let body = serde_json::json!({"diary_id":state.diary_id, "revision":2});
        let server = reply(&listener, vec![("200 OK", body.to_string())])?;
        assert!(matches!(client.put(&state, None, gzip), Ok((2, None))));
        let request = server.join().unwrap()?.remove(0);
        assert_eq!(request.contains("content-encoding: gzip\n"), gzip);
        let sent: serde_json::Value = serde_json::from_str(request.lines().last().unwrap())?;
        let text = sent.to_string().len();
        assert_eq!(sent["next"].as_str(), id.as_deref());
        assert_eq!(sent["records"], serde_json::to_value(&state.records)?);
        let length = request
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .context("length")?
            .parse::<usize>()?;
        assert_eq!(length < text / 10, gzip, "{length} of {text} bytes");
    }
    Ok(())
}

#[test]
fn a_refused_compressed_upload_goes_out_again_as_it_is() -> Result<()> {
    use network::PutError;
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: Some(history::new_id()),
        records: Records::new(),
    };
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let token = "e".repeat(64);
    let client = network::Client::new(&format!("http://{}", listener.local_addr()?), &token)?;
    let ack = serde_json::json!({"diary_id": state.diary_id, "revision": 2}).to_string();
    let gzip = |request: &String| request.contains("content-encoding: gzip\n");
    for refusal in ["400 Bad Request", "415 Unsupported Media Type"] {
        let replies = vec![(refusal, String::new()), ("200 OK", ack.clone())];
        let server = reply(&listener, replies)?;
        assert!(matches!(client.put(&state, None, true), Ok((2, None))));
        let requests = server.join().unwrap()?;
        assert_eq!(requests.iter().map(gzip).collect::<Vec<_>>(), [true, false]);
        assert_eq!(requests[0].lines().last(), requests[1].lines().last());
    }
    // Only the second answer says what became of the upload.
    for (status, unknown) in [
        ("400 Bad Request", false),
        ("413 Content Too Large", false),
        ("415 Unsupported Media Type", false),
        ("502 Bad Gateway", true),
    ] {
        let first = ("415 Unsupported Media Type", String::new());
        let server = reply(&listener, vec![first, (status, String::new())])?;
        let answer = client.put(&state, None, true);
        server.join().unwrap()?;
        assert!(match answer {
            Err(PutError::Rejected(_)) => !unknown,
            Err(PutError::Unconfirmed(_)) => unknown,
            _ => false,
        });
    }
    // Any other answer of the server has nothing to do with the compression,
    // and one of a proxy says nothing about what the server did.
    for (status, unanswered) in [
        ("401 Unauthorized", false),
        ("409 Conflict", false),
        ("413 Content Too Large", false),
        ("500 Internal Server Error", true),
        ("502 Bad Gateway", true),
    ] {
        let server = reply(&listener, vec![(status, String::new())])?;
        let answer = client.put(&state, None, true);
        assert!(answer.is_err(), "{status}");
        assert_eq!(matches!(answer, Err(PutError::Unanswered(_))), unanswered);
        server.join().unwrap()?;
        listener.set_nonblocking(true)?;
        assert!(listener.accept().is_err(), "{status} was sent again");
        listener.set_nonblocking(false)?;
    }
    Ok(())
}

/// Something in between hangs up on a compressed upload before it is through,
/// so the server can't have it. It goes out again as it is.
#[test]
fn a_compressed_upload_that_was_cut_off_goes_out_again_as_it_is() -> Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    let url = format!("http://{address}");
    // More than fits into the buffers on the way, even when compressed.
    let mut seed = 1u64;
    let noise = (0..18 << 20).map(|_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        char::from(b'0' + (seed % 64) as u8)
    });
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: Some(history::new_id()),
        records: Records::from([(format!("note/{}", day()), Record::Note(noise.collect()))]),
    };
    let ack = serde_json::json!({"diary_id": state.diary_id, "revision": 2}).to_string();
    let server = std::thread::spawn(move || -> Result<Vec<bool>> {
        let mut packed = Vec::new();
        for last in [false, true] {
            let (mut stream, _) = listener.accept()?;
            let mut input = BufReader::new(&stream);
            let (mut length, mut gzip) = (0, false);
            for line in input.by_ref().lines() {
                let line = line?.to_ascii_lowercase();
                if line.is_empty() {
                    break;
                }
                gzip |= line == "content-encoding: gzip";
                if let Some(n) = line.strip_prefix("content-length:") {
                    length = n.trim().parse::<usize>()?;
                }
            }
            packed.push(gzip);
            if last {
                input.read_exact(&mut vec![0; length])?;
                let length = ack.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{ack}"
                )?;
            }
        }
        Ok(packed)
    });
    let result = network::Client::new(&url, &"f".repeat(64))?.put(&state, None, true);
    // Don't let the server wait for ever for one that isn't coming.
    drop(std::net::TcpStream::connect(address));
    assert!(matches!(result, Ok((2, None))));
    assert_eq!(server.join().unwrap()?, [true, false]);
    Ok(())
}

#[test]
fn a_compressed_download_has_to_be_whole_and_within_the_limit() -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: Records::from([(format!("note/{}", day()), Record::Note("Oats".into()))]),
    };
    let pack = |bytes: &[u8]| -> Result<Vec<u8>> {
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(bytes)?;
        Ok(packed.finish()?)
    };
    let mut json = serde_json::to_vec(&state)?;
    let good = pack(&json)?;
    let mut damaged = good.clone();
    damaged[good.len() - 6] ^= 1; // In the checksum
    json.resize((32 << 20) + 1, b' ');
    let oversized = pack(&json)?;
    assert!(oversized.len() < 1 << 20);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", listener.local_addr()?);
    for (name, body) in [
        ("whole", &good[..]),
        ("cut off", &good[..good.len() / 2]),
        ("without its end", &good[..good.len() - 1]),
        ("damaged", &damaged),
        ("oversized", &oversized),
    ] {
        let result = std::thread::scope(|scope| {
            scope.spawn(|| -> Result<()> {
                let (mut stream, _) = listener.accept()?;
                for line in BufReader::new(&stream).lines() {
                    if line?.is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )?;
                // The client may hang up before the end.
                let _ = stream.write_all(body);
                Ok(())
            });
            network::Client::new(&url, &"f".repeat(64))?.get(None)
        });
        assert_eq!(result.is_ok(), name == "whole", "{name}");
        if let Ok((got, _)) = result {
            assert_eq!(got.map(|new| new.0).as_ref(), Some(&state));
        }
    }
    Ok(())
}

#[test]
fn a_put_that_cannot_send_its_body_is_rejected_but_a_lost_reply_is_uncertain() -> Result<()> {
    use network::PutError;
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let token = "c".repeat(64);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", listener.local_addr()?);
    let client = network::Client::new(&url, &token)?;
    // A server or proxy sends these only without a complete, accepted body.
    for (status, hint) in [
        ("400 Bad Request", "Update the server"),
        ("408 Request Timeout", "too long"),
        ("413 Content Too Large", "size limit"),
    ] {
        let handle = reply(&listener, vec![(status, String::new())])?;
        let Err(PutError::Rejected(error)) = client.put(&state, None, false) else {
            panic!("{status} means that nothing was saved");
        };
        assert!(error.to_string().contains(hint), "{error}");
        handle.join().unwrap()?;
    }
    let handle = reply(&listener, vec![("502 Bad Gateway", String::new())])?;
    assert!(matches!(
        client.put(&state, None, false),
        Err(PutError::Unconfirmed(_))
    ));
    handle.join().unwrap()?;
    // Nothing listens on port 1. A port closed here could stay open for a
    // moment in a program that another test is starting.
    let client = network::Client::new("http://127.0.0.1:1", &token)?;
    assert!(matches!(
        client.put(&state, None, false),
        Err(PutError::Rejected(_))
    ));
    Ok(())
}

#[test]
fn large_uploads_can_take_longer_than_the_connection_deadline() -> Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", listener.local_addr()?);
    let token = "d".repeat(64);
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: Records::from([(format!("note/{}", day()), Record::Note("x".repeat(5 << 20)))]),
    };
    let ack = serde_json::json!({"diary_id": state.diary_id, "revision": 2}).to_string();
    let bytes = serde_json::to_vec(&state)?.len();
    let handle = std::thread::spawn(move || -> Result<()> {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
        let mut input = BufReader::new(&stream);
        let mut length = None;
        for line in input.by_ref().lines() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = Some(n.trim().parse::<usize>()?);
            }
        }
        assert_eq!(length, Some(bytes));
        let mut buffer = vec![0; 256 * 1024];
        let mut left = bytes;
        while left > 0 {
            let n = left.min(buffer.len());
            input.read_exact(&mut buffer[..n])?;
            left -= n;
            if left > 0 {
                std::thread::sleep(std::time::Duration::from_millis(800));
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{ack}",
            ack.len()
        )?;
        Ok(())
    });
    let result = network::Client::new(&url, &token)?.put(&state, None, false);
    handle.join().unwrap()?;
    assert!(matches!(result, Ok((2, None))));
    Ok(())
}

#[test]
fn a_slow_download_can_take_longer_than_the_connection_deadline() -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", listener.local_addr()?);
    let state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: Records::from([(format!("note/{}", day()), Record::Note("x".repeat(4000)))]),
    };
    let body = serde_json::to_string(&state)?;
    let handle = std::thread::spawn(move || -> Result<()> {
        let (mut stream, _) = listener.accept()?;
        for line in BufReader::new(&stream).lines() {
            if line?.is_empty() {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )?;
        for part in body.as_bytes().chunks(body.len().div_ceil(9)) {
            std::thread::sleep(std::time::Duration::from_secs(2));
            stream.write_all(part)?;
        }
        Ok(())
    });
    let result = network::Client::new(&url, &"d".repeat(64))?.get(None);
    handle.join().unwrap()?;
    assert_eq!(result?.0.map(|new| new.0), Some(state));
    Ok(())
}

#[test]
fn interrupted_field_merges_keep_both_edits_and_replay_only_later_changes() -> Result<()> {
    let db = database()?;
    sample(&db)?;
    let original = store::read(&db.conn)?;
    let key = original.keys().find(|k| k.starts_with("entry/")).unwrap();
    let mut local = original.clone();
    let mut theirs = original.clone();
    if let Some(Record::Entry(e)) = local.get_mut(key) {
        e.item.meal = "Dinner".into();
    }
    if let Some(Record::Entry(e)) = theirs.get_mut(key) {
        e.item.quantity = 2.0;
        e.item.grams = 72.5;
    }
    let (merged, first) = merge(&original, &local, &theirs, None)?;
    assert_eq!(first.auto_merged, 1);
    for ids in [false, true] {
        let mut device = Interrupted::new(ids, &original);
        device.save(&theirs, history::new_id());
        let id = device.send(&local, &merged, &[])?;
        device.save(&merged, id);
        let (base, here, asked) = device.recover(&local)?;
        assert!(asked.is_empty());
        assert_eq!(here, merged);
        assert_eq!(base, merged);

        let mut edited = local.clone();
        if let Some(Record::Entry(e)) = edited.get_mut(key) {
            e.item.meal = "Snacks".into();
        }
        let (_, later, asked) = device.recover(&edited)?;
        assert!(asked.is_empty());
        assert!(matches!(later.get(key), Some(Record::Entry(e))
            if e.item.meal == "Snacks" && e.item.grams == 72.5 && e.item.quantity == 2.0));
        if let Some(Record::Entry(e)) = edited.get_mut(key) {
            e.item.grams = 48.0;
        }
        assert!(device.recover(&edited)?.2.contains(key));
        edited.remove(key);
        assert!(device.recover(&edited)?.2.contains(key));

        // An unrelated second upload can also lose its reply. The original
        // local input must follow the confirmed row until the first local commit.
        let mut second = merged.clone();
        second.insert(format!("note/{}", day()), Record::Note("changed".into()));
        let id = device.send(&local, &second, &[])?;
        device.save(&second, id);
        let (_, again, asked) = device.recover(&local)?;
        assert!(asked.is_empty());
        assert_eq!(again.get(key), merged.get(key));
    }
    Ok(())
}

#[test]
fn a_restart_after_a_lost_merge_reply_downloads_instead_of_reverting_the_peer() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().to_path_buf();
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let token = "b".repeat(64);
    let pairing = uuid::Uuid::new_v4().to_string();
    let db = Database::open(Some(&dir))?;
    store::initialize(&db.conn)?;
    let activity = db.add_activity(day(), "Walk", 42, true)?;
    let mut state = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 1,
        schema: SCHEMA,
        id: None,
        records: store::read(&db.conn)?,
    };
    let before = ("200 OK", serde_json::to_string(&state)?);
    let handle = reply(&server, vec![before.clone(), before])?;
    let preview = exchange(&db, &url, &token, &pairing, false, None, None)?;
    exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&preview.preview_id),
    )?;
    handle.join().unwrap()?;
    db.set_activity_included(activity, false)?;
    for record in state.records.values_mut() {
        if let Record::Activity(a) = record {
            a.kcal = 75;
        }
    }
    state.revision += 1;
    let handle = reply(
        &server,
        vec![
            ("200 OK", serde_json::to_string(&state)?),
            ("200 OK", String::new()),
        ],
    )?;
    assert!(exchange(&db, &url, &token, &pairing, true, None, None).is_err());
    handle.join().unwrap()?;
    drop(db);
    for record in state.records.values_mut() {
        if let Record::Activity(a) = record {
            a.included = false;
        }
    }
    state.revision += 1;
    let db = Database::open(Some(&dir))?;
    let result = ("200 OK", serde_json::to_string(&state)?);
    let handle = reply(&server, vec![result.clone(), result])?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert_eq!((check.uploaded, check.downloaded), (0, 1));
    assert!(check.conflicts.is_empty());
    assert!(exchange(&db, &url, &token, &pairing, true, None, None)?.applied);
    handle.join().unwrap()?;
    assert_eq!(store::read(&db.conn)?, state.records);
    Ok(())
}

#[test]
fn a_lost_combined_water_reply_does_not_double_count_later_pours() -> Result<()> {
    let key = format!("water/{}", day());
    let list =
        |amounts: &[u32]| Record::Water(amounts.iter().map(|&ml| (ml, "12:00".into())).collect());
    let rows = |amounts: &[u32]| Records::from([(key.clone(), list(amounts))]);
    for ids in [false, true] {
        let mut device = Interrupted::new(ids, &Records::new());
        device.save(&rows(&[200]), history::new_id());
        let id = device.send(&rows(&[100]), &rows(&[200, 100]), &[])?;
        device.save(&rows(&[200, 100]), id);
        device.save(&rows(&[200, 100, 300]), history::new_id());
        let (base, local, disputed) = device.recover(&rows(&[100, 400]))?;
        assert!(disputed.is_empty());
        assert_eq!(base, rows(&[200, 100]));
        assert_eq!(local, rows(&[200, 100, 400]));
        // A second write can fail after the first was accepted, but before
        // this client had a chance to commit either result locally.
        let mut second = device.server.clone();
        second.insert(format!("note/{}", day()), Record::Note("updated".into()));
        let id = device.send(&rows(&[100]), &second, &[])?;
        for delivered in [false, true] {
            if delivered {
                device.save(&second, id.clone());
            }
            let (base, later, unresolved) = device.recover(&rows(&[100, 400]))?;
            assert!(unresolved.is_empty());
            let (merged, report) = merge(&base, &later, &device.server, None)?;
            assert!(report.conflicts.is_empty());
            assert_eq!(merged.get(&key), Some(&list(&[200, 100, 300, 400])));
        }
        assert!(device.recover(&rows(&[50]))?.2.contains(&key));
    }
    Ok(())
}

#[test]
fn conditional_downloads_use_only_the_exact_paired_baseline() -> Result<()> {
    let db = database()?;
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let pairing = uuid::Uuid::new_v4().to_string();
    let token = "f".repeat(64);
    let initial = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 4,
        schema: SCHEMA,
        id: None,
        records: store::read(&db.conn)?,
    };
    let tag = "W/\"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"";
    let full: &str = ("200 OK\r\nETag: ".to_owned() + tag).leak();
    let hit: &str = ("304 Not Modified\r\nETag: ".to_owned() + tag).leak();
    let state = serde_json::to_string(&initial)?;
    let handle = reply(
        &server,
        vec![
            (full, state.clone()),
            (full, state),
            (hit, String::new()),
            (hit, String::new()),
        ],
    )?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id),
    )?;
    assert_eq!(store::cached(&db.conn, &pairing)?.unwrap().0, tag);
    assert!(exchange(&db, &url, &token, &pairing, true, None, None)?.applied);
    assert!(exchange(&db, &url, &token, "unpaired", false, None, None).is_err());
    handle.join().unwrap()?;
    Ok(())
}

#[test]
fn a_restored_backup_previews_server_deletions_separately() -> Result<()> {
    let db = database()?;
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let pairing = uuid::Uuid::new_v4().to_string();
    let token = "c".repeat(64);
    let mut remote = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 4,
        schema: SCHEMA,
        id: None,
        records: store::read(&db.conn)?,
    };
    for i in 0..5 {
        db.save_note(day() + chrono::Duration::days(i), "example")?;
    }
    let old = std::mem::replace(&mut remote.records, store::read(&db.conn)?);
    db.conn.execute(
        "INSERT INTO sync_diaries VALUES (?1,?2)",
        params![remote.diary_id, serde_json::to_vec(&remote)?],
    )?;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("restored");
    db.backup(&path)?;
    let restored = Database::open(Some(&path))?;
    remote.revision += 1;
    remote.records = old;
    let handle = reply(&server, vec![("200 OK", serde_json::to_string(&remote)?)])?;
    let result = exchange(&restored, &url, &token, &pairing, false, None, None)?;
    handle.join().unwrap()?;
    assert_eq!((result.removed_local, result.removed_remote), (5, 0));
    restored.conn.execute(
        "INSERT INTO sync_pairings(id,diary_id) VALUES (?1,?2)",
        params![pairing, remote.diary_id],
    )?;
    let handle = reply(&server, vec![("200 OK", serde_json::to_string(&remote)?)])?;
    let pending = exchange(&restored, &url, &token, &pairing, true, None, None)?;
    handle.join().unwrap()?;
    assert!(!pending.applied);
    assert_eq!(pending.removed_local, 5);
    assert_eq!(restored.get_note(day()).as_deref(), Some("example"));
    Ok(())
}

#[test]
fn weighed_csv_import_syncs_a_multi_year_diary_without_per_portion_catalog_copies() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    use std::fmt::Write;

    let mut buf = String::from("date,entry_id,meal,food,grams,kcal,protein_g\n");
    for i in 0..1825 {
        let date = day() + chrono::Duration::days(i);
        for meal in ["Breakfast", "Lunch", "Dinner", "Snacks"] {
            writeln!(buf, "{date},{i}-{meal}-a,{meal},Fruit,100,58,1")?;
            writeln!(buf, "{date},{i}-{meal}-b,{meal},Oats,50,193,8")?;
            writeln!(buf, "{date},{i}-{meal}-c,{meal},Oats,75,289.5,12")?;
        }
    }
    let src = ImportSource::Csv;
    let parsed = parse_import(src, [("foods.csv".into(), buf)].into());
    let mut first = database()?;
    let imported = run_import(&mut first, src, ImportMode::Skip, &parsed, false)?;
    assert_eq!(imported.counts.custom_foods, 2);
    assert_eq!(imported.counts.diary_entries, 21900);
    let records = store::read(&first.conn)?;
    let bytes = serde_json::to_vec(&records)?;
    eprintln!("21,900 weighed entries serialized in {} bytes", bytes.len());
    assert!(bytes.len() < 32 * 1024 * 1024);
    let received: Records = serde_json::from_slice(&bytes)?;
    records::validate(&received)?;
    let mut second = database()?;
    store::apply(&second.conn, &Records::new(), &received)?;
    let entries = second.get_diary_entries(day())?;
    assert_eq!(entries.len(), 12);
    for (grams, calories) in [(50.0, 193.0), (75.0, 289.5)] {
        let matched = entries
            .iter()
            .filter(|e| e.gram_weight == grams && e.calories == Some(calories))
            .count();
        assert_eq!(matched, 4);
    }
    let again = run_import(&mut second, src, ImportMode::Skip, &parsed, false)?;
    assert_eq!(again.counts.diary_entries, 0);
    assert_eq!(again.counts.custom_foods, 0);
    assert_eq!(again.differing_skipped, 0);
    let fix =
        "date,entry_id,meal,food,grams,kcal,protein_g\n2040-03-07,0-Lunch-b,Lunch,Oats,75,289.5,12";
    let changed = parse_import(src, [("foods.csv".into(), fix.into())].into());
    for db in [&mut first, &mut second] {
        let result = run_import(db, src, ImportMode::Skip, &changed, true)?;
        assert_eq!(result.counts.diary_entries, 0);
        assert_eq!(result.differing_skipped, 1);
    }
    Ok(())
}

#[test]
fn two_computers_importing_one_export_before_pairing_hold_identical_records() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    let foods = "date,entry_id,meal,food,grams,kcal\n\
                 2026-03-07,b,Lunch,Oats,35,135.345\n\
                 2026-03-07,a,Lunch,Oats,83,320.961\n";
    let walks = "date,entry_id,activity,burned_kcal,duration_min\n\
                 2026-03-07,b,Walk,92,25\n\
                 2026-03-07,a,Run,210,20\n";
    let servings = "Day,Food Name,Amount,Energy (kcal),Group\n\
                    2026-03-07,Bread,30 g,70,Breakfast\n\
                    2026-03-07,Bread,30 g,70,Breakfast\n";
    for (src, files) in [
        (
            ImportSource::Csv,
            vec![("foods.csv", foods), ("walks.csv", walks)],
        ),
        (ImportSource::Cronometer, vec![("servings.csv", servings)]),
    ] {
        let files = files
            .into_iter()
            .map(|(name, csv)| (name.to_owned(), csv.to_owned()))
            .collect();
        let parsed = parse_import(src, files);
        let mut copies = Vec::new();
        for _ in 0..2 {
            let mut db = database()?;
            let counts = run_import(&mut db, src, ImportMode::Skip, &parsed, false)?.counts;
            assert_eq!((counts.custom_foods, counts.diary_entries), (1, 2));
            copies.push(store::read(&db.conn)?);
            // Nothing in a record may depend on when the import ran.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(copies[0], copies[1]);
    }
    Ok(())
}

/// Version 0.6.1 gave imported rows the time of the import, and it didn't read
/// the minutes of an activity.
fn imported(before: Option<&str>) -> Result<Records> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    let foods = "date,entry_id,meal,food,grams,kcal\n\
                 2026-03-07,b,Lunch,Oats,35,135.345\n\
                 2026-03-07,a,Lunch,Oats,83,320.961\n";
    let walks = "date,entry_id,activity,burned_kcal,duration_min\n\
                 2026-03-07,b,Walk,92,25\n\
                 2026-03-07,a,Run,210,20\n";
    let files = [("foods.csv", foods), ("walks.csv", walks)];
    let files = files.map(|(name, csv)| (name.to_owned(), csv.to_owned()));
    let parsed = parse_import(ImportSource::Csv, files.into());
    let mut db = database()?;
    run_import(&mut db, ImportSource::Csv, ImportMode::Skip, &parsed, false)?;
    if let Some(time) = before {
        for table in ["foods", "diary_entries", "activity_entries"] {
            let old = format!("UPDATE {table} SET created_at=?1 WHERE import_batch_id IS NOT NULL");
            assert!(db.conn.execute(&old, [time])? > 0);
        }
        db.conn
            .execute("UPDATE activity_entries SET duration_minutes=NULL", [])?;
    }
    let mut rows = store::read(&db.conn)?;
    rows.retain(|key, _| !key.starts_with("layout/"));
    Ok(rows)
}

#[test]
fn an_export_that_an_older_version_imported_too_asks_nothing() -> Result<()> {
    use serde_json::json;
    let none = Records::new();
    let (early, late) = ("2026-12-01T10:00:00.000Z", "2026-12-24T10:00:00.000Z");
    let new = imported(None)?;
    let first = imported(Some(early))?;
    let second = imported(Some(late))?;
    assert_eq!(new.len(), 5);
    for (a, b) in [(&new, &first), (&new, &second), (&first, &second)] {
        assert!(a.keys().eq(b.keys()) && a.iter().all(|(key, row)| b[key] != *row));
    }
    // The earliest time stays, which is the day of the meal if one computer
    // knew it. So do the minutes.
    assert_eq!(settled(&none, &first, &second)?, first);
    let mut both = new.clone();
    for row in both.values_mut() {
        if let Record::Food(food) = row {
            food.created_at = Some(early.into());
        }
    }
    assert_eq!(settled(&none, &new, &first)?, both);
    for (a, b, c) in [
        (&new, &first, &second),
        (&second, &new, &first),
        (&first, &second, &new),
    ] {
        assert_eq!(settled(&none, &settled(&none, a, b)?, c)?, both);
    }
    let (_, report) = merge(&none, &new, &first, None)?;
    // Nobody changed these rows, so they aren't combined changes.
    assert_eq!(report.auto_merged, 0);

    // A third computer has the later time, and a correction of its own.
    let mut corrected = second.clone();
    let mut expected = both.clone();
    for (key, row) in &mut corrected {
        match (row, expected.get_mut(key)) {
            (Record::Entry(here), Some(Record::Entry(all))) => {
                (here.item.grams, all.item.grams) = (50.0, 50.0);
            }
            (Record::Activity(here), Some(Record::Activity(all))) => {
                (here.included, all.included) = (false, false);
            }
            _ => {}
        }
    }
    assert_eq!(settled(&second, &corrected, &both)?, expected);

    // Any other difference is a question, and only about that row.
    for (field, value) in [
        ("/entry/item/grams", json!(36.0)),
        ("/entry/item/meal", json!("Dinner")),
        ("/entry/item/order", json!(9)),
        ("/entry/date", json!("2026-03-08")),
        ("/activity/kcal", json!(1)),
        ("/activity/included", json!(false)),
        ("/activity/duration_minutes", json!(24)),
        ("/food/retired", json!(true)),
        ("/food/brand", json!("Own")),
        ("/food/nutrients/0/3", json!(1.0)),
    ] {
        let mut rows = serde_json::to_value(&first)?;
        let (key, row) = rows
            .as_object_mut()
            .unwrap()
            .iter_mut()
            .find(|(_, row)| row.pointer(field).is_some())
            .unwrap();
        *row.pointer_mut(field).unwrap() = value;
        let key = key.clone();
        let changed = serde_json::from_value(rows)?;
        for (a, b) in [(&new, &changed), (&changed, &new)] {
            let asked = merge(&none, a, b, None)?.1.conflicts;
            assert_eq!(asked, std::slice::from_ref(&key), "{field}");
        }
    }
    Ok(())
}

#[test]
fn repeated_import_skips_synced_rows_and_respects_intentional_appends() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource, ParsedActivity};
    let input = "Day,Food Name,Amount,Energy (kcal),Vitamin C (mg),Group\n\
                 2040-03-07,Bread,30 g,70,2,Breakfast\n\
                 2040-03-07,Bread,30 g,70,2,Breakfast\n";
    let src = ImportSource::Cronometer;
    let mut parsed = parse_import(
        src,
        [("Cronometer_Food_Recipe_Export.csv".into(), input.into())].into(),
    );
    parsed.activity_entries.push(ParsedActivity {
        external_id: "1".into(),
        date: day().to_string(),
        name: "Walk".into(),
        kcal: 110,
        duration_min: None,
        logged_at: None,
    });
    let mut first = database()?;
    let mut second = database()?;
    let mut third = database()?;
    for db in [&mut first, &mut third] {
        let result = run_import(db, src, ImportMode::Skip, &parsed, false)?;
        assert_eq!(result.counts.diary_entries, 2);
    }
    let before = store::read(&first.conn)?;
    // Rows dated ahead carry the time of their own import. Even before
    // pairing, both identify the same rows, including intentional repeats.
    assert!(before.keys().eq(store::read(&third.conn)?.keys()));
    store::apply(&second.conn, &Records::new(), &before)?;
    for preview in [true, false] {
        let counts = run_import(&mut second, src, ImportMode::Skip, &parsed, preview)?.counts;
        assert_eq!(counts.diary_entries, 0);
        assert_eq!(counts.custom_foods, 0);
        assert_eq!(counts.activity_entries, 0);
        assert_eq!(before, store::read(&second.conn)?);
    }
    let more = input.replace("2040-03-07", "2040-03-08");
    let later = parse_import(
        src,
        [("Cronometer_Food_Recipe_Export.csv".into(), more)].into(),
    );
    for expected in [2, 0] {
        let result = run_import(&mut second, src, ImportMode::Skip, &later, false)?;
        assert_eq!(result.counts.diary_entries, expected);
        assert_eq!(result.counts.custom_foods, 0);
        assert_eq!(result.differing_skipped, 0);
    }
    second.delete_diary_entry(second.get_diary_entries(day())?[0].id)?;
    let activity = second
        .conn
        .query_row("SELECT id FROM activity_entries", [], |row| row.get(0))?;
    second.delete_activity(activity)?;
    let skipped = run_import(&mut second, src, ImportMode::Skip, &parsed, false)?.counts;
    assert_eq!((skipped.diary_entries, skipped.activity_entries), (0, 0));
    assert_eq!(second.get_diary_entries(day())?.len(), 1);
    let counts = run_import(&mut second, src, ImportMode::Append, &parsed, false)?.counts;
    assert_eq!(counts.diary_entries, 2);
    assert_eq!(counts.activity_entries, 1);
    assert_eq!(counts.custom_foods, 0);
    // An upgrade must assign the same stable IDs to a pre-sync import
    // that has no identity table or triggers yet.
    third.conn.execute_batch(
        "DROP TRIGGER diary_entries_sync_identity;
         DROP TRIGGER activity_entries_sync_identity;
         DROP TRIGGER foods_sync_identity;
         DELETE FROM sync_entities WHERE kind IN ('entry','activity','food');",
    )?;
    let rebuilt = tempfile::tempdir()?;
    let folder = rebuilt.path().join("upgraded");
    third.backup(&folder)?;
    assert!(before.keys().eq(store::read(&third.conn)?.keys()));
    Ok(())
}

/// Import history stays on the computer that imported. The other one gets the
/// rows alone, and must not add them again.
#[test]
fn an_import_never_doubles_the_rows_another_computer_imported() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    use ImportMode::{Append, Replace, Skip};
    let foods = (
        "servings.csv",
        "Day,Food Name,Amount,Energy (kcal),Group\n\
         2026-03-07,Bread,30 g,70,Breakfast\n\
         2026-03-07,Bread,30 g,70,Breakfast\n\
         2026-03-08,Milk,1 glass,120,Lunch\n",
    );
    let walks = (
        "exercises.csv",
        "Day,Exercise,Minutes,Calories Burned\n2026-03-08,Walk,30,-120\n",
    );
    let timed = (
        "food.csv",
        "date,recordedAt,id,name,source,amount,unit,calories,proteinG\n\
         2026-03-07,2026-03-07T08:30:00Z,a,Bread,manual,30,g,70,2\n",
    );
    let (cronometer, open) = (ImportSource::Cronometer, ImportSource::OpenCalory);
    for (src, files, entries) in [
        (cronometer, vec![foods, walks], 3),
        (cronometer, vec![walks], 0),
        (open, vec![timed], 1),
    ] {
        let files = files.into_iter().map(|(n, c)| (n.to_owned(), c.to_owned()));
        let parsed = parse_import(src, files.collect());
        assert_eq!(parsed.diary_entries.len(), entries, "{:?}", parsed.errors);
        for (first, second) in [
            (Skip, Skip),
            (Skip, Replace),
            (Replace, Skip),
            (Replace, Replace),
            (Append, Skip),
        ] {
            let case = format!("{src:?}: {first:?}, then {second:?} on the other computer");
            let (mut a, mut b) = (database()?, database()?);
            run_import(&mut a, src, first, &parsed, false)?;
            let imported = store::read(&a.conn)?;
            store::apply(&b.conn, &Records::new(), &imported)?;
            for preview in [true, false] {
                let again = run_import(&mut b, src, second, &parsed, preview);
                if (first, second) == (Skip, Skip) {
                    let counts = again?.counts;
                    assert_eq!((counts.diary_entries, counts.activity_entries), (0, 0));
                } else {
                    let error = again.err().map(|e| e.to_string()).unwrap_or_default();
                    assert!(error.contains("on that computer"), "{case}: {error}");
                }
                assert_eq!(store::read(&b.conn)?, imported, "{case}");
            }
            // The computer that has the import can still replace it.
            if first != Append {
                let replaced = run_import(&mut a, src, Replace, &parsed, false)?;
                assert_eq!(replaced.counts.diary_entries, entries, "{case}");
                assert_eq!(store::read(&a.conn)?.len(), imported.len(), "{case}");
            }
        }
    }
    Ok(())
}

/// A weight read in the wrong unit is corrected where it was imported, and the
/// other computer says so instead of keeping it without a word.
#[test]
fn a_corrected_weight_unit_reaches_the_other_computer() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode::Skip};
    use crate::import_csv::{parse_import, ImportSource};
    let src = ImportSource::Loseit;
    let file = "Date,Weight\n03/07/2026,75.2\n03/08/2026,75\n";
    let pounds = parse_import(src, [("weights.csv".into(), file.into())].into());
    let mut kilograms = pounds.clone();
    kilograms.read_weights(true);
    let (mut a, mut b) = (database()?, database()?);
    let days = ["2026-03-07", "2026-03-08"];
    let weights = |db: &Database| days.map(|day| db.get_weight(day.parse().unwrap()));

    run_import(&mut a, src, Skip, &pounds, false)?;
    let wrong = store::read(&a.conn)?;
    store::apply(&b.conn, &Records::new(), &wrong)?;
    let result = run_import(&mut b, src, Skip, &pounds, false)?;
    assert_eq!((result.differing_skipped, result.synced), (0, false));
    let result = run_import(&mut b, src, Skip, &kilograms, false)?;
    assert_eq!((result.differing_skipped, result.synced), (2, true));
    assert_eq!(weights(&b), [Some(34.11), Some(34.02)]);

    let result = run_import(&mut a, src, Skip, &kilograms, false)?;
    assert_eq!((result.counts.weight_log, result.differing_skipped), (2, 0));
    store::apply(&b.conn, &wrong, &store::read(&a.conn)?)?;
    assert_eq!(weights(&b), [Some(75.2), Some(75.0)]);
    Ok(())
}

/// Only rows that would double stop an import. A later export, and food logged
/// by hand from an imported one, don't.
#[test]
fn a_later_export_still_imports_on_the_other_computer() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    let src = ImportSource::Cronometer;
    let export = |rows: &str| {
        let csv = format!("Day,Food Name,Amount,Energy (kcal),Group\n{rows}");
        parse_import(src, [("servings.csv".to_owned(), csv)].into())
    };
    let first = "2026-03-07,Bread,30 g,70,Breakfast\n";
    let (mut a, mut b) = (database()?, database()?);
    run_import(&mut a, src, ImportMode::Skip, &export(first), false)?;
    let bread = a.search_foods("Bread", 1)[0].0;
    let day = "2026-03-07".parse()?;
    a.add_diary_entry(day, "Dinner", bread, 1.0, None, 100.0)?;
    let imported = store::read(&a.conn)?;
    store::apply(&b.conn, &Records::new(), &imported)?;

    let later = export(&format!(
        "{first}{first}2026-03-07,Bread,30 g,70,Lunch\n2026-03-09,Bread,30 g,70,Lunch\n"
    ));
    let result = run_import(&mut b, src, ImportMode::Skip, &later, false)?;
    assert_eq!(result.counts.diary_entries, 3);
    assert_eq!(b.get_diary_entries(day)?.len(), 4);

    // What came by sync can't be replaced here, so nothing may suggest it.
    let again = |db: &mut Database| run_import(db, src, ImportMode::Skip, &export(first), true);
    assert!(!again(&mut a)?.synced);
    assert!(again(&mut b)?.synced);
    Ok(())
}

/// Nutriterm 0.6.1 stamped a whole import with the moment it ran.
#[test]
fn rows_an_older_nutriterm_imported_dont_double_on_the_other_computer() -> Result<()> {
    use crate::import_csv::persist::{run_import, ImportMode};
    use crate::import_csv::{parse_import, ImportSource};
    let src = ImportSource::Loseit;
    let csv = "Date,Name,Meal,Quantity,Units,Calories\n\
               03/07/2026,Bread,Breakfast,2,Slices,160\n\
               03/07/2026,Bread,Breakfast,2,Slices,160\n";
    let parsed = parse_import(src, [("food-logs.csv".into(), csv.into())].into());
    let more = format!("{csv}03/08/2026,Bread,Lunch,2,Slices,160\n");
    let more = parse_import(src, [("food-logs.csv".into(), more)].into());
    for mode in [ImportMode::Skip, ImportMode::Replace] {
        let mut old = database()?;
        run_import(&mut old, src, mode, &parsed, false)?;
        old.conn.execute_batch(
            "UPDATE diary_entries SET created_at='2026-04-01T10:11:12.345Z';
             DROP TRIGGER diary_entries_sync_identity;
             DROP TRIGGER activity_entries_sync_identity;
             DROP TRIGGER foods_sync_identity;
             DELETE FROM sync_entities WHERE kind IN ('entry','activity','food');",
        )?;
        let dir = tempfile::tempdir()?;
        let copy = dir.path().join("upgraded");
        old.backup(&copy)?;
        let upgraded = Database::open(Some(&copy))?;
        let imported = store::read(&upgraded.conn)?;
        let mut other = database()?;
        store::apply(&other.conn, &Records::new(), &imported)?;
        let again = run_import(&mut other, src, ImportMode::Skip, &more, false);
        if mode == ImportMode::Skip {
            assert_eq!(again?.counts.diary_entries, 1);
        } else {
            let error = again.err().map(|e| e.to_string()).unwrap_or_default();
            assert!(error.contains("on that computer"), "{error}");
            assert_eq!(store::read(&other.conn)?, imported);
        }
    }
    Ok(())
}

#[test]
fn edits_after_a_lost_reply_survive_a_restart() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().to_path_buf();
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let token = "b".repeat(64);
    let pairing = uuid::Uuid::new_v4().to_string();
    let db = Database::open(Some(&dir))?;
    store::initialize(&db.conn)?;
    let walk = db.add_activity(day(), "Test", 42, true)?;
    db.save_note(day(), "initial")?;
    let mut remote = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 0,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let before = ("200 OK", serde_json::to_string(&remote)?);
    remote.revision = 1;
    remote.records = store::read(&db.conn)?;
    let after = ("200 OK", serde_json::to_string(&remote)?);
    let ack = serde_json::json!({"diary_id": remote.diary_id, "revision": 2});
    let handle = reply(
        &server,
        vec![
            before.clone(),
            before,
            ("200 OK", "".into()),
            after.clone(),
            after,
            ("200 OK", ack.to_string()),
        ],
    )?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert!(exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id)
    )
    .is_err());
    drop(db);
    let db = Database::open(Some(&dir))?;
    db.delete_activity(walk)?;
    db.save_note(day(), "edited")?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert!(check.conflicts.is_empty());
    assert_eq!((check.uploaded, check.downloaded), (2, 0));
    let result = exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id),
    )?;
    assert!(result.applied);
    handle.join().unwrap()?;
    assert_eq!(db.get_note(day()).as_deref(), Some("edited"));
    let tx = db.conn.unchecked_transaction()?;
    assert!(pending::read(&tx, &remote.diary_id)?.is_none());
    assert_eq!(
        baseline(&tx, &remote.diary_id)?.unwrap().records,
        store::read(&tx)?
    );
    Ok(())
}

#[test]
fn an_unacknowledged_upload_is_not_replayed() -> Result<()> {
    let server = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}", server.local_addr()?);
    let token = "b".repeat(64);
    let pairing = uuid::Uuid::new_v4().to_string();
    let db = database()?;
    db.add_activity(day(), "Test", 42, true)?;
    let mut remote = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: 0,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let before = ("200 OK", serde_json::to_string(&remote)?);
    remote.revision = 1;
    remote.records = store::read(&db.conn)?;
    let after = ("200 OK", serde_json::to_string(&remote)?);
    let handle = reply(
        &server,
        vec![
            before.clone(),
            before,
            ("200 OK", "".into()),
            after.clone(),
            after.clone(),
            after,
        ],
    )?;
    let check = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert!(exchange(
        &db,
        &url,
        &token,
        &pairing,
        true,
        None,
        Some(&check.preview_id)
    )
    .is_err());
    let retry = exchange(&db, &url, &token, &pairing, false, None, None)?;
    assert_eq!((retry.uploaded, retry.downloaded), (0, 0));
    assert!(
        exchange(
            &db,
            &url,
            &token,
            &pairing,
            true,
            None,
            Some(&retry.preview_id)
        )?
        .applied
    );
    assert!(exchange(&db, &url, &token, &pairing, true, None, None)?.applied);
    handle.join().unwrap()?;
    assert_eq!(store::read(&db.conn)?, remote.records);

    // Even a still-authorized device must reject a recovered server that
    // has since advanced beyond its last acknowledged revision.
    let replacement = State {
        diary_id: uuid::Uuid::new_v4().to_string(),
        revision: remote.revision + 1,
        schema: SCHEMA,
        id: None,
        records: Records::new(),
    };
    let handle = reply(
        &server,
        vec![("200 OK", serde_json::to_string(&replacement)?)],
    )?;
    let error = exchange(&db, &url, &token, &pairing, true, None, None).unwrap_err();
    assert!(error.to_string().contains("replaced or restored"));
    handle.join().unwrap()?;
    assert_eq!(store::read(&db.conn)?, remote.records);
    Ok(())
}
