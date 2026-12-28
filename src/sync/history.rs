//! Every revision of a server's diary has a random id. By number alone, a
//! device can't tell that the server was put back to an older copy and went on
//! differently, or whose upload made a revision.
use super::State;

/// How many revisions back a server can name.
const KEPT: usize = 1000;

/// The ids of the newest revisions, oldest first. The last one belongs to
/// `revision`. A server from before ids has none at all, and an empty list
/// means that no revision has one yet.
pub(super) struct History {
    revision: u64,
    ids: Option<Vec<String>>,
}

pub(super) fn new_id() -> String {
    // The version bits of a random UUID are fixed in the first half only.
    let (a, b) = super::new_uuid().as_u64_pair();
    format!("{:016x}", a ^ b)
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl History {
    pub fn received(revision: u64, ids: Option<Vec<String>>) -> Option<Self> {
        let list = ids.as_deref().unwrap_or_default();
        (list.len() <= KEPT && list.iter().all(|id| valid(id))).then_some(Self { revision, ids })
    }

    /// The server still has the revision that this device synced last.
    pub fn unchanged(base: &State) -> Self {
        let ids = base.id.as_deref().map(|id| match id {
            "" => Vec::new(),
            id => vec![id.to_owned()],
        });
        Self {
            revision: base.revision,
            ids,
        }
    }

    /// What a baseline remembers: nothing about a server without ids, and an
    /// empty text for a revision without one.
    pub fn newest(&self) -> Option<String> {
        let ids = self.ids.as_ref()?;
        Some(ids.last().cloned().unwrap_or_default())
    }

    pub fn known(&self) -> bool {
        self.ids.is_some()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn id(&self, revision: u64) -> Option<&str> {
        let ids = self.ids.as_deref()?;
        let back = usize::try_from(self.revision.checked_sub(revision)?).ok()?;
        let index = ids.len().checked_sub(back.checked_add(1)?)?;
        Some(&ids[index])
    }

    /// Whether the server's diary grew out of the one this device has synced.
    pub fn continues(&self, base: &State, remote: &State) -> bool {
        if remote.revision <= base.revision {
            // One revision never has two contents.
            if remote.revision < base.revision || remote.records != base.records {
                return false;
            }
        }
        match (base.id.as_deref(), self.id(base.revision)) {
            (Some(then), Some(now)) => then == now,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(revision: u64, id: Option<&str>) -> State {
        State {
            diary_id: String::new(),
            revision,
            schema: 3,
            id: id.map(str::to_owned),
            records: Default::default(),
        }
    }

    fn history(revision: u64, ids: &[u64]) -> History {
        let ids = ids.iter().map(|n| format!("{n:016x}")).collect();
        History::received(revision, Some(ids)).unwrap()
    }

    #[test]
    fn ids_belong_to_the_newest_revisions() {
        let server = history(9, &[7, 8, 9]);
        assert_eq!(server.id(9), Some("0000000000000009"));
        assert_eq!(server.id(7), Some("0000000000000007"));
        for unknown in [0, 6, 10, u64::MAX] {
            assert_eq!(server.id(unknown), None);
        }
        assert_eq!(server.newest().as_deref(), server.id(9));
        assert_eq!(history(9, &[]).id(9), None);
        assert_eq!(history(9, &[]).newest().as_deref(), Some(""));
        for bad in ["", "123", "00000000000000A1", "000000000000000g"] {
            assert!(History::received(1, Some(vec![bad.into()])).is_none());
        }
        assert!(History::received(2000, Some(vec![new_id(); KEPT + 1])).is_none());
        assert!(valid(&new_id()) && new_id() != new_id());
    }

    #[test]
    fn another_history_is_recognized() {
        let server = history(9, &[7, 8, 9]);
        let same = |revision, id| server.continues(&state(revision, id), &state(9, None));
        assert!(same(8, Some("0000000000000008")));
        assert!(!same(8, Some("0000000000000001")));
        // The server had ids when this device synced, but not yet for that
        // revision. One that has an id was made again.
        assert!(!same(8, Some("")));
        // Too long ago, or synced before there were ids.
        assert!(same(5, Some("0000000000000001")));
        assert!(same(8, None));
        assert!(!same(10, Some("0000000000000008")));
        let old = History::unchanged(&state(4, None));
        assert!(!old.known() && old.newest().is_none());
        assert!(History::unchanged(&state(4, Some(""))).known());
    }
}
