use super::*;
use rusqlite::Connection;
use std::fs;

fn incoming() -> Result<ParsedImport> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("Nutrition-Summary.csv"),
        "Date,Meal,Calories,Protein (g)\n2026-10-01,Lunch,340,25\n2026-10-02,Dinner,580,45\n",
    )?;
    parse_folder(root.path(), &json!("auto"))
}

#[test]
fn mapped_diary_previews_with_the_same_labels_and_warnings_as_the_commit() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("columns.csv"),
        "column,field\nLogged,date\nItem,food\nEnergy,kcal\n",
    )?;
    fs::write(
        root.path().join("entries.csv"),
        "Logged,Item,Energy,Unused\n2026-04-01,Pita,85,4\n",
    )?;
    let mut db = Database::open_in_memory()?;
    let parsed = parse_folder(root.path(), &json!("auto"))?;
    let mode = ImportMode::Skip;
    let preview = apply_import(&mut db, &parsed, mode, true)?;
    assert_eq!(preview["source"], "csv");
    assert_eq!(preview["counts"]["diary_entries"], 1);
    assert_eq!(preview["ignored"], json!(["Unused"]));
    assert_eq!(preview["warnings"], 1);
    assert!(db.all_diary_entries()?.is_empty());
    let explicit = parse_folder(root.path(), &json!("csv"))?;
    assert_eq!(apply_import(&mut db, &explicit, mode, false)?, preview);
    let rows = db.all_diary_entries()?;
    assert_eq!(rows[0].calories, Some(85.0));
    assert_eq!(rows[0].serving_unit.as_deref(), Some("1 serving"));
    Ok(())
}

#[test]
fn a_preview_groups_repeated_warnings_and_limits_the_rest() -> Result<()> {
    use std::fmt::Write;
    let root = tempfile::tempdir()?;
    let mut rows = String::from("Day,Metric,Unit,Amount\n");
    for i in 0..2000 {
        writeln!(rows, "2026-04-01,Heart Rate,bpm,{}", 60 + i % 40)?;
    }
    let long = "long ".repeat(200);
    for i in 0..30 {
        writeln!(rows, "2026-04-01,\"Lab {i}\n{long}\",mg,1")?;
    }
    writeln!(rows, "2026-04-01,Weight,kg,70")?;
    fs::write(root.path().join("biometrics.csv"), rows)?;
    // Read after the biometrics, but its warning covers the whole file.
    fs::write(
        root.path().join("servings.csv"),
        "Day,Group,Food Name,Amount\n2026-04-01,Lunch,Pita,1 slice\n",
    )?;
    let parsed = parse_folder(root.path(), &json!("cronometer"))?;
    let mut db = Database::open_in_memory()?;
    let preview = apply_import(&mut db, &parsed, ImportMode::Skip, true)?;
    assert_eq!(preview["warnings"], 2031);
    assert_eq!(preview["counts"]["weight_log"], 1);
    let lines: Vec<String> = serde_json::from_value(preview["messages"].clone())?;
    assert_eq!(lines.len(), WARNING_LINES);
    assert_eq!(preview["more"], 32 - WARNING_LINES);
    assert!(lines[0].starts_with("servings.csv · line 1 · No nutrient columns."));
    assert_eq!(
        lines[1],
        "biometrics.csv · 2000 rows from line 2 · Skipped unsupported metric: Heart Rate"
    );
    for line in lines {
        assert!(line.chars().count() < 300 && !line.contains('\n'), "{line}");
    }
    Ok(())
}

#[test]
fn own_exports_preserve_unknowns_zeros_and_repeated_servings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let day = date(&json!("2026-10-01"))?;
    let original = Database::open_in_memory()?;
    let id = original.insert_custom_food(
        "Oats, test",
        [Some(400.), None, Some(50.), Some(0.), None, None, None],
        None,
    )?;
    for _ in 0..2 {
        original.add_diary_entry(day, "Lunch", id, 50., Some("g"), 50.)?;
    }
    original.add_diary_entry(day, "Lunch", id, 0.03, Some("g"), 0.03)?;
    for format in ["csv", "json"] {
        let path = root.path().join(format!("diary.{format}"));
        export(&original, &path, format, day, day)?;
        let rows = own::parse(&path)?;
        let db = Database::open_in_memory()?;
        assert_eq!(id, db.create_custom_food("Other", 10., 1., 1., 1.)?);
        let mode = ImportMode::Skip;
        let info = own::apply(&db, &rows, mode, None)?;
        assert_eq!(info["counts"]["diary_entries"], 3);
        assert!(db.all_diary_entries()?.is_empty());
        own::apply(&db, &rows, mode, Some(&info))?;
        let entries = db.all_diary_entries()?;
        assert_eq!(entries.len(), 3);
        let historical: i64 = db.conn().query_row(
            "SELECT count(*) FROM diary_entries d JOIN foods f ON f.id=d.food_id
             WHERE d.created_at='2026-10-01T00:00:00.000Z' AND f.created_at IS NULL",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(historical, 3);
        assert_eq!(entries[2].gram_weight, 0.03);
        if format == "json" {
            assert!((entries[2].carbs.unwrap() - 0.015).abs() < 1e-10);
        }
        let e = &entries[0];
        assert_ne!(e.food_id, id);
        assert_eq!(e.food_name, "Oats, test");
        assert_eq!(
            (e.gram_weight, e.calories, e.protein, e.carbs, e.fat),
            (50., Some(200.), None, Some(25.), Some(0.))
        );
        assert_eq!(own::apply(&db, &rows, mode, None)?["skipped"], 3);
        assert!(own::apply(&db, &rows, mode, Some(&info)).is_err());
        assert_eq!(db.all_diary_entries()?.len(), 3);
    }
    Ok(())
}

#[test]
fn a_supplement_leaves_and_returns_in_servings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = Database::open_in_memory()?;
    nutriterm::desktop::initialize(&source)?;
    source.conn().execute_batch(
        "INSERT INTO foods(id,description,is_custom) VALUES (7,'Whey',0);
         INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (7,1008,110);
         INSERT INTO food_portions(food_id,amount,unit,gram_weight,description)
           VALUES (7,1,'label serving',100,'1 serving')",
    )?;
    let day = "2031-03-11".parse()?;
    source.add_daily_meal(day, "Lunch")?;
    source.add_diary_entry(day, "Lunch", 7, 2., Some("1 serving"), 200.)?;
    let ours = |ext| root.path().join(format!("desktop.{ext}"));
    for ext in ["csv", "json"] {
        export(&source, &ours(ext), ext, day, day)?;
    }
    let text = fs::read_to_string(ours("csv"))?;
    assert!(
        text.ends_with("2031-03-11,Lunch,Whey,,220.0,,,\n"),
        "{text}"
    );
    let terminal = root.path().join("terminal.csv");
    fs::write(
        &terminal,
        "date,meal,food,serving_qty,serving_unit,grams,calories_kcal,protein_g,carbs_g,fat_g\n\
         2031-03-11,Lunch,Whey,2,1 serving,,220.0,,,\n",
    )?;
    // Version 0.6.1 gave the 100 g that stand for one serving.
    let older = root.path().join("older.csv");
    fs::write(
        &older,
        "date,meal,food,serving_qty,serving_unit,grams,calories_kcal,protein_g,carbs_g,fat_g\n\
         2031-03-11,Lunch,Whey,2,1 serving,200.0,220.0,,,\n",
    )?;
    let kept = own::apply(&source, &own::parse(&older)?, ImportMode::Skip, None)?;
    assert_eq!(kept["skipped"], 1);
    for path in [ours("csv"), ours("json"), terminal] {
        let rows = own::parse(&path)?;
        // The diary it came from has it already.
        let kept = own::apply(&source, &rows, ImportMode::Skip, None)?;
        assert_eq!(kept["skipped"], 1, "{path:?}");
        let db = Database::open_in_memory()?;
        nutriterm::desktop::initialize(&db)?;
        let preview = own::apply(&db, &rows, ImportMode::Skip, None)?;
        own::apply(&db, &rows, ImportMode::Skip, Some(&preview))?;
        let entry = db.all_diary_entries()?.remove(0);
        assert_eq!((entry.calories, entry.grams()), (Some(220.), None));
        assert_eq!(entry.serving_unit.as_deref(), Some("1 serving"));
        let again = own::apply(&db, &rows, ImportMode::Skip, None)?;
        assert_eq!(again["skipped"], 1, "{path:?}");
    }
    Ok(())
}

#[test]
fn own_export_dates_follow_each_entry_and_cap_planned_meals() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("dates.csv");
    fs::write(
        &path,
        "date,meal,food,grams,calories,protein,carbs,fat\n\
         2001-01-02,Lunch,Oats,50,200,,,\n\
         2001-01-01,Lunch,Oats,50,200,,,\n\
         2999-01-01,Lunch,Oats,50,200,,,\n",
    )?;
    let rows = own::parse(&path)?;
    let db = Database::open_in_memory()?;
    nutriterm::desktop::initialize(&db)?;
    let preview = own::apply(&db, &rows, ImportMode::Append, None)?;
    assert_eq!(preview["counts"]["custom_foods"], 1);
    own::apply(&db, &rows, ImportMode::Append, Some(&preview))?;
    let logged = db
        .conn()
        .prepare("SELECT created_at FROM diary_entries ORDER BY date")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(logged[0], "2001-01-01T00:00:00.000Z");
    assert_eq!(logged[1], "2001-01-02T00:00:00.000Z");
    assert!(chrono::DateTime::parse_from_rfc3339(&logged[2])? <= chrono::Utc::now());
    Ok(())
}

#[test]
fn terminal_csv_keeps_fractional_grams_and_repeated_portions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("diary.csv");
    let header =
        "date,meal,food,serving_qty,serving_unit,grams,calories_kcal,protein_g,carbs_g,fat_g";
    let line = "2026-10-01,Lunch,\"Oats, test\",2.000,\"cup, full\",50.0,200.0,,25.00,0.00";
    fs::write(
        &path,
        format!("{header}\n{line}\n{line}\n2026-10-01,Lunch,Salt,1,g,0.03,0,0,0,0\n"),
    )?;
    let rows = own::parse(&path)?;
    let db = Database::open_in_memory()?;
    nutriterm::desktop::initialize(&db)?;
    let preview = own::apply(&db, &rows, ImportMode::Skip, None)?;
    own::apply(&db, &rows, ImportMode::Skip, Some(&preview))?;
    let saved = db.all_diary_entries()?;
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].food_name, "Oats, test");
    assert_eq!(saved[0].gram_weight, 50.);
    assert_eq!(saved[0].calories, Some(200.));
    assert_eq!(saved[0].protein, None);
    assert_eq!(saved[0].carbs, Some(25.));
    assert_eq!(saved[0].fat, Some(0.));
    assert_eq!(saved[2].gram_weight, 0.03);
    assert_eq!(
        own::apply(&db, &rows, ImportMode::Skip, None)?["skipped"],
        3
    );
    Ok(())
}

#[test]
fn invalid_own_export_fails_before_any_write() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("broken.csv");
    fs::write(
        &path,
        "date,meal,food,grams,calories,protein,carbs,fat\n2026-01-12,Lunch,Oats,0,25,,,3\n",
    )?;
    assert!(own::parse(&path).is_err());
    Ok(())
}

#[test]
fn preview_is_one_use_and_does_not_write() -> Result<()> {
    let parsed = incoming()?;
    let mut db = Database::open_in_memory()?;
    let preview = apply_import(&mut db, &parsed, ImportMode::Skip, true)?;
    assert_eq!(preview["counts"]["diary_entries"], 2);
    assert!(db.all_diary_entries()?.is_empty());
    let tools = Tools::default();
    let info = tools.stage(Preview::Import(Box::new(parsed), ImportMode::Skip), preview)?;
    assert!(tools.take(&json!("wrong")).is_err());
    let Preview::Import(data, mode) = tools.take(&info["id"])? else {
        panic!()
    };
    assert!(tools.take(&info["id"]).is_err());
    apply_import(&mut db, &data, mode, false)?;
    assert_eq!(db.all_diary_entries()?.len(), 2);
    apply_import(&mut db, &data, mode, false)?;
    assert_eq!(db.all_diary_entries()?.len(), 2);
    Ok(())
}

#[test]
fn a_lose_it_preview_counts_the_files_and_recipes_it_skips() -> Result<()> {
    let folder = tempfile::tempdir()?;
    for (name, text) in [
        (
            "food-logs.csv",
            "Date,Name,Meal,Quantity,Units,Calories,Fiber (g)\n\
             10/01/2026,Toast,Lunch,2.0,Slices,140,n/a\n",
        ),
        (
            "recipes.csv",
            "Name,UniqueId,Quantity,Measure,Calories\nStew,a,4,Serving\nPie,b,1,Serving\n",
        ),
        ("steps.csv", "Date,Value\n10/01/2026,8000\n"),
        ("water-intake.csv", "Date,Value\n10/01/2026,1999.99\n"),
    ] {
        fs::write(folder.path().join(name), text)?;
    }
    let parsed = parse_folder(folder.path(), &json!("auto"))?;
    let mut db = Database::open_in_memory()?;
    let info = apply_import(&mut db, &parsed, ImportMode::Skip, true)?;
    assert_eq!(info["counts"]["diary_entries"], 1);
    assert_eq!(info["skipped"], 2);
    assert_eq!(info["files"], json!(["steps.csv", "water-intake.csv"]));
    assert_eq!(info["warnings"], 2);
    let recipes = "recipes.csv · 2 rows from line 2 · Skipped recipe with missing values";
    assert_eq!(info["messages"], json!([recipes]));
    Ok(())
}

#[test]
fn a_preview_names_the_weight_unit_and_can_change_it() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (dir, folder) = (root.path().join("diary"), root.path().join("export"));
    fs::create_dir(&folder)?;
    fs::write(folder.join("weights.csv"), "Date,Weight\n10/01/2026,75.2\n")?;
    let parsed = parse_folder(&folder, &json!("auto"))?;
    let mode = ImportMode::Skip;
    let info = apply_import(&mut Database::open(Some(&dir))?, &parsed, mode, true)?;
    let pounds = "Weights read as pounds: 75.2 lb = 34.1 kg";
    assert_eq!(info["weights"], json!(["lb", pounds]));
    let tools = Tools::default();
    let info = tools.stage(Preview::Import(Box::new(parsed), mode), info)?;
    let info = tools.request(&dir, "toolsWeightUnit", json!([info["id"], "kg"]))?;
    let kilograms = "Weights read as kilograms: 75.2 kg";
    assert_eq!(info["weights"], json!(["kg", kilograms]));
    let day = date(&json!("2026-10-01"))?;
    let weight = || -> Result<_> { Ok(Database::open(Some(&dir))?.get_weight(day)) };
    assert_eq!(weight()?, None);
    let info = tools.request(&dir, "toolsConfirm", json!([info["id"]]))?;
    assert_eq!(info["counts"]["weight_log"], 1);
    assert_eq!(weight()?, Some(75.2));

    // The diary shows pounds, but the last file of this tracker had kilograms.
    fs::write(folder.join("weights.csv"), "Date,Weight\n11/01/2026,75.4\n")?;
    let mut later = parse_folder(&folder, &json!("auto"))?;
    let mut db = Database::open(Some(&dir))?;
    expect_weight_unit(&db, &mut later)?;
    let info = apply_import(&mut db, &later, mode, true)?;
    assert_eq!(info["weights"][0], "kg");
    Ok(())
}

#[test]
fn exports_filter_dates_and_protect_existing_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = Database::open_in_memory()?;
    apply_import(&mut db, &incoming()?, ImportMode::Skip, false)?;
    let day = date(&json!("2026-10-01"))?;
    for format in ["csv", "json"] {
        let path = root.path().join(format!("diary.{format}"));
        assert_eq!(export(&db, &path, format, day, day)?, 1);
        let data = fs::read_to_string(&path)?;
        assert!(data.contains("Lunch") && !data.contains("Dinner"));
        assert!(export(&db, &path, format, day, day).is_err());
        assert_eq!(fs::read_to_string(&path)?, data);
    }
    Ok(())
}

#[test]
fn restore_is_private_independent_and_checks_content() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = Database::open_in_memory()?;
    apply_import(&mut db, &incoming()?, ImportMode::Skip, false)?;
    let backup = root.path().join("backup");
    db.backup(&backup)?;
    fs::write(backup.join("sync.json"), "ignored")?;
    let (Preview::Restore(path, hash), info) = inspect(&backup)? else {
        panic!()
    };
    assert_eq!(info["count"], 2);
    assert_eq!(info["upgrade"], false);
    let restored = restore(&path, hash, root.path())?;
    assert!(restored.join(RESTORED).exists());
    assert!(!restored.join("sync.json").exists());
    assert_eq!(nutriterm::connection::server(&restored)?, None);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(restored.metadata()?.permissions().mode() & 0o077, 0);
    }
    assert_eq!(
        Database::open(Some(&restored))?.all_diary_entries()?.len(),
        2
    );
    assert_eq!(inspect(&backup)?.1, info);
    assert!(restore(&path, [9; 32], root.path()).is_err());
    fs::write(backup.join("diary.sqlite3-wal"), "sidecar")?;
    assert!(inspect(&backup).is_err());
    assert!(restore(&path, hash, root.path()).is_err());
    Ok(())
}

#[test]
fn restore_upgrades_only_the_confirmed_copy_of_a_v1_backup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = Database::open_in_memory()?;
    apply_import(&mut db, &incoming()?, ImportMode::Skip, false)?;
    db.conn().execute_batch(
        "ALTER TABLE daily_meals DROP COLUMN meal_time;
         UPDATE schema_version SET version=1 WHERE version=2;",
    )?;
    let backup = root.path().join("backup");
    let source = db.backup(&backup)?;
    let original = fs::read(&source)?;
    let (preview, info) = inspect(&backup)?;
    assert_eq!(info["upgrade"], true);
    let tools = Tools::default();
    let staged = tools.stage(preview, info)?;
    tools.request(&backup, "toolsCancel", json!([staged["id"]]))?;
    assert!(tools.take(&staged["id"]).is_err());
    assert_eq!(fs::read_dir(root.path())?.count(), 1);
    assert_eq!(fs::read(&source)?, original);

    let (Preview::Restore(path, hash), _) = inspect(&backup)? else {
        panic!()
    };
    let restored = restore(&path, hash, root.path())?;
    assert!(restored.join(RESTORED).is_file());
    assert!(!Database::needs_upgrade(&restored)?);
    let copy = Database::open(Some(&restored))?;
    assert_eq!(copy.all_diary_entries()?.len(), 2);
    copy.conn().prepare("SELECT meal_time FROM daily_meals")?;
    assert_eq!(fs::read(&source)?, original);
    assert_eq!(fs::read_dir(&backup)?.count(), 1);
    assert_eq!(inspect(&backup)?.1["upgrade"], true);
    Ok(())
}

#[test]
fn restore_discards_the_temporary_copy_if_a_v1_upgrade_fails() -> Result<()> {
    let root = tempfile::tempdir()?;
    let backup = root.path().join("incomplete");
    fs::create_dir(&backup)?;
    // Enough for a preview, but missing the daily_meals table to migrate.
    let source = backup.join(DIARY);
    Connection::open(&source)?.execute_batch(
        "CREATE TABLE schema_version(version INTEGER);
         INSERT INTO schema_version VALUES (1);
         CREATE TABLE diary_entries(date TEXT, deleted_at TEXT);
         CREATE TABLE activity_entries(deleted_at TEXT);",
    )?;
    let original = fs::read(&source)?;
    let (Preview::Restore(path, hash), _) = inspect(&backup)? else {
        panic!()
    };
    let err = restore(&path, hash, root.path()).unwrap_err();
    assert!(err.to_string().contains("Could not upgrade"));
    assert_eq!(fs::read_dir(root.path())?.count(), 1);
    assert_eq!(fs::read(&source)?, original);
    Ok(())
}

#[test]
fn local_catalog_is_searchable_and_reimport_deduplicates() -> Result<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("local");
    let db = Database::open_in_memory()?;
    nutriterm::desktop::initialize(&db)?;
    for (kind, name, text) in [
        (
            "off",
            "Open Food Facts",
            "product_name\tenergy-kcal_100g\nSilkberry test\t92\n",
        ),
        (
            "dsld-file",
            "NIH DSLD Supplements",
            r#"[{"id":1,"fullName":"Silkberry zinc","ingredientRows":[
                {"ingredientGroup":"Zinc","quantity":[{"quantity":15,"unit":"mg"}]}]}]"#,
        ),
    ] {
        fs::write(&file, text)?;
        for _ in 0..2 {
            local_catalog(&db, kind, &file)?;
            let installed = sources(&db)?;
            assert!(installed
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == name && s["count"] == 1));
        }
    }
    Ok(())
}
