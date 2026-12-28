//! A loopback server that follows self-host/main.go, with the failures of a
//! real connection in front. NUTRITERM_TEST_SERVER=/path/to/nutriterm-sync
//! puts the same failures in front of that program instead.
use super::*;
use crate::sync::tests::unpacked;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fault {
    /// The download never arrives.
    NoDownload,
    /// Refused before the server saves anything.
    Busy,
    /// The connection ends before the server saves anything.
    Dropped,
    /// Saved, but the reply never arrives. A client that is killed between
    /// its upload and its local commit leaves the same two states behind.
    Lost,
    /// A proxy gave up on the request, and the server saves it later.
    Late,
    /// A server from before upload validators.
    NoTag,
    /// A proxy sent it a second time by itself. The first one was saved, and
    /// the client gets the answer to the second one.
    Twice,
}

impl Fault {
    pub(super) const ALL: [Fault; 7] = [
        Fault::NoDownload,
        Fault::Busy,
        Fault::Dropped,
        Fault::Lost,
        Fault::Late,
        Fault::NoTag,
        Fault::Twice,
    ];
}

struct Reply {
    status: u16,
    tag: Option<String>,
    body: Vec<u8>,
}

impl Reply {
    fn status(status: u16) -> Self {
        Self {
            status,
            tag: None,
            body: Vec::new(),
        }
    }
}

struct Upload {
    ticket: u64,
    made: usize,
    token: String,
    body: Vec<u8>,
    /// As it was sent, if the device compressed it.
    packed: Option<Vec<u8>>,
}

/// Every upload in order, with the exchange that sent it.
pub(super) struct Sent {
    pub ticket: u64,
    /// The clock when the device sent it, not when it arrived.
    pub made: usize,
    pub saved: bool,
    pub diary: Value,
}

/// The exchange waits at this point until the test lets it go on.
pub(super) struct Gate {
    pub method: &'static str,
    pub arrived: mpsc::Sender<bool>,
    pub release: mpsc::Receiver<()>,
}

struct Inner {
    backend: Backend,
    fault: Option<Fault>,
    refuse: Vec<u16>,
    drops_packed: bool,
    /// Which uploads came in compressed, including those it never answered.
    packed: Vec<bool>,
    gate: Option<Gate>,
    ticket: u64,
    late: Vec<Upload>,
    sent: Vec<Sent>,
    clock: Arc<AtomicUsize>,
    closed: bool,
}

pub(super) struct Server {
    pub url: String,
    /// Counts what people have done so far.
    pub clock: Arc<AtomicUsize>,
    inner: Arc<Mutex<Inner>>,
}

impl Server {
    pub(super) fn start() -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let url = format!("http://{}", listener.local_addr()?);
        let backend = match std::env::var_os("NUTRITERM_TEST_SERVER") {
            Some(path) => Backend::Program(Program::start(path.into(), None)?),
            None => Backend::Model(Model::default()),
        };
        let clock = Arc::new(AtomicUsize::new(0));
        let inner = Arc::new(Mutex::new(Inner {
            backend,
            fault: None,
            refuse: Vec::new(),
            drops_packed: false,
            packed: Vec::new(),
            gate: None,
            ticket: 0,
            late: Vec::new(),
            sent: Vec::new(),
            clock: clock.clone(),
            closed: false,
        }));
        let shared = inner.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if shared.lock().unwrap().closed {
                    break;
                }
                let (Ok(stream), shared) = (stream, shared.clone()) else {
                    break;
                };
                std::thread::spawn(move || serve(&stream, &shared));
            }
        });
        Ok(Self { url, clock, inner })
    }

    /// Names the next exchange and what goes wrong during it.
    pub(super) fn arm(&self, ticket: u64, fault: Option<Fault>, gate: Option<Gate>) {
        let mut inner = self.inner.lock().unwrap();
        (inner.ticket, inner.fault, inner.gate) = (ticket, fault, gate);
    }

    /// A proxy in front answers the next uploads with these.
    pub(super) fn refuse(&self, statuses: &[u16]) {
        self.inner.lock().unwrap().refuse = statuses.to_vec();
    }

    /// A proxy in front hangs up on every compressed upload from now on.
    pub(super) fn drop_packed(&self) {
        self.inner.lock().unwrap().drops_packed = true;
    }

    pub(super) fn take_packed(&self) -> Vec<bool> {
        std::mem::take(&mut self.inner.lock().unwrap().packed)
    }

    pub(super) fn pair(&self) -> Result<String> {
        self.inner.lock().unwrap().backend.pair()
    }

    pub(super) fn take_sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.inner.lock().unwrap().sent)
    }

    /// Uploads that were still on their way reach the server now.
    pub(super) fn deliver_late(&self) -> Result<usize> {
        let mut inner = self.inner.lock().unwrap();
        let late = std::mem::take(&mut inner.late);
        let count = late.len();
        for upload in late {
            inner.put(&upload, false)?;
        }
        Ok(count)
    }

    pub(super) fn diary(&self) -> Result<Value> {
        let file = self.inner.lock().unwrap().backend.file()?;
        Ok(serde_json::from_slice(&file)?)
    }

    pub(super) fn backup(&self) -> Result<Vec<u8>> {
        self.inner.lock().unwrap().backend.file()
    }

    /// A copied data folder or a machine snapshot, put back while the
    /// server was off. Unlike a restore it keeps the identity and the keys.
    pub(super) fn roll_back(&self, copy: &[u8]) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        inner.late.clear();
        match &mut inner.backend {
            Backend::Model(model) => model.file = copy.to_vec(),
            Backend::Program(program) => {
                std::fs::write(program.data.path().join("diary.json"), copy)?;
            }
        }
        Ok(())
    }

    /// Run a server from before revision ids, or update it again.
    pub(super) fn with_ids(&self, ids: bool) {
        if let Backend::Model(model) = &mut self.inner.lock().unwrap().backend {
            model.ids = ids;
        }
    }

    pub(super) fn restore(&self, backup: &[u8]) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        inner.late.clear();
        inner.backend.restore(backup)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.closed = true;
        }
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

impl Inner {
    fn put(&mut self, upload: &Upload, ack: bool) -> Result<Reply> {
        let reply = self.backend.put(upload, ack)?;
        self.note(upload, reply.status == 200)?;
        Ok(reply)
    }

    fn note(&mut self, upload: &Upload, saved: bool) -> Result<()> {
        let diary = if saved {
            serde_json::from_slice(&self.backend.file()?)?
        } else {
            serde_json::from_slice(&upload.body)?
        };
        let (ticket, made) = (upload.ticket, upload.made);
        self.sent.push(Sent {
            ticket,
            made,
            saved,
            diary,
        });
        Ok(())
    }
}

fn serve(stream: &TcpStream, shared: &Mutex<Inner>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut input = BufReader::new(stream);
    let (mut first, mut headers) = (String::new(), HashMap::new());
    input.read_line(&mut first)?;
    let put = first.starts_with("PUT ");
    if !first.starts_with(if put {
        "PUT /v1/diary "
    } else {
        "GET /v1/diary "
    }) {
        return Ok(());
    }
    for line in input.by_ref().lines() {
        let line = line?;
        let Some((name, value)) = line.split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let size = headers
        .get("content-length")
        .map_or(Ok(0), |n| n.parse::<usize>())?;
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    let method = if put { "PUT" } else { "GET" };
    // Another device can complete a whole sync at the gate. Read what was
    // planned for this request first.
    let (ticket, made, fault, gate) = {
        let mut inner = shared.lock().unwrap();
        let fault = inner
            .fault
            .take_if(|fault| put != (*fault == Fault::NoDownload));
        let gate = inner.gate.take_if(|gate| gate.method == method);
        (
            inner.ticket,
            inner.clock.load(Ordering::SeqCst),
            fault,
            gate,
        )
    };
    if let Some(gate) = gate {
        gate.arrived.send(true)?;
        gate.release.recv_timeout(Duration::from_secs(60))?;
    }
    let token = headers
        .get("authorization")
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or_default()
        .to_owned();
    let gzip = headers.get("content-encoding").is_some_and(|v| v == "gzip");
    let mut inner = shared.lock().unwrap();
    if put {
        inner.packed.push(gzip);
    }
    if gzip && inner.drops_packed {
        return Ok(());
    }
    let reply = if put && !inner.refuse.is_empty() {
        Reply::status(inner.refuse.remove(0))
    } else if put {
        let upload = Upload {
            ticket,
            made,
            token,
            packed: gzip.then(|| body.clone()),
            body: unpacked(gzip, body)?,
        };
        if matches!(fault, Some(Fault::Busy | Fault::Dropped | Fault::Late)) {
            inner.note(&upload, false)?;
        }
        match fault {
            Some(Fault::Busy) => Reply::status(503),
            Some(Fault::Dropped) => return Ok(()),
            Some(Fault::Late) => {
                inner.late.push(upload);
                return Ok(());
            }
            Some(Fault::Lost) => {
                inner.put(&upload, true)?;
                return Ok(());
            }
            Some(Fault::Twice) => {
                inner.put(&upload, true)?;
                inner.backend.put(&upload, true)?
            }
            _ => inner.put(
                &upload,
                fault.is_none() && headers.contains_key("nutriterm-ack"),
            )?,
        }
    } else if fault.is_some() {
        return Ok(());
    } else {
        let known = headers.get("if-none-match").map(String::as_str);
        let ids = headers.get("nutriterm-history").is_some_and(|v| v == "ids");
        inner.backend.get(&token, known, ids)?
    };
    drop(inner);
    let mut output = stream;
    write!(
        output,
        "HTTP/1.1 {} Test\r\nConnection: close\r\nContent-Length: {}\r\n",
        reply.status,
        reply.body.len()
    )?;
    if let Some(tag) = reply.tag {
        write!(output, "ETag: {tag}\r\n")?;
    }
    output.write_all(b"\r\n")?;
    output.write_all(&reply.body)?;
    Ok(())
}

enum Backend {
    Model(Model),
    Program(Program),
}

impl Backend {
    fn pair(&mut self) -> Result<String> {
        match self {
            Self::Model(model) => {
                let token = format!("{}{}", new_uuid(), new_uuid());
                let token = token.replace('-', "");
                model.tokens.insert(token.clone());
                Ok(token)
            }
            Self::Program(program) => program.pair(),
        }
    }

    fn file(&self) -> Result<Vec<u8>> {
        match self {
            Self::Model(model) => Ok(model.file.clone()),
            Self::Program(program) => Ok(std::fs::read(program.data.path().join("diary.json"))?),
        }
    }

    fn get(&self, token: &str, known: Option<&str>, ids: bool) -> Result<Reply> {
        let headers = [
            known.map(|tag| ("If-None-Match", tag)),
            ids.then_some(("Nutriterm-History", "ids")),
        ];
        match self {
            Self::Model(model) => model.get(token, known, ids),
            Self::Program(program) => program.request("GET", token, &headers, &[]),
        }
    }

    fn put(&mut self, upload: &Upload, ack: bool) -> Result<Reply> {
        let Upload {
            token,
            body,
            packed,
            ..
        } = upload;
        let headers = [
            ack.then_some(("Nutriterm-Ack", "etag")),
            packed.is_some().then_some(("Content-Encoding", "gzip")),
        ];
        match self {
            Self::Model(model) => model.put(token, body, ack),
            Self::Program(program) => {
                program.request("PUT", token, &headers, packed.as_ref().unwrap_or(body))
            }
        }
    }

    // Documented as a restore into an empty data folder, then pairing again.
    fn restore(&mut self, backup: &[u8]) -> Result<()> {
        match self {
            Self::Model(model) => {
                let old: Value = serde_json::from_slice(backup)?;
                let ids = model.ids;
                *model = Model::with(&old["schema"], old["records"].clone());
                model.ids = ids;
            }
            Self::Program(program) => {
                *program = Program::start(program.path.clone(), Some(backup))?;
            }
        }
        Ok(())
    }
}

struct Model {
    tokens: HashSet<String>,
    file: Vec<u8>,
    ids: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self::with(&Value::Null, json!({}))
    }
}

impl Model {
    fn with(schema: &Value, records: Value) -> Self {
        let mut diary = json!({"diary_id":new_uuid().to_string(),"revision":0,"records":records});
        if !schema.is_null() {
            diary["schema"] = schema.clone();
        }
        Self {
            tokens: HashSet::new(),
            file: diary.to_string().into_bytes(),
            ids: true,
        }
    }

    fn tag(&self, ids: bool) -> String {
        let hash = Sha256::new()
            .chain_update(&self.file)
            .chain_update([u8::from(ids)]);
        format!("W/\"{:x}\"", hash.finalize())
    }

    fn get(&self, token: &str, known: Option<&str>, ids: bool) -> Result<Reply> {
        if !self.tokens.contains(token) {
            return Ok(Reply::status(401));
        }
        let ids = ids && self.ids;
        let tag = self.tag(ids);
        let same = known == Some(tag.as_str());
        let mut diary: Value = serde_json::from_slice(&self.file)?;
        let history = diary.as_object_mut().context("diary")?.remove("history");
        if ids {
            diary["history"] = history.unwrap_or_else(|| json!([]));
        }
        Ok(Reply {
            status: if same { 304 } else { 200 },
            tag: Some(tag),
            body: if same {
                Vec::new()
            } else {
                diary.to_string().into_bytes()
            },
        })
    }

    fn put(&mut self, token: &str, body: &[u8], ack: bool) -> Result<Reply> {
        if !self.tokens.contains(token) {
            return Ok(Reply::status(401));
        }
        let mut next: Value = serde_json::from_slice(body)?;
        let mut saved: Value = serde_json::from_slice(&self.file)?;
        let schema = |v: &Value| v["schema"].as_u64().unwrap_or(0);
        let fields = next.as_object_mut().context("upload")?;
        let (parent, made) = (fields.remove("parent"), fields.remove("next"));
        let known = |id: &Value| id.as_str().is_some_and(|id| id.len() == 16);
        if fields.contains_key("history")
            || [&parent, &made]
                .into_iter()
                .flatten()
                .any(|id| !self.ids || !known(id))
        {
            return Ok(Reply::status(400));
        }
        let mut history = match saved["history"].take() {
            Value::Array(list) => list,
            _ => Vec::new(),
        };
        if next["diary_id"] != saved["diary_id"]
            || next["revision"] != saved["revision"]
            || schema(&next) < schema(&saved)
            || (parent.is_some() || made.is_some()) && parent.as_ref() != history.last()
        {
            return Ok(Reply::status(409));
        }
        if made.as_ref().is_some_and(|id| history.contains(id)) {
            return Ok(Reply::status(400));
        }
        let revision = next["revision"].as_u64().context("revision")? + 1;
        next["revision"] = json!(revision);
        let ids = made.is_some();
        if self.ids {
            history.push(made.unwrap_or_else(|| json!(history::new_id())));
            next["history"] = Value::Array(history);
        }
        self.file = next.to_string().into_bytes();
        let mut reply = json!({"revision":revision,"diary_id":next["diary_id"]});
        if ack {
            reply["etag"] = json!(self.tag(ids));
        }
        Ok(Reply {
            status: 200,
            tag: None,
            body: reply.to_string().into_bytes(),
        })
    }
}

struct Program {
    path: PathBuf,
    data: tempfile::TempDir,
    address: String,
    child: Child,
    devices: usize,
}

impl Program {
    fn command(path: &Path, data: &Path, address: &str) -> Command {
        let mut command = Command::new(path);
        command
            .env("NUTRITERM_SYNC_DATA", data)
            .env("NUTRITERM_SYNC_LISTEN", address);
        command
    }

    fn start(path: PathBuf, backup: Option<&[u8]>) -> Result<Self> {
        let data = tempfile::tempdir()?;
        let address = TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .to_string();
        if let Some(backup) = backup {
            let file = data.path().join("backup.json");
            std::fs::write(&file, backup)?;
            ensure!(Self::command(&path, data.path(), &address)
                .arg("restore")
                .arg(&file)
                .status()?
                .success());
        }
        let child = Self::command(&path, data.path(), &address)
            .arg("serve")
            .stderr(Stdio::null())
            .spawn()?;
        for _ in 0..1000 {
            if TcpStream::connect(&address).is_ok() {
                return Ok(Self {
                    path,
                    data,
                    address,
                    child,
                    devices: 0,
                });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        anyhow::bail!("The test server did not start")
    }

    fn pair(&mut self) -> Result<String> {
        self.devices += 1;
        let file = self.data.path().join(format!("device-{}", self.devices));
        ensure!(Self::command(&self.path, self.data.path(), &self.address)
            .args(["pair", &format!("device-{}", self.devices)])
            .arg(&file)
            .status()?
            .success());
        Ok(std::fs::read_to_string(file)?.trim().to_owned())
    }

    fn request(
        &self,
        method: &str,
        token: &str,
        headers: &[Option<(&str, &str)>],
        body: &[u8],
    ) -> Result<Reply> {
        let mut stream = TcpStream::connect(&self.address)?;
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        let mut head = format!(
            "{method} /v1/diary HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n",
            self.address,
            body.len()
        );
        for (name, value) in headers.iter().flatten() {
            head += &format!("{name}: {value}\r\n");
        }
        stream.write_all((head + "\r\n").as_bytes())?;
        stream.write_all(body)?;
        let mut input = BufReader::new(stream);
        let mut line = String::new();
        input.read_line(&mut line)?;
        let mut reply = Reply::status(line.split(' ').nth(1).context("status")?.parse()?);
        let mut chunked = false;
        for line in input.by_ref().lines() {
            let line = line?;
            let Some((name, value)) = line.split_once(':') else {
                break;
            };
            match name.to_ascii_lowercase().as_str() {
                "etag" => reply.tag = Some(value.trim().to_owned()),
                "transfer-encoding" => chunked = true,
                _ => (),
            }
        }
        if chunked {
            loop {
                let mut size = String::new();
                input.read_line(&mut size)?;
                let size = usize::from_str_radix(size.trim(), 16)?;
                let mut part = vec![0; size + 2];
                input.read_exact(&mut part)?;
                if size == 0 {
                    break;
                }
                reply.body.extend_from_slice(&part[..size]);
            }
        } else {
            input.read_to_end(&mut reply.body)?;
        }
        Ok(reply)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
