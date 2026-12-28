//! The phone app as one of the devices. Its own page runs in Node, driven
//! by sync-device.cjs from the phone project:
//!
//! NUTRITERM_TEST_PHONE="index.html tests/sync-device.cjs" cargo test random_devices
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

type Replies = Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>>;

pub(super) struct Phone {
    child: Mutex<Child>,
    input: Mutex<ChildStdin>,
    replies: Replies,
    count: AtomicU64,
    review: Mutex<Review>,
}

/// The names in the last review.
#[derive(Clone, Default)]
pub(super) struct Review {
    /// Listed as a download, without a question.
    pub lines: BTreeSet<String>,
    /// Behind its number of downloads, if there was no question at all.
    pub counted: BTreeSet<String>,
}

/// The phone has no place for these: the usual names of the meals, and a
/// target for the calories. It only knows them from its last sync, which an
/// exported file doesn't have.
pub(super) const NOT_IN_A_FILE: [&str; 2] = ["meals", "target/1008"];

impl Phone {
    pub(super) fn start() -> Result<Self> {
        let paths = std::env::var("NUTRITERM_TEST_PHONE")?;
        let (page, script) = paths.split_once(' ').context("page and script")?;
        let mut child = Command::new("node")
            .args([script, page, &ids::uuid().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().context("input")?;
        let output = BufReader::new(child.stdout.take().context("output")?);
        let replies = Replies::default();
        let shared = replies.clone();
        std::thread::spawn(move || {
            for line in output.lines().map_while(|line| line.ok()) {
                match serde_json::from_str::<Value>(&line) {
                    Ok(reply) if reply["id"].is_u64() => {
                        let id = reply["id"].as_u64().unwrap();
                        if let Some(sender) = shared.lock().unwrap().remove(&id) {
                            let _ = sender.send(reply);
                        }
                    }
                    _ => eprintln!("phone: {line}"),
                }
            }
            // Nobody waits for a page that has ended.
            shared.lock().unwrap().clear();
        });
        Ok(Self {
            child: Mutex::new(child),
            input: Mutex::new(input),
            replies,
            count: AtomicU64::new(0),
            review: Mutex::default(),
        })
    }

    pub(super) fn review(&self) -> Review {
        self.review.lock().unwrap().clone()
    }

    pub(super) fn call(&self, op: &str, mut args: Value) -> Result<Value> {
        let id = self.count.fetch_add(1, Ordering::SeqCst);
        let (sender, reply) = mpsc::channel();
        self.replies.lock().unwrap().insert(id, sender);
        args["id"] = json!(id);
        args["op"] = json!(op);
        writeln!(self.input.lock().unwrap(), "{args}")?;
        let reply = reply
            .recv_timeout(std::time::Duration::from_secs(90))
            .with_context(|| format!("The phone never answered {op}"))?;
        if let Some(error) = reply["error"].as_str() {
            anyhow::bail!("The phone's page failed in {op}: {error}");
        }
        Ok(reply["value"].clone())
    }

    pub(super) fn records(&self) -> Result<Value> {
        self.call("view", json!({}))
    }

    /// The same exchange as in the other clients, in the phone's terms.
    pub(super) fn exchange(&self, how: How) -> Result<Report> {
        let side = |r: &Resolution| match r {
            Resolution::Local => "phone",
            Resolution::Remote => "server",
        };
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
            preview_id: "phone".into(),
        };
        let reply = match how {
            How::Rehearse(..) => return Ok(report),
            How::Auto => {
                let reply = self.call("auto", json!({}))?;
                let hint = reply["hint"].as_str().unwrap_or_default();
                if ["Review changes", "Review removals"].contains(&hint) {
                    return Ok(report);
                }
                ensure!(hint.is_empty(), "{hint}: {}", reply["reason"]);
                ensure!(reply["clean"] == true, "Changes pending: not idle");
                reply
            }
            How::Preview => {
                let reply = self.call("preview", json!({}))?;
                let plan = &reply["plan"];
                ensure!(plan.is_object(), "Preview: {}", reply["said"]);
                report.conflicts = serde_json::from_value(plan["conflicts"].clone())?;
                let review = Review {
                    lines: serde_json::from_value(plan["lines"].clone())?,
                    counted: serde_json::from_value(plan["counted"].clone())?,
                };
                // It counts once every question has an answer.
                let count = plan["download"].as_u64().map(|n| n as usize);
                ensure!(
                    count.is_none_or(|n| n == review.counted.len()),
                    "The review counted {count:?} downloads: {:?}",
                    review.counted
                );
                report.downloaded = count.unwrap_or(review.lines.len());
                *self.review.lock().unwrap() = review;
                // What the review has for this device.
                let here: BTreeMap<String, String> = serde_json::from_value(plan["here"].clone())?;
                for (key, local) in here {
                    let row = Difference {
                        field: "Record".into(),
                        local,
                        remote: String::new(),
                    };
                    report.differences.insert(key, vec![row]);
                }
                return Ok(report);
            }
            How::Apply(choices, _) => {
                let picks = match choices {
                    None => json!({}),
                    Some(Choices::All(r)) => json!({"*": side(&r)}),
                    Some(Choices::Each(each)) => {
                        let each = each.iter().map(|(k, r)| (k.clone(), json!(side(r))));
                        Value::Object(each.collect())
                    }
                };
                let reply = self.call("apply", json!({"picks": picks}))?;
                ensure!(reply["applied"] == true, "Apply: {}", reply["said"]);
                reply
            }
        };
        report.applied = true;
        report.revision = reply["revision"].as_u64().context("revision")?;
        ensure!(
            reply["waiting"] == false,
            "A completed sync left its journal"
        );
        Ok(report)
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A diary that holds a few foods of the real catalog and nothing else.
/// Other apps only accept an entry if they know the same food.
pub(super) fn catalog() -> Result<(tempfile::TempDir, Vec<i64>)> {
    let dir = folder()?;
    let db = Database::open(Some(&dir.path().to_path_buf()))?;
    crate::desktop::initialize(&db)?;
    db.conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS foods_fts USING fts5(description, brand);
         CREATE TEMP TABLE kept AS SELECT f.id FROM foods f JOIN food_sources s ON s.id=f.source_id
           WHERE s.code='sr_legacy' AND f.source_food_id IN ('173944','171688','171711','170567');
         INSERT INTO kept SELECT f.id FROM foods f JOIN food_sources s ON s.id=f.source_id
           WHERE s.code='fndds' ORDER BY f.id LIMIT 1 OFFSET 70;
         BEGIN;
         DELETE FROM food_nutrients WHERE food_id NOT IN (SELECT id FROM kept);
         DELETE FROM food_portions WHERE food_id NOT IN (SELECT id FROM kept);
         DELETE FROM foods_fts WHERE rowid NOT IN (SELECT id FROM kept);
         DELETE FROM foods WHERE id NOT IN (SELECT id FROM kept);
         COMMIT;
         VACUUM;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )?;
    let ids: Vec<i64> = db
        .conn
        .prepare("SELECT id FROM foods ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ensure!(ids.len() == 5, "Expected five catalog foods, not {ids:?}");
    drop(db);
    Ok((dir, ids))
}
