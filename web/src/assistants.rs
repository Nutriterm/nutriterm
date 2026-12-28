//! `/mcp`, where an assistant uses the diary with a key of its own. Without a
//! key the address doesn't exist. A key opens nothing else here, and neither
//! the browser key nor a browser's session opens this. Only a signed-in
//! browser makes or revokes one.
use crate::auth::random_token;
use anyhow::{bail, ensure, Context, Result};
use axum::{
    body,
    extract::Request,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use nutriterm::{
    barcode_library::Library,
    db::Database,
    food_facts,
    mcp::{self, Code, Message, Tools},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

const FILE: &str = "web-assistants.json";
const PREFIX: &str = "nutriterm_mcp_";
const MOST_KEYS: usize = 20;
/// Requests one key may have on their way at once.
const AT_ONCE: usize = 8;

/// The key itself is shown once and kept nowhere, only its hash.
#[derive(Clone, Deserialize, Serialize)]
struct Key {
    id: String,
    name: String,
    write: bool,
    created: String,
    sha256: String,
}

#[derive(Deserialize, Serialize)]
struct Saved {
    /// Minutes ahead of UTC where the person is. A container keeps UTC, and
    /// "today" has to be theirs.
    utc_offset: i32,
    keys: Vec<Key>,
}

struct Assistant {
    key: Key,
    revoked: AtomicBool,
    room: Arc<Semaphore>,
    /// Undo belongs to a connection, so each assistant has its own.
    tools: Mutex<Option<Tools>>,
}

impl Assistant {
    fn new(key: Key) -> Arc<Self> {
        Arc::new(Self {
            key,
            revoked: AtomicBool::new(false),
            room: Arc::new(Semaphore::new(AT_ONCE)),
            tools: Mutex::new(None),
        })
    }

    fn revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }

    /// A connection that failed halfway isn't used again.
    fn tools(&self) -> MutexGuard<'_, Option<Tools>> {
        self.tools.lock().unwrap_or_else(|error| {
            let mut tools = error.into_inner();
            *tools = None;
            self.tools.clear_poison();
            tools
        })
    }
}

pub struct Assistants {
    dir: PathBuf,
    barcodes: Arc<Library>,
    utc_offset: Arc<AtomicI32>,
    /// Nothing while the file can't be read, which opens the diary to nobody.
    all: Mutex<Option<Vec<Arc<Assistant>>>>,
}

fn read(path: &Path) -> Result<Saved> {
    match fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Saved {
            utc_offset: 0,
            keys: Vec::new(),
        }),
        file => Ok(serde_json::from_slice(&file?)?),
    }
}

impl Assistants {
    pub fn open(dir: &Path, barcodes: Arc<Library>) -> Self {
        let saved = read(&dir.join(FILE)).ok();
        let utc_offset = saved.as_ref().map_or(0, |saved| saved.utc_offset);
        Self {
            dir: dir.to_owned(),
            barcodes,
            utc_offset: Arc::new(AtomicI32::new(utc_offset)),
            all: Mutex::new(
                saved.map(|saved| saved.keys.into_iter().map(Assistant::new).collect()),
            ),
        }
    }

    fn all(&self) -> MutexGuard<'_, Option<Vec<Arc<Assistant>>>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, keys: &[&Key]) -> Result<()> {
        let saved = json!({
            "utc_offset": self.utc_offset.load(Ordering::Relaxed), "keys": keys,
        });
        // A temporary file is only readable by its owner.
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        file.write_all(&serde_json::to_vec_pretty(&saved)?)?;
        file.as_file().sync_all()?;
        file.persist(self.dir.join(FILE))?;
        fs::File::open(&self.dir)?.sync_all()?;
        Ok(())
    }

    /// A browser says at sign-in what its clock reads.
    pub fn set_utc_offset(&self, minutes: i32) {
        let known = (-24 * 60..=24 * 60).contains(&minutes);
        if !known || self.utc_offset.swap(minutes, Ordering::Relaxed) == minutes {
            return;
        }
        let all = self.all();
        if let Some(all) = all.as_ref().filter(|all| !all.is_empty()) {
            // Without it, a restart uses the last one until someone signs in.
            let _ = self.save(&all.iter().map(|one| &one.key).collect::<Vec<_>>());
        }
    }

    /// The signed-in browser's side.
    pub fn call(&self, method: &str, args: &Value) -> Result<Value> {
        let mut all = self.all();
        let all = all
            .as_mut()
            .with_context(|| format!("Couldn’t read {FILE} on the host."))?;
        let mut answer = json!({});
        match method {
            "assistantKeys" => {}
            "assistantCreate" => {
                let name = args[0].as_str().unwrap_or_default().trim();
                ensure!(
                    (1..=60).contains(&name.chars().count()) && !name.contains(char::is_control),
                    "Enter a name of up to 60 characters."
                );
                let write = args[1].as_bool().context("Choose what it can do.")?;
                ensure!(all.len() < MOST_KEYS, "Revoke a key you don’t use first.");
                let secret = format!("{PREFIX}{}", random_token()?);
                let mut id = random_token()?;
                id.truncate(16);
                let today = mcp::today_at(self.utc_offset.load(Ordering::Relaxed));
                let key = Key {
                    id,
                    name: name.to_owned(),
                    write,
                    created: today.to_string(),
                    sha256: hash(&secret),
                };
                let mut keys: Vec<_> = all.iter().map(|one| &one.key).collect();
                keys.push(&key);
                self.save(&keys).ok().context("Couldn’t save the key.")?;
                all.push(Assistant::new(key));
                answer["key"] = json!(secret);
            }
            "assistantRevoke" => {
                let id = args[0].as_str().unwrap_or_default();
                if let Some(at) = all.iter().position(|one| one.key.id == id) {
                    // It stops now, whether or not the file can be saved.
                    all[at].revoked.store(true, Ordering::SeqCst);
                    let others = all.iter().filter(|one| one.key.id != id);
                    self.save(&others.map(|one| &one.key).collect::<Vec<_>>())
                        .ok()
                        .context(
                            "Stopped until the host restarts, but couldn’t save that. Try again.",
                        )?;
                    all.remove(at);
                }
            }
            _ => bail!("Unsupported action."),
        }
        let keys = all.iter().map(|one| {
            let Key {
                id,
                name,
                write,
                created,
                ..
            } = &one.key;
            json!({"id": id, "name": name, "write": write, "created": created})
        });
        answer["keys"] = keys.collect();
        Ok(answer)
    }

    fn find(&self, headers: &HeaderMap) -> Result<Arc<Assistant>, StatusCode> {
        let all = self.all().clone().unwrap_or_default();
        if all.iter().all(|one| one.revoked()) {
            return Err(StatusCode::NOT_FOUND);
        }
        let given = headers.get(header::AUTHORIZATION);
        let given = given
            .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
            .filter(|key| key.starts_with(PREFIX))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let given = hash(given);
        let mut found = None;
        for one in all {
            if bool::from(one.key.sha256.as_bytes().ct_eq(given.as_bytes())) && !one.revoked() {
                found = Some(one);
            }
        }
        found.ok_or(StatusCode::UNAUTHORIZED)
    }

    fn tools(&self, write: bool) -> Result<Tools> {
        let db = Database::open(Some(&self.dir))?;
        let offset = self.utc_offset.clone();
        let today = move || mcp::today_at(offset.load(Ordering::Relaxed));
        let dir = self.dir.clone();
        let look_up = mcp::packages(Some(self.barcodes.clone()), move |code| {
            food_facts::Client::Web.call(&dir, "barcodeOnlineLookup", &json!([code, "always"]))
        });
        Tools::new(db, write, today, look_up)
    }

    fn answer(
        &self,
        assistant: &Assistant,
        request: &mcp::Request,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value, mcp::Error> {
        request.answer(assistant.key.write, |name, args| {
            let mut tools = assistant.tools();
            // Either may have happened while it waited for the one before.
            if cancelled() || assistant.revoked() {
                return Err("Cancelled.".into());
            }
            if tools.is_none() {
                let opened = self.tools(assistant.key.write);
                *tools = Some(opened.map_err(|_| "The diary couldn’t be opened.")?);
            }
            let tools = tools.as_mut().ok_or("The diary couldn’t be opened.")?;
            tools.call(name, &args)
        })
    }
}

fn hash(key: &str) -> String {
    format!("{:x}", Sha256::digest(key))
}

fn denied(status: StatusCode) -> Response {
    let mut reply = status.into_response();
    if status == StatusCode::UNAUTHORIZED {
        let scheme = HeaderValue::from_static("Bearer");
        reply.headers_mut().insert(header::WWW_AUTHENTICATE, scheme);
    }
    reply
}

/// One message in, one JSON answer out. There are no sessions and no streams.
pub async fn serve(all: Arc<Assistants>, request: Request) -> Response {
    // Only a known key gets to send anything long.
    let (parts, content) = request.into_parts();
    let assistant = match all.find(&parts.headers) {
        Ok(assistant) => assistant,
        Err(status) => return denied(status),
    };
    let Ok(room) = assistant.room.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let kind = parts.headers.get(header::CONTENT_TYPE);
    let kind = kind.and_then(|kind| kind.to_str().ok()?.split(';').next());
    if !kind.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json")) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let Ok(content) = body::to_bytes(content, mcp::LARGEST_MESSAGE).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let request = match mcp::read(&content) {
        Ok(Message::Request(request)) => request,
        Ok(Message::Notification { .. }) => return StatusCode::ACCEPTED.into_response(),
        Err(reply) => return (StatusCode::BAD_REQUEST, Json(reply)).into_response(),
    };
    if let Err(error) = check_headers(&parts.headers, &request) {
        let reply = Json(error.reply(Some(&request.id)));
        return (StatusCode::BAD_REQUEST, reply).into_response();
    }
    // This goes when the assistant hangs up, which cancels what still waits.
    let waiting = Arc::new(());
    let gone = Arc::downgrade(&waiting);
    let done = tokio::task::spawn_blocking(move || {
        let _room = room;
        let result = all.answer(&assistant, &request, || gone.strong_count() == 0);
        if assistant.revoked() {
            assistant.tools().take();
            return denied(StatusCode::UNAUTHORIZED);
        }
        match result {
            Ok(reply) => Json(reply).into_response(),
            Err(error) => {
                let status = match error.code {
                    // The older revisions put errors in an ordinary reply.
                    _ if request.version().is_none() => StatusCode::OK,
                    Code::Method => StatusCode::NOT_FOUND,
                    _ => StatusCode::BAD_REQUEST,
                };
                (status, Json(error.reply(Some(&request.id)))).into_response()
            }
        }
    })
    .await;
    drop(waiting);
    done.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The current revision repeats parts of the message in headers, which have to
/// agree. The older ones name at most their version.
fn check_headers(headers: &HeaderMap, request: &mcp::Request) -> Result<(), mcp::Error> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let mismatch = |name: &str| {
        let text = format!("Header mismatch: {name} is missing or differs from the body");
        Err(mcp::Error::new(Code::Header, text))
    };
    let named = header("mcp-protocol-version");
    let Some(asked) = request.version() else {
        return match named {
            Some(mcp::MODERN) => mismatch("MCP-Protocol-Version"),
            Some(other) if !mcp::LEGACY.contains(&other) => Err(mcp::Error::version(other)),
            _ => Ok(()),
        };
    };
    if named != Some(asked) {
        return mismatch("MCP-Protocol-Version");
    }
    if asked != mcp::MODERN {
        return Err(mcp::Error::version(asked));
    }
    if header("mcp-method") != Some(&request.method) {
        return mismatch("Mcp-Method");
    }
    if request.method == "tools/call" {
        let name = request.params.get("name").and_then(Value::as_str);
        let name = name.unwrap_or_default();
        let given = header("mcp-name").unwrap_or_default();
        if given != name && given != format!("=?base64?{}?=", base64(name.as_bytes())) {
            return mismatch("Mcp-Name");
        }
    }
    Ok(())
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for part in bytes.chunks(3) {
        let byte = |at: usize| u32::from(part.get(at).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for digit in 0..4 {
            let value = bits >> (18 - 6 * digit) & 63;
            text.push(if digit > part.len() {
                '='
            } else {
                char::from(DIGITS[value as usize])
            });
        }
    }
    text
}

#[cfg(test)]
mod tests;
