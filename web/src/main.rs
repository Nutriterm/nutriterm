//! Serve the desktop renderer against a dedicated, operator-selected SQLite diary.
//! Public routes contain the UI only. Every diary action needs a browser session.
mod assets;
mod assistants;
mod auth;
mod diary;
mod kit;
mod repeats;

use anyhow::{ensure, Context, Result};
use assets::Assets;
use auth::Access;
use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Request, State},
    http::{header, uri::Authority, HeaderMap, HeaderValue, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use clap::{Parser, Subcommand};
use diary::Diary;
use flate2::Compression;
use nutriterm::{backups::Keeper, home_network};
use serde_json::json;
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about, subcommand_negates_reqs = true)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Dedicated diary directory on this host.
    #[arg(long, required = true)]
    data_dir: Option<PathBuf>,
    /// Compiled desktop renderer directory.
    #[arg(long, required = true)]
    assets: Option<PathBuf>,
    /// Operator-generated browser key, separate from any sync device file.
    #[arg(long, required = true)]
    key_file: Option<PathBuf>,
    /// The single sync destination browsers may pair with.
    #[arg(long)]
    sync_server: Option<String>,
    /// Listen on loopback. Zero selects a free port.
    #[arg(long, default_value_t = 8175)]
    port: u16,
    /// For the isolated Compose network only. Docker decides who can connect.
    #[arg(long)]
    container_network: bool,
    /// Also answer browsers on your home network over plain HTTP.
    #[arg(long)]
    home_network: bool,
    /// Exact external HTTPS origin when served behind an existing trusted proxy.
    #[arg(long)]
    origin: Option<String>,
    /// Let browsers replace this server kit with a newer signed release. The
    /// launcher sets it and finishes the update after the web host exits.
    #[arg(long)]
    kit: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a browser key in a new file.
    Keygen { file: PathBuf },
    /// Move a verified update into place. Used by the launcher.
    #[command(hide = true)]
    Activate { kit: PathBuf },
}

/// Stands for this build's version in the operator's source link.
const VERSION: &str = "{version}";
/// Where assistants connect with keys of their own.
const ASSISTANTS: &str = "/mcp";
/// Shorter replies fit one packet either way.
const COMPRESS: usize = 1400;
/// Room for a choice on each of 100,000 conflicts in a sync.
const LONGEST: usize = 8 << 20;

struct App {
    origin: String,
    host: String,
    /// The port that home addresses may name, if browsers can use them.
    home: Option<u16>,
    access: Access,
    diary: Diary,
    public: Assets,
}
type Shared = Arc<App>;

fn source_notice(external: bool, source: Option<&str>) -> Result<String> {
    let html = include_str!("../public/index.html");
    let Some(link) = source.filter(|s| !s.is_empty()) else {
        ensure!(
            !external,
            "Set NUTRITERM_SOURCE_URL to this build's corresponding source before serving an external origin."
        );
        return Ok(html.to_owned());
    };
    let uri: Uri = link.parse()?;
    ensure!(
        uri.scheme_str() == Some("https")
            && uri.host().is_some()
            && !link.contains(['@', '<', '>', '"', '\'', '#'])
            && uri.query().is_none(),
        "Use an HTTPS source link without credentials, a fragment or a query."
    );
    let safe = link.replace('&', "&amp;");
    Ok(html.replace(
        "Source included with the local distribution",
        &format!(r#"<a href="{safe}" rel="noreferrer">Download this version’s source</a>"#),
    ))
}

fn expected_origin(port: u16, external: Option<String>) -> Result<(String, String)> {
    if let Some(origin) = external {
        let origin = origin.trim_end_matches('/');
        let parsed: Uri = origin.parse()?;
        let host = parsed
            .authority()
            .context("Missing origin authority.")?
            .as_str();
        ensure!(
            parsed.scheme_str() == Some("https")
                && !host.contains('@')
                && origin == format!("https://{host}"),
            "Use an HTTPS origin without credentials or a path."
        );
        let host = host
            .strip_suffix(":443")
            .unwrap_or(host)
            .to_ascii_lowercase();
        Ok((format!("https://{host}"), host))
    } else {
        let host = if port == 80 {
            "127.0.0.1".to_owned()
        } else {
            format!("127.0.0.1:{port}")
        };
        Ok((format!("http://{host}"), host))
    }
}

/// A website can point a name of its own at this computer, but not one of these.
fn home_host(host: &str, port: u16) -> bool {
    host.parse::<Authority>().is_ok_and(|address| {
        !host.contains('@')
            && address.port_u16().unwrap_or(80) == port
            && home_network::home(address.host())
    })
}

async fn policy(
    State(app): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let host = req.headers().get(header::HOST);
    let host = host.and_then(|h| h.to_str().ok()).unwrap_or_default();
    let origin = if host == app.host {
        Some(app.origin.clone())
    } else {
        let home = app.home.is_some_and(|port| home_host(host, port));
        home.then(|| format!("http://{host}"))
    };
    // Browsers always name the page that posts. An assistant isn't one, so it
    // may leave this out, but another site's page still can't get through.
    let valid_origin = match (req.headers().get(header::ORIGIN), &origin) {
        (Some(from), Some(own)) => from == own.as_str(),
        (None, Some(_)) => req.uri().path() == ASSISTANTS,
        (_, None) => false,
    };
    let refused = origin.is_none() || !home_network::nearby(peer.ip());
    if refused || (req.method() == axum::http::Method::POST && !valid_origin) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut out = next.run(req).await;
    let h = out.headers_mut();
    // Only an asset ever says otherwise.
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert("content-security-policy", HeaderValue::from_static(
        "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data: blob:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
    ));
    out
}

async fn asset(State(app): State<Shared>, headers: HeaderMap, uri: Uri) -> Response {
    app.public.get(uri.path(), &headers)
}

async fn unlock(State(app): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if body.len() <= 128 {
        if let Ok(key) = std::str::from_utf8(&body) {
            if let Some(session) = app.access.unlock(key.trim()) {
                let offset = headers.get("nutriterm-utc-offset");
                if let Some(minutes) = offset.and_then(|n| n.to_str().ok()?.parse().ok()) {
                    app.diary.assistants.set_utc_offset(minutes);
                }
                // A page left open can tell from the stamp that this is a newer host.
                let diary = app.access.name(&app.diary.id);
                let reply =
                    json!({ "session": session, "diary": diary, "assets": app.public.stamp });
                return Json(reply).into_response();
            }
        }
    }
    StatusCode::UNAUTHORIZED.into_response()
}

async fn lock(State(app): State<Shared>, headers: HeaderMap) -> StatusCode {
    app.access.authorized(&headers, true);
    StatusCode::NO_CONTENT
}

async fn call(State(app): State<Shared>, request: Request) -> Response {
    // Only a signed-in browser gets to send anything long.
    let headers = request.headers();
    let Some(session) = app.access.authorized(headers, false) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let kind = headers.get(header::CONTENT_TYPE);
    if kind.is_none_or(|kind| kind != "application/json") {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let gzip = assets::accepts_gzip(headers);
    let Ok(body) = axum::body::to_bytes(request.into_body(), LONGEST).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    // SQLite, the blocking sync transport and long replies run outside the
    // HTTP event loop. The work finishes even if the browser has gone.
    tokio::task::spawn_blocking(move || {
        let Ok(action) = serde_json::from_slice::<diary::Request>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let reply = match app.diary.call(session, action) {
            Ok(value) => json!({ "value": value }),
            Err(error) => json!({ "error": error.to_string() }),
        };
        let body = reply.to_string().into_bytes();
        let json = [(header::CONTENT_TYPE, "application/json")];
        if !gzip || body.len() < COMPRESS {
            return (json, body).into_response();
        }
        let body = assets::gzip(&body, Compression::fast());
        (json, [(header::CONTENT_ENCODING, "gzip")], body).into_response()
    })
    .await
    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn assistant(State(app): State<Shared>, request: Request) -> Response {
    assistants::serve(app.diary.assistants.clone(), request).await
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    match args.command {
        Some(Command::Keygen { file }) => return auth::keygen(&file),
        Some(Command::Activate { kit }) => return kit::activate(&kit),
        None => {}
    }
    let access = Access::read(&args.key_file.context("Expected --key-file.")?)?;
    let source = std::env::var("NUTRITERM_SOURCE_URL").ok();
    // The link has to follow the version that a browser can now install.
    ensure!(
        args.kit.is_none()
            || args.origin.is_none()
            || source.as_deref().is_some_and(|link| link.contains(VERSION)),
        "To install updates from the browser, write {VERSION} in NUTRITERM_SOURCE_URL where the version goes."
    );
    let source = source.map(|link| link.replace(VERSION, env!("CARGO_PKG_VERSION")));
    let html = source_notice(args.origin.is_some(), source.as_deref())?;
    let public = Assets::load(&args.assets.context("Expected --assets.")?, &html)?;
    let bind = if args.container_network || args.home_network {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    let listener = tokio::net::TcpListener::bind((bind, args.port)).await?;
    let port = listener.local_addr()?.port();
    let (origin, host) = expected_origin(port, args.origin)?;
    let diary = Diary::open(
        args.data_dir.context("Expected --data-dir.")?,
        args.sync_server,
        std::env::var("NUTRITERM_WEB_BARCODE_DOWNLOADS")
            .ok()
            .as_deref()
            == Some("1"),
        kit::Updates::new(args.kit),
    )?;
    let backups = Keeper::start(diary.dir.clone(), Duration::from_secs(5));
    let updates = diary.updates.clone();
    let state = Arc::new(App {
        origin,
        host,
        home: args.home_network.then_some(port),
        access,
        diary,
        public,
    });
    let app = Router::new()
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .route("/api/unlock", post(unlock))
        .route("/api/lock", post(lock))
        .route("/api/request", post(call))
        .route(ASSISTANTS, post(assistant))
        .fallback(get(asset))
        .layer(DefaultBodyLimit::max(128))
        .layer(middleware::from_fn_with_state(state.clone(), policy))
        .with_state(state.clone())
        .into_make_service_with_connect_info::<SocketAddr>();
    println!("Nutriterm ready at {}", state.origin);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                () = network_lost(args.container_network) => {}
                () = state.diary.updates.ready() => {
                    // Finish edits and transfers, but don't wait for ever.
                    tokio::spawn(async {
                        tokio::time::sleep(std::time::Duration::from_secs(90)).await;
                        std::process::exit(kit::RESTART);
                    });
                }
            }
        })
        .await?;
    drop(backups);
    if updates.is_ready() {
        std::process::exit(kit::RESTART);
    }
    Ok(())
}

// The Compose companion shares the sync container's network namespace.
// After Docker recreates that namespace the old one has only loopback.
// Exit so the restart policy rejoins the replacement, leaving the diary
// volume and any in-flight writes intact.
async fn network_lost(container: bool) {
    if !container || !cfg!(target_os = "linux") {
        return std::future::pending().await;
    }
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if let Ok(interfaces) = fs::read_dir("/sys/class/net") {
            if interfaces.flatten().all(|entry| entry.file_name() == "lo") {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_source_on_external_instances() -> Result<()> {
        assert!(source_notice(false, None)?.contains("local distribution"));
        assert!(source_notice(true, None).is_err());
        let address = "https://example.org/releases/build-1/source.tar.gz";
        assert!(source_notice(true, Some(address))?.contains(address));
        assert!(source_notice(true, Some("http://example.org/src")).is_err());
        Ok(())
    }

    #[test]
    fn home_addresses_need_this_port() {
        for host in ["192.168.1.20:8175", "nas.local:8175", "[fd00::1]:8175"] {
            assert!(home_host(host, 8175), "{host}");
            assert!(!home_host(host, 8176), "{host}");
        }
        assert!(home_host("nas", 80) && !home_host("nas", 8175));
        for host in [
            "example.org:8175",
            "192.168.1.20.example.org:8175",
            "8.8.8.8:8175",
            "user@192.168.1.20:8175",
            "192.168.1.20:",
            "192.168.1.20:x",
            "",
        ] {
            assert!(!home_host(host, 8175), "{host}");
        }
    }

    #[test]
    fn origins_match_the_browser() -> Result<()> {
        assert_eq!(expected_origin(80, None)?.0, "http://127.0.0.1");
        assert_eq!(expected_origin(12345, None)?.1, "127.0.0.1:12345");
        let (url, authority) =
            expected_origin(8175, Some("https://diary.example.org:4433/".into()))?;
        assert_eq!(url, "https://diary.example.org:4433");
        assert_eq!(authority, "diary.example.org:4433");
        let (url, _) = expected_origin(8175, Some("https://Diary.example.org:443".into()))?;
        assert_eq!(url, "https://diary.example.org");
        assert!(expected_origin(8175, Some("http://diary.example.org".into())).is_err());
        assert!(expected_origin(8175, Some("https://diary.example.org/over".into())).is_err());
        Ok(())
    }
}
