//! Food searches on a thread of their own. In a very large optional catalog
//! some take longer than the next key, which must not wait for them.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::db::Database;

/// Most answers are ready by then, and show in the same frame as the key.
const SAME_FRAME: Duration = Duration::from_millis(8);

pub(super) type Foods = Vec<(i64, String, Option<String>)>;

struct Question {
    /// The last key of the text. An answer to an earlier one is thrown away.
    typed_at: Instant,
    text: String,
    limit: usize,
    diary: PathBuf,
}

type Answer = (Instant, Option<Foods>);

#[derive(Default)]
pub(super) struct SearchThread {
    running: Option<(Sender<Question>, Receiver<Answer>)>,
    asked: Option<Instant>,
}

impl SearchThread {
    /// The foods for the text whose last key was typed at `typed_at`, or
    /// `None` while the search for them runs. Call it again then.
    pub(super) fn search(
        &mut self,
        db: &Database,
        typed_at: Instant,
        text: &str,
        limit: usize,
    ) -> Option<Foods> {
        let here = || Some(db.search_foods(text, limit));
        // A diary in memory has no file for another connection to read.
        let Some(diary) = db.conn().path().filter(|path| !path.is_empty()) else {
            return here();
        };
        let (ask, answers) = self.running.get_or_insert_with(|| start(read_foods));
        let mut until = Instant::now();
        if self.asked != Some(typed_at) {
            self.asked = Some(typed_at);
            until += SAME_FRAME;
            // If the thread is gone, so are its answers below.
            let _ = ask.send(Question {
                typed_at,
                text: text.to_owned(),
                limit,
                diary: Path::new(diary).to_owned(),
            });
        }
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok((at, foods)) if at == typed_at => return foods.or_else(here),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.running = None;
                    return here();
                }
            }
        }
    }
}

/// Nothing waits for the thread to end. It does when the app drops its side.
fn start(
    search: impl Fn(&Question) -> Option<Foods> + Send + 'static,
) -> (Sender<Question>, Receiver<Answer>) {
    let (ask, questions) = channel::<Question>();
    let (answer, answers) = channel();
    std::thread::spawn(move || {
        while let Ok(mut question) = questions.recv() {
            // Only the latest text is still in the search box.
            while let Ok(newer) = questions.try_recv() {
                question = newer;
            }
            if answer.send((question.typed_at, search(&question))).is_err() {
                return;
            }
        }
    });
    (ask, answers)
}

/// With a connection for each search, the app's own is the last one to close,
/// which leaves the whole diary in its one file.
fn read_foods(question: &Question) -> Option<Foods> {
    let diary = Database::open_reader(&question.diary).ok()?;
    Some(diary.search_foods(&question.text, question.limit))
}

#[cfg(test)]
mod tests;
