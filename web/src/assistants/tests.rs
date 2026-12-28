use super::*;
use axum::body::Body;
use nutriterm::food::DEFAULT_MEALS;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;
use tempfile::TempDir;

struct Host {
    dir: TempDir,
    all: Arc<Assistants>,
}

fn open(dir: &Path) -> Arc<Assistants> {
    Arc::new(Assistants::open(dir, Arc::new(Library::new(dir, false))))
}

/// A host whose diary has one food of its own.
fn host() -> Result<Host> {
    let dir = tempfile::tempdir()?;
    let db = Database::open(Some(&dir.path().to_path_buf()))?;
    let source = db.get_or_create_source("sr_legacy", "USDA SR Legacy", None)?;
    db.create_custom_food("Garlic soup", 52., 1.5, 6., 2.)?;
    db.conn().execute(
        "INSERT INTO foods (id,description,source_id,source_food_id) VALUES (9,'Rice',?1,9)",
        [source],
    )?;
    let all = open(dir.path());
    Ok(Host { dir, all })
}

impl Host {
    fn create(&self, name: &str, write: bool) -> Result<String> {
        let made = self.all.call("assistantCreate", &json!([name, write]))?;
        Ok(made["key"].as_str().context("no key")?.to_owned())
    }

    fn revoke(&self, name: &str) -> Result<Value> {
        let listed = self.all.call("assistantKeys", &json!([]))?;
        let keys = listed["keys"].as_array().context("no keys")?;
        let key = keys
            .iter()
            .find(|key| key["name"] == name)
            .context("no such key")?;
        self.all.call("assistantRevoke", &json!([key["id"]]))
    }

    fn water(&self) -> Result<i64> {
        let db = Database::open(Some(&self.dir.path().to_path_buf()))?;
        Ok(db.conn().query_row(
            "SELECT COALESCE(SUM(amount_ml),0) FROM water_log",
            [],
            |row| row.get(0),
        )?)
    }

    async fn send(&self, key: &str, message: &Value) -> Result<(StatusCode, Value)> {
        read_reply(serve(self.all.clone(), post(key, message)?).await).await
    }
}

fn post(key: &str, message: &Value) -> Result<Request> {
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json; charset=utf-8");
    Ok(request.body(Body::from(message.to_string()))?)
}

async fn read_reply(reply: Response) -> Result<(StatusCode, Value)> {
    let status = reply.status();
    let body = body::to_bytes(reply.into_body(), 1 << 20).await?;
    let text = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)?
    };
    Ok((status, text))
}

fn call(name: &str, args: Value) -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args},
    })
}

fn pour() -> Value {
    call("log_water", json!({"amount_ml": 100}))
}

/// Wait for something another task is about to do.
async fn until(done: impl Fn() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never happened");
}

#[tokio::test]
async fn there_is_nothing_to_open_until_a_key_is_made() -> Result<()> {
    let host = host()?;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(host.send("anything", &ping).await?.0, StatusCode::NOT_FOUND);
    let key = host.create("Phone", false)?;
    assert_eq!(host.send(&key, &ping).await?.1["result"], json!({}));
    let hash = hash(&key);
    let other = format!("{PREFIX}{}", "0".repeat(64));
    let session = random_token()?;
    let web = format!("nutriterm-web-v1:{session}");
    let long = format!("{key}0");
    for wrong in [
        "",
        &hash,
        &other,
        &session,
        &web,
        &long,
        &key[..key.len() - 1],
    ] {
        let reply = serve(host.all.clone(), post(wrong, &ping)?).await;
        assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(reply.headers()[header::WWW_AUTHENTICATE], "Bearer");
    }
    for scheme in [None, Some(format!("Basic {key}")), Some(key.clone())] {
        let mut request = post("", &ping)?;
        request.headers_mut().remove("authorization");
        if let Some(scheme) = scheme {
            request
                .headers_mut()
                .insert("authorization", scheme.parse()?);
        }
        let reply = serve(host.all.clone(), request).await;
        assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    }
    host.revoke("Phone")?;
    assert_eq!(host.send(&key, &ping).await?.0, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn only_a_hash_is_saved_and_a_restart_keeps_the_keys() -> Result<()> {
    let host = host()?;
    let (key, second) = (host.create("Desk", true)?, host.create("Phone", false)?);
    let path = host.dir.path().join(FILE);
    let saved = fs::read_to_string(&path)?;
    assert!(saved.contains(&hash(&key)) && !saved.contains(&key[PREFIX.len()..]));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    let listed = host.all.call("assistantKeys", &json!([]))?.to_string();
    assert!(
        !listed.contains(&key) && !listed.contains(&hash(&key)),
        "{listed}"
    );

    let later = Host {
        dir: host.dir,
        all: open(path.parent().context("no folder")?),
    };
    assert_eq!(later.send(&key, &pour()).await?.0, StatusCode::OK);
    later.revoke("Desk")?;
    assert_eq!(later.send(&key, &pour()).await?.0, StatusCode::UNAUTHORIZED);
    let later = Host {
        all: open(later.dir.path()),
        dir: later.dir,
    };
    assert_eq!(later.send(&key, &pour()).await?.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        later.send(&second, &call("get_day", json!({}))).await?.0,
        StatusCode::OK
    );

    // Nobody gets in with a file that can't be read, and it isn't replaced.
    fs::write(&path, "{")?;
    let broken = Host {
        all: open(later.dir.path()),
        dir: later.dir,
    };
    assert_eq!(
        broken.send(&second, &pour()).await?.0,
        StatusCode::NOT_FOUND
    );
    assert!(broken.create("Another", true).is_err());
    assert_eq!(fs::read_to_string(&path)?, "{");
    Ok(())
}

#[tokio::test]
async fn a_read_only_key_and_a_bad_message_change_nothing() -> Result<()> {
    let host = host()?;
    let key = host.create("Reader", false)?;
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let (_, listed) = host.send(&key, &list).await?;
    assert_eq!(listed["result"]["tools"].as_array().map(Vec::len), Some(4));
    for name in ["log_water", "log_food", "delete_entry", "undo_change"] {
        let (_, reply) = host
            .send(&key, &call(name, json!({"amount_ml": 1})))
            .await?;
        assert_eq!(reply["error"]["code"], -32602, "{name}");
    }
    let (_, reply) = host.send(&key, &json!([pour()])).await?;
    assert_eq!(reply["error"]["code"], -32600);
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(
        host.send(&key, &note).await?,
        (StatusCode::ACCEPTED, Value::Null)
    );

    let mut request = post(&key, &pour())?;
    request
        .headers_mut()
        .insert("content-type", "text/plain".parse()?);
    let reply = serve(host.all.clone(), request).await;
    assert_eq!(reply.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let long = call("get_day", json!({"date": "x".repeat(mcp::LARGEST_MESSAGE)}));
    assert_eq!(
        host.send(&key, &long).await?.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(host.water()?, 0);
    Ok(())
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // The requests have to wait for it.
async fn a_revoked_key_stops_what_still_waits() -> Result<()> {
    let host = host()?;
    let key = host.create("Desk", true)?;
    let assistant = host.all.all().as_ref().context("no keys")?[0].clone();
    let held = assistant.tools();
    let (all, request) = (host.all.clone(), post(&key, &pour())?);
    let waiting = tokio::spawn(serve(all, request));
    until(|| assistant.room.available_permits() < AT_ONCE).await;
    host.revoke("Desk")?;
    drop(held);
    assert_eq!(waiting.await?.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(host.water()?, 0);
    Ok(())
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // The requests have to wait for it.
async fn a_hung_up_request_never_runs_and_a_key_has_only_so_many() -> Result<()> {
    let host = host()?;
    let key = host.create("Desk", true)?;
    let assistant = host.all.all().as_ref().context("no keys")?[0].clone();
    let held = assistant.tools();
    let mut waiting = Vec::new();
    for _ in 0..AT_ONCE {
        waiting.push(tokio::spawn(serve(host.all.clone(), post(&key, &pour())?)));
    }
    until(|| assistant.room.available_permits() == 0).await;
    assert_eq!(
        host.send(&key, &pour()).await?.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Another key has room of its own.
    let other = host.create("Phone", false)?;
    assert_eq!(
        host.send(&other, &call("get_day", json!({}))).await?.0,
        StatusCode::OK
    );
    // Let them all reach the lock, then hang up on every one but the last.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let last = waiting.pop().context("no request")?;
    for one in waiting {
        one.abort();
        assert!(one.await.is_err());
    }
    drop(held);
    assert_eq!(last.await?.status(), StatusCode::OK);
    until(|| assistant.room.available_permits() == AT_ONCE).await;
    assert_eq!(host.water()?, 100);
    Ok(())
}

#[tokio::test]
async fn an_assistant_can_not_undo_another_ones_change() -> Result<()> {
    let host = host()?;
    let (desk, phone) = (host.create("Desk", true)?, host.create("Phone", true)?);
    let (_, done) = host.send(&desk, &pour()).await?;
    let undo = json!({"change_id": done["result"]["structuredContent"]["change_id"]});
    let undo = call("undo_change", undo);
    host.send(&phone, &pour()).await?;
    let (_, refused) = host.send(&phone, &undo).await?;
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(host.water()?, 200);
    let (_, done) = host.send(&desk, &undo).await?;
    // The other one's water came later, on the same day.
    assert_eq!(done["result"]["isError"], true);
    assert_eq!(host.water()?, 200);
    Ok(())
}

#[tokio::test]
async fn today_is_the_browsers_and_not_the_containers() -> Result<()> {
    let host = host()?;
    let key = host.create("Desk", false)?;
    for minutes in [14 * 60, -12 * 60] {
        host.all.set_utc_offset(minutes);
        host.all.set_utc_offset(1_000_000);
        let (_, day) = host.send(&key, &call("get_day", json!({}))).await?;
        let day = &day["result"]["structuredContent"];
        assert_eq!(day["date"], mcp::today_at(minutes).to_string());
        assert_eq!(day["meals"][0]["meal"], DEFAULT_MEALS[0]);
    }
    assert_eq!(read(&host.dir.path().join(FILE))?.utc_offset, -12 * 60);
    Ok(())
}

#[tokio::test]
async fn the_current_revision_checks_its_headers() -> Result<()> {
    let host = host()?;
    let key = host.create("Desk", true)?;
    let message = |method: &str, params: Value| {
        let mut params = params;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": mcp::MODERN,
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    };
    let send = |message: Value, headers: &[(&'static str, &str)]| {
        let mut request = post(&key, &message);
        if let Ok(request) = &mut request {
            for (name, value) in headers {
                request
                    .headers_mut()
                    .insert(*name, value.parse().expect("a header"));
            }
        }
        let all = host.all.clone();
        async move { read_reply(serve(all, request?).await).await }
    };
    let version = ("mcp-protocol-version", mcp::MODERN);
    let list = message("tools/list", json!({}));
    let water = message(
        "tools/call",
        json!({"name": "log_water", "arguments": {"amount_ml": 100}}),
    );
    let encoded = format!("=?base64?{}?=", base64(b"log_water"));
    for headers in [
        &[][..],
        &[version],
        &[version, ("mcp-method", "tools/list")],
        &[version, ("mcp-method", "tools/call")],
        &[
            version,
            ("mcp-method", "tools/call"),
            ("mcp-name", "get_day"),
        ],
        &[
            ("mcp-protocol-version", "2025-11-25"),
            ("mcp-method", "tools/call"),
            ("mcp-name", "log_water"),
        ],
    ] {
        let (status, reply) = send(water.clone(), headers).await?;
        assert_eq!(
            (status, &reply["error"]["code"]),
            (StatusCode::BAD_REQUEST, &json!(-32020)),
            "{headers:?}"
        );
    }
    assert_eq!(host.water()?, 0);
    for name in ["log_water", &encoded] {
        let headers = [version, ("mcp-method", "tools/call"), ("mcp-name", name)];
        let (status, reply) = send(water.clone(), &headers).await?;
        assert_eq!(
            (status, &reply["result"]["resultType"]),
            (StatusCode::OK, &json!("complete"))
        );
    }
    assert_eq!(host.water()?, 200);
    let (status, _) = send(list, &[version, ("mcp-method", "tools/list")]).await?;
    assert_eq!(status, StatusCode::OK);
    let unknown = message("resources/list", json!({}));
    let (status, reply) = send(unknown, &[version, ("mcp-method", "resources/list")]).await?;
    assert_eq!(
        (status, &reply["error"]["code"]),
        (StatusCode::NOT_FOUND, &json!(-32601))
    );

    // Without the rest of a current message, its version names nothing.
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    for (asked, code) in [(mcp::MODERN, -32020), ("2024-01-01", -32022)] {
        let (status, reply) = send(ping.clone(), &[("mcp-protocol-version", asked)]).await?;
        assert_eq!(
            (status, &reply["error"]["code"]),
            (StatusCode::BAD_REQUEST, &json!(code))
        );
    }
    for asked in mcp::LEGACY {
        let (status, _) = send(ping.clone(), &[("mcp-protocol-version", asked)]).await?;
        assert_eq!(status, StatusCode::OK);
    }
    assert_eq!(base64(b"get_day"), "Z2V0X2RheQ==");
    assert_eq!(base64("Hello, 世界".as_bytes()), "SGVsbG8sIOS4lueVjA==");
    Ok(())
}

#[test]
fn a_key_needs_a_name_and_a_choice() -> Result<()> {
    let host = host()?;
    for args in [
        json!([]),
        json!(["", true]),
        json!([" \t", true]),
        json!(["a\nb", true]),
        json!(["x".repeat(61), true]),
        json!(["Desk"]),
        json!(["Desk", "write"]),
    ] {
        assert!(host.all.call("assistantCreate", &args).is_err(), "{args}");
    }
    assert!(host.all.call("assistantRename", &json!([])).is_err());
    assert!(!host.dir.path().join(FILE).exists());
    for n in 0..MOST_KEYS {
        host.create(&format!("Assistant {n}"), n % 2 == 0)?;
    }
    assert!(host.create("One more", true).is_err());
    host.revoke("Assistant 3")?;
    host.create("One more", true)?;
    Ok(())
}
