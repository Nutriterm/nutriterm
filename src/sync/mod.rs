//! Optional self-hosted synchronization. The database remains usable independently.
//! Each client remembers the last common logical records. Concurrent changes to
//! different records commute. Changes to the same record, including deletions,
//! require an explicit choice tied to a preview of those exact states, except
//! for independent appends and edits to separate groups of fields.

mod concurrent;
mod differences;
mod history;
mod independent;
mod meals;
mod network;
mod pending;
mod records;
mod store;

use crate::db::Database;
use anyhow::{anyhow, ensure, Context, Result};
use records::{Record, Records};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

pub use network::{server_url, validate_url};
pub use store::portable::{OptionalFood, PortableCopies};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Local,
    Remote,
}

/// A client can still choose one side for all conflicts. A record-by-record
/// submission must account for the exact set in the approved preview.
#[derive(Debug, Deserialize, Clone)]
#[serde(untagged)]
pub enum Choices {
    All(Resolution),
    Each(BTreeMap<String, Resolution>),
}

impl Choices {
    fn for_key(&self, key: &str) -> Result<Resolution> {
        match self {
            Self::All(side) => Ok(*side),
            Self::Each(rows) => rows
                .get(key)
                .copied()
                .context("Choose a copy for every conflict."),
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Difference {
    pub field: String,
    pub local: String,
    pub remote: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// Counts include deleted records, and are prospective until applied.
    pub uploaded: usize,
    pub downloaded: usize,
    pub removed_local: usize,
    pub removed_remote: usize,
    pub conflicts: Vec<String>,
    /// A name to show for each conflict.
    pub titles: BTreeMap<String, String>,
    pub differences: BTreeMap<String, Vec<Difference>>,
    pub auto_merged: usize,
    /// Distinct foods that need the same optional catalog on every client.
    pub optional_foods: usize,
    pub revision: u64,
    pub applied: bool,
    pub preview_id: String,
}

/// Foods in this diary from catalogs that other clients may not have.
pub fn optional_foods(db: &Database) -> Result<Vec<OptionalFood>> {
    store::portable::used(&db.conn)
}

/// Replace references to optional catalog foods with custom foods that carry
/// the same nutrients. Only on request, since it edits the local diary. The
/// next sync sends the result like any other edit.
pub fn make_portable(db: &Database, apply: bool) -> Result<PortableCopies> {
    store::portable::convert(db, apply)
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct State {
    diary_id: String,
    revision: u64,
    #[serde(default = "unversioned")]
    schema: u32,
    /// The random id of this revision. Empty if it was made before the server
    /// had ids, and missing if the server still has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    records: Records,
}

/// The newest record format this build reads, and the one it uploads. A new
/// kind of record or a new field keeps the number, because every version from
/// 1.0 on passes those along. Raise it only for a change that an earlier app
/// would get wrong, here and in the phone app together. All of them stop then,
/// until they are updated. self-host/README.md says which change is which.
/// 2 adds barcodes to custom foods. 3 gives every revision an id. Diaries from
/// before 1.0 don't state a format, which means 1.
const SCHEMA: u32 = 3;
/// The format for a server from before revision ids.
const WITHOUT_IDS: u32 = 2;

fn unversioned() -> u32 {
    1
}

/// Check the format before the records. This build can misread a newer
/// diary, so it must stop there and never merge or replace it.
fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8], invalid: &'static str) -> Result<T> {
    #[derive(Deserialize)]
    struct Format {
        #[serde(default = "unversioned")]
        schema: u32,
    }
    let Format { schema } = serde_json::from_slice(bytes).map_err(|_| anyhow!(invalid))?;
    ensure!(
        schema <= SCHEMA,
        "Update Nutriterm on this device to keep syncing. The diary here is unchanged."
    );
    ensure!(schema > 0, invalid);
    serde_json::from_slice(bytes).map_err(|_| anyhow!(invalid))
}

// A revision alone is insufficient when a backup gets restored, a server is
// replaced or a credential unexpectedly points at a different diary.
fn baseline(tx: &Transaction<'_>, diary_id: &str) -> Result<Option<State>> {
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT state FROM sync_diaries WHERE diary_id = ?1",
            [diary_id],
            |row| row.get(0),
        )
        .optional()?;
    saved
        .map(|bytes| parse(&bytes, "Unreadable sync history. Your diary is unchanged."))
        .transpose()
}

pub(crate) fn has_synced(db: &Database, pairing: &str) -> Result<bool> {
    store::initialize(&db.conn)?;
    let synced = db
        .conn
        .prepare("SELECT 1 FROM sync_pairings WHERE id=?1")?
        .exists([pairing])?;
    Ok(synced)
}

/// The last sync with each server diary. A restored server has a new one.
fn baselines(db: &rusqlite::Connection) -> Result<Vec<State>> {
    let mut all = db.prepare("SELECT state FROM sync_diaries")?;
    let states = all.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    // Only the one of this server has to be readable.
    states
        .map(|bytes| Ok(parse(&bytes?, "Unreadable sync history.").ok()))
        .filter_map(Result::transpose)
        .collect()
}

fn digest(
    endpoint: &str,
    pairing: &str,
    local: &Records,
    saved: &Option<State>,
    remote: &State,
    note: &Option<Vec<u8>>,
) -> Result<String> {
    let mut hasher = Sha256::new();
    serde_json::to_writer(&mut hasher, &(endpoint, pairing, local, saved, remote))?;
    hasher.update(note.as_deref().unwrap_or_default());
    Ok(format!("{:x}", hasher.finalize()))
}

// A rename changes both the day's layout and each food under that name.
// If a concurrent time edit conflicts with the rename, choosing a layout
// must also choose the corresponding moves, without reverting other meals.
fn contested_meals<'a>(
    base: &Records,
    local: &'a Records,
    remote: &'a Records,
    joined: &Records,
) -> BTreeSet<(&'a str, &'a str)> {
    let mut meals = BTreeSet::new();
    for key in local
        .keys()
        .chain(remote.keys())
        .filter(|k| k.starts_with("layout/"))
        .collect::<BTreeSet<_>>()
    {
        let (b, l, r) = (base.get(key), local.get(key), remote.get(key));
        if l == r || b == l || b == r || joined.contains_key(key) {
            continue;
        }
        let names = |record: Option<&'a Record>| match record {
            Some(Record::Layout(slots)) => slots
                .iter()
                .map(|slot| slot.fields().0)
                .collect::<BTreeSet<_>>(),
            _ => BTreeSet::new(),
        };
        let date = &key["layout/".len()..];
        meals.extend(
            names(l)
                .symmetric_difference(&names(r))
                .map(|&name| (date, name)),
        );
    }
    meals
}

fn entry_slot(record: Option<&Record>) -> Option<(&str, &str)> {
    match record {
        Some(Record::Entry(e)) => Some((&e.date, &e.item.meal)),
        _ => None,
    }
}

fn plan(
    base: &Records,
    local: &Records,
    remote: &Records,
    uncertain: &BTreeSet<String>,
    resolution: Option<&Choices>,
    report: &mut Report,
) -> Result<Records> {
    let [base, local, remote] = store::portable::unify([base, local, remote]);
    let (base, local, remote) = (base.as_ref(), local.as_ref(), remote.as_ref());
    let base = concurrent::automatic_base(base, local, remote);
    let base = concurrent::recipes(&base)?;
    let local = concurrent::recipes(local)?;
    let remote = concurrent::recipes(remote)?;
    let (base, local, remote) = (base.as_ref(), local.as_ref(), remote.as_ref());
    let mut result = Records::new();
    let mut joined = meals::joined(base, local, remote, uncertain);
    let disputed = contested_meals(base, local, remote, &joined);
    // Selecting a template as the new default conflicts with deleting that
    // template elsewhere, even though they changed separate record keys.
    // Resolve both keys together, so a choice cannot yield a dangling default.
    // The same goes when only one of them is in question.
    let contested: BTreeSet<_> = [local, remote]
        .iter()
        .filter_map(|side| match side.get("default") {
            Some(Record::Default(key))
                if local.contains_key(key) != remote.contains_key(key)
                    && (uncertain.contains(key)
                        || uncertain.contains("default")
                        || (side.get("default") != base.get("default")
                            && base.contains_key(key))) =>
            {
                Some(key)
            }
            _ => None,
        })
        .collect();
    for key in local.keys().chain(remote.keys()).collect::<BTreeSet<_>>() {
        let (b, l, r) = (base.get(key), local.get(key), remote.get(key));
        let moved = !disputed.is_empty()
            && entry_slot(l) != entry_slot(r)
            && [l, r]
                .into_iter()
                .filter_map(entry_slot)
                .any(|slot| disputed.contains(&slot));
        let linked = moved
            || uncertain.contains(key)
            || contested.contains(key)
            || (key == "default" && !contested.is_empty());
        let apart = !linked && l != r && b != l && b != r;
        let same = if apart && b.is_none() {
            independent::same_row(l, r)
        } else {
            None
        };
        let combined = if apart && same.is_none() {
            concurrent::water(b, l, r)
                .or_else(|| independent::merge(b, l, r))
                .or_else(|| joined.remove(key))
        } else {
            None
        };
        let chosen;
        let next = if !linked && (l == r || b == r) {
            l
        } else if !linked && b == l {
            r
        } else if same.is_some() {
            same.as_ref()
        } else if combined.is_some() {
            report.auto_merged += 1;
            combined.as_ref()
        } else {
            report.conflicts.push(key.clone());
            let Some(choices) = resolution else { continue };
            let side = choices.for_key(key)?;
            if moved {
                for slot in [l, r].into_iter().filter_map(entry_slot) {
                    if disputed.contains(&slot) {
                        ensure!(
                            side == choices.for_key(&format!("layout/{}", slot.0))?,
                            "Choose the same copy for the renamed meal and its moved foods."
                        );
                    }
                }
            }
            if contested.contains(key) {
                ensure!(
                    side == choices.for_key("default")?,
                    "Choose the same copy for the template and its default setting."
                );
            }
            let (own, other) = match side {
                Resolution::Local => (l, r),
                Resolution::Remote => (r, l),
            };
            if let (Some(own), Some(other)) = (own, other) {
                chosen = independent::chosen(b, own, other);
                Some(&chosen)
            } else {
                own
            }
        };
        report.uploaded += usize::from(next != r);
        report.downloaded += usize::from(next != l);
        if let Some(value) = next {
            result.insert(key.clone(), value.clone());
        }
    }
    if let Some(Choices::Each(rows)) = resolution {
        ensure!(
            rows.len() == report.conflicts.len(),
            "The conflict list changed. Review the sync again."
        );
    }
    Ok(result)
}

/// Called on a new backup before it is on the disk. The original never is.
pub(crate) fn mark_backup(copy: &rusqlite::Connection) -> Result<()> {
    pending::mark(copy)
}

/// The baseline that still explains the server's diary, and what became of
/// earlier uploads.
fn judge<'a>(
    note: Option<&[u8]>,
    saved: Option<&'a State>,
    remote: &State,
    history: &history::History,
) -> Result<(Option<&'a State>, pending::Verdict)> {
    let note = pending::Note::parse(note)?;
    let fresh = note.fresh();
    // A server that was put back to an older copy can lack what this device
    // synced since. Then the baseline explains nothing, as with a new server.
    let prior = saved.filter(|base| !fresh && history.continues(base, remote));
    let mut verdict = if saved.is_some() && prior.is_none() && !fresh {
        note.abandon()
    } else {
        note.judge(history, &remote.records)
    };
    if prior.is_some_and(|base| base.revision == remote.revision) {
        verdict.unmoved();
    }
    Ok((prior, verdict))
}

/// Explicitly preview or apply a sync. A preview stores only auxiliary local
/// identity metadata. It never mutates a diary row or sends local data.
/// An unattended run must already have a common baseline. Conflict resolution
/// and first contact always require the matching preview ID.
pub(crate) fn exchange(
    db: &Database,
    url: &str,
    token: &str,
    pairing: &str,
    apply: bool,
    resolution: Option<Choices>,
    expected: Option<&str>,
) -> Result<Report> {
    let client = network::Client::new(url, token)?;
    store::initialize(&db.conn)?;
    let cached = store::cached(&db.conn, pairing)?;
    let known = cached.as_ref().map(|(tag, _)| tag.as_str());
    let (download, mut tag) = client.get(known)?;
    let endpoint = &client.endpoint;
    let (paired, saved, local, mut note, remote, history) = {
        let tx = Transaction::new_unchecked(&db.conn, TransactionBehavior::Immediate)?;
        let bound: Option<String> = tx
            .query_row(
                "SELECT diary_id FROM sync_pairings WHERE id=?1",
                [pairing],
                |row| row.get(0),
            )
            .optional()?;
        let (remote, history) = match download {
            Some(new) => new,
            None => {
                ensure!(
                    store::cached(&tx, pairing)? == cached,
                    "The diary changed during sync. Preview again."
                );
                let id = bound.as_deref().context("Missing paired diary.")?;
                let same = baseline(&tx, id)?.context("Missing sync baseline.")?;
                let history = history::History::unchanged(&same);
                (same, history)
            }
        };
        ensure!(bound.as_ref().is_none_or(|id| *id == remote.diary_id),
            "The server diary was replaced or restored. Back up this device, disconnect and pair again to review a fresh merge.");
        let saved = baseline(&tx, &remote.diary_id)?;
        let note = pending::read(&tx, &remote.diary_id)?;
        let local = store::read(&tx).context("Could not read the local diary for sync")?;
        tx.commit()?;
        (bound.is_some(), saved, local, note, remote, history)
    };
    if let Some(b) = &saved {
        ensure!(remote.diary_id == b.diary_id,
            "This server now uses another diary. Verify the server and restore the original diary before syncing.");
    }
    let preview_id = digest(endpoint, pairing, &local, &saved, &remote, &note)?;
    ensure!(
        expected.is_none_or(|id| id == preview_id),
        "The diary changed. Please preview the sync again."
    );
    ensure!(
        !apply || expected.is_some() || (paired && saved.is_some() && resolution.is_none()),
        "Preview this sync before applying it."
    );
    let (prior, verdict) = judge(note.as_deref(), saved.as_ref(), &remote, &history)?;
    let replaced = saved.is_some() && prior.is_none();
    let review = verdict.restored() || (replaced && !verdict.arrived());
    let mut report = Report {
        uploaded: 0,
        downloaded: 0,
        removed_local: 0,
        removed_remote: 0,
        conflicts: Vec::new(),
        titles: BTreeMap::new(),
        differences: BTreeMap::new(),
        auto_merged: 0,
        optional_foods: store::portable::count([&local, &remote.records]),
        revision: remote.revision,
        applied: false,
        preview_id,
    };
    let empty = Records::new();
    let known_base = prior.map_or(&empty, |b| &b.records);
    let mut base = Cow::Borrowed(known_base);
    let mut adjusted = Cow::Borrowed(&local);
    let mut uncertain = verdict.replay(&remote.records, &mut base, &mut adjusted);
    // On first contact, two copies of a diary may share pours without
    // any known common baseline. Never assume all of them are independent.
    if prior.is_none() {
        for (key, value) in adjusted.iter() {
            if matches!(value, Record::Water(_))
                && !base.contains_key(key)
                && remote.records.get(key).is_some_and(|v| v != value)
            {
                uncertain.insert(key.clone());
            }
        }
        for earlier in baselines(&db.conn)? {
            let days = meals::taken_out(&earlier.records, &adjusted, &remote.records);
            uncertain.extend(days.cloned());
        }
    }
    let mut merged = plan(
        &base,
        &adjusted,
        &remote.records,
        &uncertain,
        resolution.as_ref(),
        &mut report,
    )?;
    if !report.conflicts.is_empty() && resolution.is_none() {
        for key in &report.conflicts {
            report.titles.insert(
                key.clone(),
                differences::title(&db.conn, &adjusted, &remote.records, key),
            );
            report.differences.insert(
                key.clone(),
                differences::compare(&db.conn, &adjusted, &remote.records, key),
            );
        }
        return Ok(report);
    }
    records::preserve_history(
        &[&adjusted, &remote.records, &local, &base],
        &remote.records,
        &mut merged,
    )?;
    let changed = |from: &Records| {
        from.iter()
            .filter(|(k, v)| merged.get(*k) != Some(*v))
            .count()
            + merged.keys().filter(|k| !from.contains_key(*k)).count()
    };
    report.optional_foods = store::portable::count([&merged]);
    report.uploaded = changed(&remote.records);
    report.downloaded = changed(&local);
    let removed = |from: &Records| from.keys().filter(|k| !merged.contains_key(*k)).count();
    report.removed_local = removed(&local);
    report.removed_remote = removed(&remote.records);
    records::validate(&merged)?;
    // A background transfer cannot consent to deleting records. The
    // reviewed preview binds the decision to both snapshots and pairing.
    // A removal that already reached the server had that consent. Nobody can
    // review what only a later version shows.
    let shown = |key: &&String| records::understood(key) && !merged.contains_key(*key);
    let unasked = adjusted.keys().filter(shown).count() + report.removed_remote > 0
        || (review && report.uploaded + report.downloaded > 0);
    if !apply || (expected.is_none() && unasked) {
        return Ok(report);
    }
    let mut next = State {
        diary_id: remote.diary_id.clone(),
        revision: remote.revision,
        schema: remote.schema,
        id: remote.id.clone(),
        records: merged,
    };

    let lock = |note: &Option<Vec<u8>>| -> Result<Transaction<'_>> {
        let tx = Transaction::new_unchecked(&db.conn, TransactionBehavior::Immediate)?;
        ensure!(
            baseline(&tx, &remote.diary_id)? == saved
                && pending::read(&tx, &remote.diary_id)? == *note
                && store::read(&tx)? == local,
            "The diary changed during sync. Preview again."
        );
        Ok(tx)
    };
    let import = |tx: &Transaction<'_>, records: &Records| -> Result<()> {
        store::apply(tx, &local, records).map_err(store::import_error)?;
        ensure!(
            store::read(tx)? == *records,
            "Sync could not preserve every record. No changes applied."
        );
        Ok(())
    };
    let mut tx;
    let mut left = None;
    if report.uploaded == 0 {
        left = verdict.completed()?;
        if note == left
            && paired
            && known == tag.as_deref()
            && saved.as_ref() == Some(&next)
            && report.downloaded == 0
        {
            report.applied = true;
            return Ok(report);
        }
        tx = lock(&note)?;
    } else {
        tx = lock(&note)?;
        // Validate inbound changes before advertising the merged state.
        // Roll back the rehearsal and commit only our recovery journal.
        if report.downloaded != 0 {
            tx.execute_batch("SAVEPOINT rehearsal")?;
            import(&tx, &next.records)?;
            tx.execute_batch("ROLLBACK TO rehearsal; RELEASE rehearsal")?;
        }
        let previous = note.take();
        let upload = verdict.stage(&pending::Upload {
            server: &history,
            base: &base,
            local: &local,
            remote: &remote.records,
            next: &next.records,
            asked: &report.conflicts,
        })?;
        let (diary, staged) = (&remote.diary_id, upload.note);
        pending::write(&tx, diary, Some(&staged))?;
        tx.commit()?;
        next.schema = if upload.next.is_some() {
            SCHEMA
        } else {
            WITHOUT_IDS
        };
        next.id = upload.next;
        (next.revision, tag) = match client.put(&next, remote.id.as_deref(), upload.gzip) {
            Ok(saved) => saved,
            Err(network::PutError::Unconfirmed(err)) => return Err(err),
            Err(network::PutError::Unanswered(err)) => {
                pending::unanswered(&db.conn, diary, &staged)?;
                return Err(err);
            }
            Err(network::PutError::Rejected(err)) => {
                let asked = &report.conflicts;
                pending::refused(&db.conn, diary, &staged, previous.as_deref(), asked)?;
                return Err(err);
            }
        };
        // A concurrent local edit must win over our stale snapshot. The
        // durable journal will reconcile this accepted write on retry.
        note = Some(staged);
        tx = lock(&note)?;
    }
    if report.downloaded != 0 {
        import(&tx, &next.records)?;
    }
    if note != left {
        pending::write(&tx, &next.diary_id, left.as_deref())?;
    }
    let bytes = serde_json::to_vec(&next)?;
    tx.execute(
        "INSERT INTO sync_diaries(diary_id,state) VALUES (?1,?2)
         ON CONFLICT(diary_id) DO UPDATE SET state=excluded.state",
        params![next.diary_id, bytes],
    )?;
    if let Some(tag) = tag {
        tx.execute(
            "INSERT INTO sync_validators(diary_id,tag,state_hash) VALUES (?1,?2,?3)
             ON CONFLICT(diary_id) DO UPDATE SET tag=?2, state_hash=?3",
            params![next.diary_id, tag, &Sha256::digest(&bytes)[..]],
        )?;
    } else {
        tx.execute(
            "DELETE FROM sync_validators WHERE diary_id=?1",
            [&next.diary_id],
        )?;
    }
    if !paired {
        tx.execute(
            "INSERT INTO sync_pairings(id,diary_id) VALUES (?1,?2)",
            params![pairing, next.diary_id],
        )?;
    }
    tx.commit()?;
    report.applied = true;
    report.revision = next.revision;
    Ok(report)
}

#[cfg(not(test))]
fn new_uuid() -> uuid::Uuid {
    uuid::Uuid::new_v4()
}

#[cfg(test)]
use random_tests::ids::uuid as new_uuid;

#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod tests;
