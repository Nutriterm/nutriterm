//! Merge cases for the phone app, which has its own merge code. Each line
//! holds two diaries that changed since a common one, and what this side
//! makes of them. The phone must reach the same records and conflicts.
//!
//! NUTRITERM_SYNC_CASES=cases.jsonl cargo test --lib merge_cases -- --ignored
use super::*;
use std::io::Write;

fn outcome(
    base: Option<&Records>,
    local: &Records,
    remote: &Records,
    side: Option<Resolution>,
) -> Value {
    let mut report = Report {
        uploaded: 0,
        downloaded: 0,
        removed_local: 0,
        removed_remote: 0,
        conflicts: Vec::new(),
        titles: BTreeMap::new(),
        differences: BTreeMap::new(),
        auto_merged: 0,
        optional_foods: 0,
        revision: 0,
        applied: false,
        preview_id: String::new(),
    };
    let empty = Records::new();
    // The same steps as an exchange without an interrupted upload.
    let mut uncertain = BTreeSet::new();
    if base.is_none() {
        for (key, value) in local {
            if matches!(value, Record::Water(_)) && remote.get(key).is_some_and(|v| v != value) {
                uncertain.insert(key.clone());
            }
        }
    }
    let base = base.unwrap_or(&empty);
    let choices = side.map(Choices::All);
    let merged = plan(
        base,
        local,
        remote,
        &uncertain,
        choices.as_ref(),
        &mut report,
    )
    .and_then(|mut merged| {
        if report.conflicts.is_empty() || side.is_some() {
            records::preserve_history(&[local, remote, base], remote, &mut merged)?;
            records::validate(&merged)?;
        }
        Ok(merged)
    });
    match merged {
        Ok(records) => json!({"conflicts": report.conflicts, "records": records}),
        Err(error) => json!({"error": format!("{error:#}")}),
    }
}

pub(super) fn copy(dir: &std::path::Path) -> Result<(tempfile::TempDir, Database)> {
    let to = folder()?;
    for name in ["diary.sqlite3", "diary.sqlite3-wal"] {
        if dir.join(name).exists() {
            std::fs::copy(dir.join(name), to.path().join(name))?;
        }
    }
    let db = open(to.path())?;
    Ok((to, db))
}

fn case(from: Value, base: Option<&Records>, local: &Records, remote: &Records) -> Result<Vec<u8>> {
    let mut line = serde_json::to_vec(&json!({
        "seed": from["seed"], "here": from["here"], "there": from["there"],
        "base": base, "local": local, "remote": remote,
        "ask": outcome(base, local, remote, None),
        "phone": outcome(base, local, remote, Some(Resolution::Local)),
        "server": outcome(base, local, remote, Some(Resolution::Remote)),
    }))?;
    line.push(b'\n');
    Ok(line)
}

/// The phone keeps less about a new row than this side does. Its script
/// writes the same cases again with what a phone would send, and this
/// settles those.
fn settle(from: &str, out: &mut impl Write) -> Result<()> {
    for line in std::fs::read_to_string(from)?.lines() {
        let mut line: Value = serde_json::from_str(line)?;
        let base: Option<Records> = serde_json::from_value(line["base"].take())?;
        let local: Records = serde_json::from_value(line["local"].take())?;
        let remote: Records = serde_json::from_value(line["remote"].take())?;
        out.write_all(&case(line, base.as_ref(), &local, &remote)?)?;
    }
    out.flush()?;
    Ok(())
}

#[test]
#[ignore = "writes a file for the phone's tests"]
fn merge_cases() -> Result<()> {
    let path = std::env::var("NUTRITERM_SYNC_CASES")?;
    let count: u64 = std::env::var("NUTRITERM_SYNC_COUNT").map_or(300, |n| n.parse().unwrap());
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    if let Ok(from) = std::env::var("NUTRITERM_SYNC_CASES_FROM") {
        return settle(&from, &mut out);
    }
    let (fresh, catalog) = phone::catalog()?;
    let first = NaiveDate::from_ymd_opt(2044, 2, 27).unwrap();
    for seed in 0..count {
        let mut person = Person {
            rng: Rng::new(seed ^ 0xCA5E),
            days: (0..4).map(|n| first + chrono::Duration::days(n)).collect(),
            count: 0,
            catalog: catalog.clone(),
        };
        let (one, mut db) = copy(fresh.path())?;
        let mut undo = Vec::new();
        let mut change = |db: &mut Database, most: usize| {
            let edits = person.rng.below(most) + 1;
            let mut done = Vec::new();
            for _ in 0..edits {
                if let Ok((what, _)) = person.act(db, &mut undo) {
                    done.push(what);
                }
            }
            done
        };
        change(&mut db, 40);
        store::initialize(&db.conn)?;
        let base = store::read(&db.conn)?;
        db.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        let (_two, mut other) = copy(one.path())?;
        let mut here = change(&mut db, 7);
        let mut there = change(&mut other, 7);
        // Two in three also have what needs no decision.
        let day = first + chrono::Duration::days(person.rng.below(4) as i64);
        for (db, done) in [(&mut db, &mut here), (&mut other, &mut there)] {
            let extra = match seed / 8 % 3 {
                1 => {
                    let name = person.new_meal();
                    person.add_meal(db, day, &name, None)
                }
                2 => person.import(db, day, seed as usize),
                _ => continue,
            };
            done.extend(extra.map(|(what, _)| what));
        }
        let (local, remote) = (store::read(&db.conn)?, store::read(&other.conn)?);
        // Every eighth pair meets for the first time.
        let base = (seed % 8 != 7).then_some(&base);
        let from = json!({"seed": seed, "here": here, "there": there});
        out.write_all(&case(from, base, &local, &remote)?)?;
    }
    out.flush()?;
    Ok(())
}
