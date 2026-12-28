//! Recover an upload whose acknowledgement never reached the local commit.
//! Remember only the changes we sent, never a copy of the device credential.
use super::{history, history::History, independent, meals, store, Record, Records};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

type Changes = BTreeMap<String, Option<Record>>;

/// What this device remembers about uploads that nobody confirmed.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Note {
    /// The server turned out to have another history than the saved baseline,
    /// and a person has reviewed that.
    fresh: bool,
    /// Every backup says so, for the first sync after it is restored. Lists
    /// what the server didn't have when it was made.
    restored: Option<BTreeSet<String>>,
    /// Records that a person decided in uploads that the server refused.
    asked: BTreeSet<String>,
    attempts: Vec<Attempt>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    parent: u64,
    /// The id of the parent, or nothing if it has none.
    id: String,
    /// The id of the revision this makes, or nothing for an older server.
    next: String,
    /// An older server had these records, so they arrived.
    settled: bool,
    /// It went out compressed and got no answer from the server. Something in
    /// between may not pass that on.
    #[serde(default)]
    unanswered: bool,
    /// Made in the review after a backup was restored.
    restored: bool,
    /// Every record that this upload changed for the server, for this device
    /// or since what had arrived before. A record it removed is null.
    sent: Changes,
    /// This device's version of those, where it had another one.
    had: Changes,
    /// Records that a person decided in the review before it.
    asked: BTreeSet<String>,
}

enum Fate {
    Arrived,
    /// The server is still where the upload started.
    Open,
    /// The server went on without it, and never takes it anymore.
    Lost,
    Unknown,
}

impl Attempt {
    fn fate(&self, server: &History) -> Fate {
        let newer = server.revision() > self.parent;
        if self.settled {
            return Fate::Arrived;
        }
        if self.next.is_empty() || !server.known() {
            return if newer { Fate::Unknown } else { Fate::Lost };
        }
        match server.id(self.parent.saturating_add(1)) {
            Some(id) if id == self.next => Fate::Arrived,
            None if newer => Fate::Unknown,
            None if server.revision() == self.parent
                && server.id(self.parent).unwrap_or_default() == self.id =>
            {
                Fate::Open
            }
            _ => Fate::Lost,
        }
    }

    /// Without ids, each record has to tell for itself. Another device can
    /// have changed it again, which looks as if it never arrived.
    fn settle(&mut self, remote: &Records) -> BTreeSet<String> {
        let mut doubtful = BTreeSet::new();
        self.sent.retain(|key, sent| {
            let now = remote.get(key);
            let there = now == sent.as_ref()
                || matches!((sent, now), (Some(Record::Water(s)), Some(Record::Water(n))) if n.starts_with(s));
            if !there {
                doubtful.insert(key.clone());
            }
            there
        });
        self.had.retain(|key, _| self.sent.contains_key(key));
        self.settled = true;
        let answers = self.asked.iter();
        doubtful.extend(answers.filter(|k| !self.sent.contains_key(*k)).cloned());
        doubtful
    }

    /// The server never took this upload, but has a change from it all the
    /// same. It did get there once, and the server was put back since. Another
    /// device had fetched the change by then and brought it along. What this
    /// device had `before` its change tells it from one that the upload only
    /// passed on.
    fn came_back(
        &self,
        key: &str,
        base: Option<&Record>,
        before: Option<&Record>,
        here: Option<&Record>,
        now: Option<&Record>,
    ) -> bool {
        use Record::*;
        let Some(sent) = self.sent.get(key).map(Option::as_ref) else {
            return false;
        };
        let had = self.had.get(key).map_or(sent, Option::as_ref);
        if let (Some(Record::Water(had)), Some(Record::Water(sent)), Some(Record::Water(now))) =
            (had, sent, now)
        {
            // Its own glasses come last. Others may have added more since.
            let own = sent.last().filter(|pour| had.last() == Some(*pour));
            return own.is_some_and(|pour| {
                let new = !matches!(base, Some(Record::Water(old)) if old.contains(pour));
                new && now.contains(pour)
            });
        }
        // These have a random id, so nobody else added it. Others may have
        // changed it by now, after this device deleted it.
        let named = matches!(sent, Some(Entry(_) | Activity(_) | Food(_) | Template(_)));
        let added = named && base.is_none() && here.is_none() && now.is_some();
        (sent == now || added) && sent != base && had != before
    }

    /// Take over what arrived even earlier, the oldest first, unless a later
    /// one changed it again.
    fn follows(&mut self, all: &mut Vec<Attempt>) {
        while let Some(mut earlier) = all.pop() {
            earlier.had.retain(|key, _| !self.sent.contains_key(key));
            self.had.append(&mut earlier.had);
            for (key, sent) in earlier.sent {
                self.sent.entry(key).or_insert(sent);
            }
        }
    }
}

/// What this device had, what it has now and what it sent. Add the edits it
/// made since to what it sent.
fn rebase(had: Option<&Record>, here: Option<&Record>, sent: Option<&Record>) -> Option<Record> {
    if let (Some(Record::Water(had)), Some(Record::Water(here)), Some(Record::Water(sent))) =
        (had, here, sent)
    {
        let added = here.strip_prefix(had.as_slice())?;
        return Some(Record::Water([sent.as_slice(), added].concat()));
    }
    if had.is_none() {
        return independent::same_row(here, sent);
    }
    independent::merge(had, here, sent)
}

/// Somebody removed or corrected a glass of water after this upload. The one
/// record holds all glasses of a day, also those that other devices added.
fn took_back(sent: Option<&Record>, now: Option<&Record>) -> bool {
    match (sent, now) {
        (Some(Record::Water(sent)), Some(Record::Water(now))) => !now.starts_with(sent),
        (Some(Record::Water(_)), _) => true,
        _ => false,
    }
}

/// The same uploads after a look at the server.
#[derive(Default)]
pub(super) struct Verdict {
    fresh: bool,
    restored: Option<BTreeSet<String>>,
    /// Nobody has synced since the backup was made, so the server just doesn't
    /// have those records yet. It can have them by the next sync if this one
    /// fails.
    unmoved: bool,
    /// The oldest first. With ids, each stays apart: a server that is put back
    /// can have the first and not the second.
    arrived: Vec<Attempt>,
    /// These can still arrive.
    open: Vec<Attempt>,
    /// The server went on without these.
    lost: Vec<Attempt>,
    /// A person decided about these records, and the server never got it.
    asked: BTreeSet<String>,
    /// The last upload may have failed because it was compressed.
    plain: bool,
}

/// An upload with its note.
pub(super) struct Staged {
    pub note: Vec<u8>,
    /// The id for the revision it makes, unless the server has no ids.
    pub next: Option<String>,
    /// Servers with ids can unpack an upload.
    pub gzip: bool,
}

impl Note {
    pub fn parse(bytes: Option<&[u8]>) -> Result<Self> {
        bytes.map_or_else(
            || Ok(Self::default()),
            |bytes| serde_json::from_slice(bytes).or_else(|_| before_ids(bytes)),
        )
    }

    pub fn fresh(&self) -> bool {
        self.fresh
    }

    pub fn judge(self, server: &History, remote: &Records) -> Verdict {
        let mut verdict = Verdict {
            fresh: self.fresh,
            restored: self.restored,
            ..Verdict::default()
        };
        let last = self.attempts.iter().map(|a| a.parent).max();
        for mut attempt in self.attempts {
            let mut fate = attempt.fate(server);
            if matches!(fate, Fate::Unknown) && Some(attempt.parent) < last {
                // The history no longer goes back that far. A later upload
                // was only made after this one had arrived.
                fate = Fate::Arrived;
            }
            verdict.plain = attempt.unanswered && matches!(fate, Fate::Lost | Fate::Open);
            match fate {
                Fate::Arrived | Fate::Unknown => {
                    // It was based on a review of everything before it.
                    verdict.asked.clear();
                    verdict.lost.clear();
                    if attempt.restored {
                        verdict.restored = None;
                    }
                    // Without ids, nothing can tell them apart later.
                    let settled = verdict.arrived.iter().any(|a| a.settled);
                    let unknown = matches!(fate, Fate::Unknown);
                    if unknown && !settled {
                        attempt.follows(&mut verdict.arrived);
                    }
                    if unknown {
                        verdict.asked = attempt.settle(remote);
                    }
                    if settled {
                        attempt.follows(&mut verdict.arrived);
                    }
                    verdict.arrived.push(attempt);
                }
                Fate::Lost => {
                    verdict.asked.extend(attempt.asked.iter().cloned());
                    verdict.lost.push(attempt);
                }
                Fate::Open => {
                    verdict.asked.extend(attempt.asked.iter().cloned());
                    verdict.open.push(attempt);
                }
            }
        }
        verdict.asked.extend(self.asked);
        verdict
    }

    /// The server has another history now, which never had any of these.
    pub fn abandon(self) -> Verdict {
        let attempts = self.attempts.into_iter().flat_map(|a| a.asked);
        Verdict {
            fresh: true,
            restored: self.restored,
            asked: attempts.chain(self.asked).collect(),
            ..Verdict::default()
        }
    }
}

/// An upload about to be sent, and what it was made from.
pub(super) struct Upload<'a> {
    pub server: &'a History,
    pub base: &'a Records,
    pub local: &'a Records,
    pub remote: &'a Records,
    pub next: &'a Records,
    pub asked: &'a [String],
}

impl Verdict {
    pub fn arrived(&self) -> bool {
        !self.arrived.is_empty()
    }

    /// Every record that arrived, as this device had it by then and as it was
    /// sent. A later upload only lists what is different for it.
    fn rows(&self) -> BTreeMap<&String, (Option<&Record>, Option<&Record>)> {
        let mut rows = BTreeMap::new();
        for attempt in &self.arrived {
            for (key, sent) in &attempt.sent {
                let had = attempt.had.get(key).unwrap_or(sent);
                rows.insert(key, (had.as_ref(), sent.as_ref()));
            }
        }
        rows
    }

    /// The first sync of a restored backup is a reviewed one.
    pub fn restored(&self) -> bool {
        self.restored.is_some()
    }

    pub fn unmoved(&mut self) {
        self.unmoved = true;
    }

    /// Put the baseline and this device's copy where a reply would have put
    /// them. Returns the records that need a person's answer.
    pub fn replay(
        &self,
        remote: &Records,
        base: &mut Cow<'_, Records>,
        local: &mut Cow<'_, Records>,
    ) -> BTreeSet<String> {
        fn set(records: &mut Cow<'_, Records>, key: &str, value: Option<&Record>) {
            if records.get(key) == value {
                return;
            }
            match value {
                Some(value) => records.to_mut().insert(key.to_owned(), value.clone()),
                None => records.to_mut().remove(key),
            };
        }
        let shown = local.clone();
        let mut asked = self.asked.clone();
        if !self.unmoved {
            asked.extend(self.restored.iter().flatten().cloned());
        }
        let rows = self.rows();
        let mut days = Vec::new();
        for (&key, &(had, sent)) in &rows {
            set(base, key, sent);
            let here = local.get(key);
            if here == remote.get(key) {
                // Both have the same now. This device may never have shown
                // what it sent, so don't ask about that.
                continue;
            }
            if took_back(sent, remote.get(key)) && (here != had || asked.contains(key)) {
                // That needs a question. What this device never showed isn't
                // part of its side.
                asked.insert(key.clone());
                continue;
            }
            if here == had {
                set(local, key, sent);
            } else if had != sent && here != sent {
                match rebase(had, here, sent) {
                    Some(value) => set(local, key, Some(&value)),
                    None if matches!(sent, Some(Record::Layout(_))) => days.push(key),
                    // A deletion, or another edit of the same thing.
                    None => _ = asked.insert(key.clone()),
                }
            }
        }
        if !days.is_empty() {
            let mut before = base.clone();
            for (key, (had, _)) in &rows {
                set(&mut before, key, *had);
            }
            let joined = meals::joined(&before, local, base, &asked);
            let now = meals::joined(&before, local, remote, &asked);
            for key in days {
                match joined.get(key) {
                    // What it added since can be in the upload as well. Then
                    // the server must still have that.
                    Some(value)
                        if base.get(key) != Some(value)
                            || base.get(key) == remote.get(key)
                            || (now.contains_key(key) && now.get(key) == remote.get(key)) =>
                    {
                        set(local, key, Some(value));
                    }
                    _ => _ = asked.insert(key.clone()),
                }
            }
        }
        for attempt in &self.lost {
            let back = |key: &&String| {
                // An upload that arrived can have more than this device showed.
                let base = base.get(*key);
                let before = rows.get(*key).map_or(base, |(had, _)| *had);
                attempt.came_back(key, base, before, local.get(*key), remote.get(*key))
            };
            asked.extend(attempt.sent.keys().filter(back).cloned());
        }
        // This device chose or deleted a template since, and the upload did the
        // opposite. A default never goes without its template.
        if let Some(Record::Default(key)) = local.get("default").cloned() {
            if !local.contains_key(&key) {
                if let Some(template) = shown.get(&key) {
                    set(local, &key, Some(template));
                    asked.insert(key);
                } else {
                    set(local, "default", None);
                    asked.insert("default".to_owned());
                }
            }
        }
        asked.retain(|key| local.get(key) != remote.get(key));
        asked
    }

    /// Make a note about this upload, to be saved before it leaves.
    pub fn stage(self, upload: &Upload<'_>) -> Result<Staged> {
        let ids = upload.server.known();
        let (mut sent, mut had) = (Changes::new(), Changes::new());
        let sides = [upload.local, upload.base, upload.remote];
        let rows = self.rows();
        let mut list = |key: &String, value: Option<&Record>| {
            let here = upload.local.get(key);
            let noted = rows.get(key).map_or(value, |(had, _)| *had);
            let changed = upload.remote.get(key) != value
                || (ids && (here != noted || upload.base.get(key) != value));
            if changed && !sent.contains_key(key) {
                sent.insert(key.clone(), value.cloned());
                if here != value {
                    had.insert(key.clone(), here.cloned());
                }
            }
        };
        for (key, value) in upload.next {
            list(key, Some(value));
        }
        for key in sides.iter().flat_map(|side| side.keys()) {
            if !upload.next.contains_key(key) {
                list(key, None);
            }
        }
        let mut attempt = Attempt {
            parent: upload.server.revision(),
            id: upload.server.newest().unwrap_or_default(),
            next: if ids {
                history::new_id()
            } else {
                String::new()
            },
            settled: false,
            unanswered: false,
            restored: self.restored.is_some(),
            sent,
            had,
            asked: upload.asked.iter().cloned().collect(),
        };
        let mut attempts = self.open;
        // The same again needs no new id. Whichever arrives, it's this one.
        let same = |old: &Attempt| {
            let unlisted = |key| upload.base.get(key);
            let said = |key| old.sent.get(key).map_or(unlisted(key), Option::as_ref);
            let mut keys = old.sent.keys().chain(attempt.sent.keys());
            keys.all(|key| said(key) == upload.next.get(key))
        };
        if let Some(i) = attempts.iter().position(same) {
            let old = attempts.remove(i);
            attempt.next = old.next;
            attempt.asked.extend(old.asked);
        }
        // An edit between two failed uploads makes another one. Each can be
        // as large as the diary, so don't keep them without end.
        attempts.drain(..attempts.len().saturating_sub(3));
        let next = ids.then(|| attempt.next.clone());
        attempts.push(attempt);
        // Syncs can fail for as long as they like, so join the oldest ones.
        let mut arrived = self.arrived;
        let mut apart = arrived.split_off(arrived.len().saturating_sub(8));
        if let Some(first) = apart.first_mut() {
            first.follows(&mut arrived);
        }
        attempts.splice(0..0, apart);
        let note = Note {
            fresh: self.fresh,
            restored: self.restored,
            asked: BTreeSet::new(),
            attempts,
        };
        Ok(Staged {
            note: serde_json::to_vec(&note)?,
            next,
            gzip: ids && !self.plain,
        })
    }

    /// What is left of the note after a sync without an upload. An upload
    /// that arrives later is news to this device, and undoes nothing here.
    pub fn completed(self) -> Result<Option<Vec<u8>>> {
        let mut attempts = self.open;
        for attempt in &mut attempts {
            attempt.had.clear();
            attempt.asked.clear();
        }
        let note = Note {
            attempts,
            ..Note::default()
        };
        let left = !note.attempts.is_empty();
        Ok(left.then(|| serde_json::to_vec(&note)).transpose()?)
    }
}

pub(super) fn read(db: &rusqlite::Connection, diary: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .query_row(
            "SELECT changes FROM sync_pending WHERE diary_id=?1",
            [diary],
            |r| r.get(0),
        )
        .optional()?)
}

pub(super) fn write(db: &rusqlite::Connection, diary: &str, note: Option<&[u8]>) -> Result<()> {
    if let Some(note) = note {
        db.execute(
            "INSERT INTO sync_pending(diary_id,changes) VALUES (?1,?2)
             ON CONFLICT(diary_id) DO UPDATE SET changes=excluded.changes",
            params![diary, note],
        )?;
    } else {
        db.execute("DELETE FROM sync_pending WHERE diary_id=?1", [diary])?;
    }
    Ok(())
}

/// A backup doesn't learn what the device sends after it. List what the server
/// didn't have yet, so that a person decides about it if the backup is ever
/// restored.
pub(super) fn mark(copy: &rusqlite::Connection) -> Result<()> {
    let synced: bool = copy.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='sync_diaries')",
        [],
        |row| row.get(0),
    )?;
    if !synced {
        return Ok(());
    }
    store::initialize(copy)?;
    let tx = Transaction::new_unchecked(copy, TransactionBehavior::Immediate)?;
    let diaries: Vec<String> = tx
        .prepare("SELECT diary_id FROM sync_diaries")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if diaries.is_empty() {
        return Ok(());
    }
    // Sync stops at a diary or a note it can't read. A backup never does.
    let local = store::read(&tx).ok();
    for diary in diaries {
        let Ok(mut note) = Note::parse(read(&tx, &diary)?.as_deref()) else {
            continue;
        };
        // A diary that was itself restored, and hasn't synced since, can have
        // lost one of those records in the meantime.
        let mut unsent = note.restored.take().unwrap_or_default();
        if let (Some(local), Ok(Some(base))) = (&local, super::baseline(&tx, &diary)) {
            let keys = local.keys().chain(base.records.keys());
            unsent.extend(
                keys.filter(|key| local.get(*key) != base.records.get(*key))
                    .cloned(),
            );
        }
        note.restored = Some(unsent);
        for attempt in &mut note.attempts {
            attempt.restored = false;
        }
        write(&tx, &diary, Some(&serde_json::to_vec(&note)?))?;
    }
    tx.commit()?;
    Ok(())
}

/// The server refused an upload, so it isn't on its way. Only remember what a
/// person decided for it.
pub(super) fn refused(
    db: &rusqlite::Connection,
    diary: &str,
    staged: &[u8],
    previous: Option<&[u8]>,
    asked: &[String],
) -> Result<()> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if read(&tx, diary)?.as_deref() == Some(staged) {
        let mut note = Note::parse(previous)?;
        note.asked.extend(asked.iter().cloned());
        let left = note.restored.is_some() || !note.attempts.is_empty() || !note.asked.is_empty();
        let bytes = left.then(|| serde_json::to_vec(&note)).transpose()?;
        write(&tx, diary, bytes.as_deref())?;
    }
    tx.commit()?;
    Ok(())
}

/// A compressed upload got no answer. If it never arrived either, the next one
/// goes out as it is, and only a failure of that one brings compression back.
pub(super) fn unanswered(db: &rusqlite::Connection, diary: &str, staged: &[u8]) -> Result<()> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if read(&tx, diary)?.as_deref() == Some(staged) {
        let mut note = Note::parse(Some(staged))?;
        if let Some(last) = note.attempts.last_mut() {
            last.unanswered = true;
        }
        write(&tx, diary, Some(&serde_json::to_vec(&note)?))?;
    }
    tx.commit()?;
    Ok(())
}

/// The note as it was before revisions had ids.
fn before_ids(bytes: &[u8]) -> Result<Note> {
    #[derive(Default, Deserialize)]
    struct Old {
        sent: Changes,
        #[serde(rename = "water")]
        inputs: Records,
    }
    #[derive(Deserialize)]
    struct Upload {
        parent: u64,
        #[serde(default)]
        confirmed: Old,
        #[serde(flatten)]
        attempt: Old,
    }
    let old: Upload = serde_json::from_slice(bytes)?;
    let attempt = |rows: Old, settled| Attempt {
        parent: old.parent,
        id: String::new(),
        next: String::new(),
        settled,
        unanswered: false,
        restored: false,
        sent: rows.sent,
        had: rows.inputs.into_iter().map(|(k, v)| (k, Some(v))).collect(),
        asked: BTreeSet::new(),
    };
    Ok(Note {
        attempts: vec![attempt(old.confirmed, true), attempt(old.attempt, false)],
        ..Note::default()
    })
}
