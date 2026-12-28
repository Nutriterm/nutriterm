// Test only. A disposable directory allows cross-connection refresh tests.
use anyhow::Result;
use nutriterm::import_csv::{
    parse_import,
    persist::{persist_import, ImportMode},
    ImportSource,
};
use nutriterm::{db::Database, desktop};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

/// Five years of synthetic days with 12 foods each, for timings.
fn years(db: &Database, today: chrono::NaiveDate) -> Result<()> {
    let foods: Vec<i64> = db
        .conn()
        .prepare("SELECT id FROM foods WHERE id > 0 ORDER BY id LIMIT 4000")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = db.conn().unchecked_transaction()?;
    for back in 0..5 * 365_i64 {
        let day = (today - chrono::Duration::days(back)).to_string();
        for slot in 0..12_i64 {
            db.conn().execute(
                "INSERT INTO diary_entries(date,meal,food_id,serving_qty,serving_unit,gram_weight,created_at,sort_order)
                 VALUES (?1,?2,?3,1,'serving',?4,?5,?6)",
                rusqlite::params![
                    day,
                    ["Breakfast", "Lunch", "Dinner", "Snacks"][(slot / 3) as usize],
                    foods[((back * 7 + slot * 13) % 900) as usize],
                    80.0 + slot as f64,
                    format!("{day}T12:{slot:02}:00Z"),
                    slot
                ],
            )?;
        }
        db.conn().execute(
            "INSERT INTO water_log(date,amount_ml,created_at) VALUES (?1,750,?1)",
            [&day],
        )?;
        db.conn().execute(
            "INSERT INTO weight_log(date,weight) VALUES (?1,?2)",
            rusqlite::params![day, 70.0 + (back % 30) as f64 / 10.0],
        )?;
        db.conn().execute(
            "INSERT INTO daily_notes(date,note,updated_at) VALUES (?1,'A synthetic note',?1)",
            [&day],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn main() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_path_buf();
    let session = desktop::Session::new(path.clone());
    session.call("dataVersion", json!([]))?;
    let external = Database::open(Some(&path))?;
    let fixture = |method: &str, args: &Value| -> Result<Option<Value>> {
        Ok(Some(match method {
            "fixture:importExercise" => {
                let mut state = session.edits().lock().unwrap();
                let rows =
                    "date,activity,burned_kcal,duration_min\n2031-04-20,Synthetic ride,75,0\n";
                let source = ImportSource::Csv;
                let parsed = parse_import(source, [("exercise.csv".into(), rows.into())].into());
                let result =
                    persist_import(state.as_mut().unwrap(), source, ImportMode::Skip, &parsed)?;
                json!(result.counts.activity_entries)
            }
            // Another program in the middle of a long write, such as a catalog install.
            "fixture:lock" | "fixture:unlock" => {
                external.conn().execute_batch(match method {
                    "fixture:lock" => "BEGIN IMMEDIATE",
                    _ => "ROLLBACK",
                })?;
                json!(true)
            }
            "fixture:years" => {
                years(&external, args[0].as_str().unwrap_or("").parse()?)?;
                json!(true)
            }
            _ => match method.strip_prefix("external:") {
                Some("dataVersion") => json!(external.data_version()),
                Some(name) => desktop::dispatch(&external, name, args.clone())?,
                None => return Ok(None),
            },
        }))
    };
    let answer = |id: &Value, result: Result<Value>| {
        let reply = match result {
            Ok(v) => json!({"id":id,"ok":true,"value":v}),
            Err(e) => json!({"id":id,"ok":false,"error":e.to_string()}),
        };
        let mut out = io::stdout().lock();
        writeln!(out, "{reply}").and_then(|()| out.flush())
    };
    std::thread::scope(|scope| {
        for line in io::stdin().lock().lines() {
            let request: Value = serde_json::from_str(&line?)?;
            let id = request["id"].clone();
            let method = request["method"].as_str().unwrap_or("").to_owned();
            let args = request["args"].clone();
            let result = match fixture(&method, &args) {
                Ok(None) if !id.is_null() => {
                    // With an ID, commands run side by side as in the shell.
                    let (session, answer) = (&session, &answer);
                    scope.spawn(move || answer(&id, session.call(&method, args)));
                    continue;
                }
                Ok(None) => session.call(&method, args),
                Ok(Some(value)) => Ok(value),
                Err(error) => Err(error),
            };
            answer(&id, result)?;
        }
        Ok(())
    })
}
