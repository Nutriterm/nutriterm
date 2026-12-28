//! Every id in a run comes from its seed, or the same seed could end
//! differently the next time. Records are sorted by id.
use super::Rng;
use rusqlite::{functions::FunctionFlags, Connection};
use std::cell::RefCell;
use uuid::Uuid;

thread_local!(static IDS: RefCell<Option<Rng>> = const { RefCell::new(None) });

/// This thread's ids come from a seed until it is dropped.
pub(super) struct Seeded(Option<Rng>);

impl Seeded {
    pub(super) fn new(seed: u64) -> Self {
        Self(IDS.replace(Some(Rng::new(seed))))
    }
}

impl Drop for Seeded {
    fn drop(&mut self) {
        IDS.set(self.0.take());
    }
}

fn random() -> u64 {
    let next = IDS.with_borrow_mut(|ids| ids.as_mut().map(Rng::next));
    next.unwrap_or_else(|| Uuid::new_v4().as_u64_pair().0)
}

/// Other tests on other threads still get random ids.
pub(in crate::sync) fn uuid() -> Uuid {
    let bytes = (u128::from(random()) << 64) | u128::from(random());
    uuid::Builder::from_random_bytes(bytes.to_be_bytes()).into_uuid()
}

/// A trigger makes the ids of new rows with these two.
pub(super) fn connect(db: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS;
    db.create_scalar_function("random", 0, flags, |_| Ok(random() as i64))?;
    db.create_scalar_function("randomblob", 1, flags, |context| {
        let count: u32 = context.get(0)?;
        Ok((0..count).map(|_| random() as u8).collect::<Vec<_>>())
    })
}
