//! Transport for the private, single-diary API. Never propagate a server's
//! error body, URI or a request containing the bearer token to the caller.
use super::{history::History, parse, records, unversioned, State};
use crate::home_network;
use anyhow::{anyhow, bail, ensure, Context, Result};
use flate2::{write::GzEncoder, Compression};
use http::{Response, Uri};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    time::Duration,
};
use ureq::{Agent, Body};

const LIMIT: u64 = 32 * 1024 * 1024;
const INVALID: &str = "Enter your server’s address, such as http://192.168.1.20:8174.";
const INTERNET: &str = "This address needs HTTPS. Plain HTTP only works on a home network.";
const INCOMPATIBLE: &str = "Invalid or incompatible sync data.";

fn endpoint(url: &str) -> Result<String> {
    ensure!(!url.contains(['@', '?', '#', '\\', '%']), INVALID);
    let uri: Uri = url.parse().map_err(|_| anyhow!(INVALID))?;
    let scheme = uri.scheme_str().ok_or_else(|| anyhow!(INVALID))?;
    let host = uri
        .host()
        .ok_or_else(|| anyhow!(INVALID))?
        .to_ascii_lowercase();
    let authority = uri.authority().ok_or_else(|| anyhow!(INVALID))?;
    let port = match uri.port_u16() {
        Some(0) => bail!(INVALID),
        Some(n) => format!(":{n}"),
        None => String::new(),
    };
    ensure!(
        !host.is_empty()
            && authority
                .as_str()
                .eq_ignore_ascii_case(&format!("{host}{port}")),
        INVALID
    );
    match scheme {
        "https" => (),
        "http" => ensure!(
            home_network::loopback(&host) || home_network::home(&host),
            INTERNET
        ),
        _ => bail!(INVALID),
    }
    let path = uri.path().trim_end_matches('/');
    ensure!(!path.split('/').any(|p| matches!(p, "." | "..")), INVALID);
    // Use a literal loopback address for plaintext even if DNS is misconfigured.
    let address = if scheme == "http" && host == "localhost" {
        "127.0.0.1"
    } else {
        &host
    };
    Ok(format!("{scheme}://{address}{port}{path}/v1/diary"))
}

pub fn validate_url(url: &str) -> Result<()> {
    endpoint(url).map(|_| ())
}

/// The address somebody typed, ready to save. Without a scheme it gets the one
/// that fits: a server at home seldom has a certificate.
pub fn server_url(typed: &str) -> Result<String> {
    let typed = typed.trim().trim_end_matches('/');
    let url = if typed.contains("://") {
        typed.to_owned()
    } else {
        let plain = format!("http://{typed}");
        match endpoint(&plain) {
            Ok(_) => plain,
            Err(_) => format!("https://{typed}"),
        }
    };
    ensure!(url.len() <= 2048, "The server address is too long.");
    validate_url(&url)?;
    Ok(url)
}

pub(super) struct Client<'a> {
    pub endpoint: String,
    agent: Agent,
    token: &'a str,
}

pub(super) enum PutError {
    /// This upload never reached the diary and never will.
    Rejected(anyhow::Error),
    Unconfirmed(anyhow::Error),
    /// The same, for a compressed one that the server itself never answered.
    Unanswered(anyhow::Error),
}

type Current = (State, History);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Download {
    diary_id: String,
    revision: u64,
    #[serde(default = "unversioned")]
    schema: u32,
    history: Option<Vec<String>>,
    records: records::Records,
}

#[derive(Serialize)]
struct Upload<'a> {
    diary_id: &'a str,
    /// The revision that these records were made from, and its id.
    revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<&'a str>,
    schema: u32,
    records: &'a records::Records,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    diary_id: String,
    revision: u64,
    // Legacy servers omit this hint. Invalid hints cannot undo a confirmed PUT.
    etag: Option<serde_json::Value>,
}

fn tag(response: &Result<Response<Body>, ureq::Error>) -> Option<String> {
    let value = response.as_ref().ok()?.headers().get("etag")?;
    let tag = value.to_str().ok()?;
    valid_tag(tag).then(|| tag.to_owned())
}

fn receive(response: Result<Response<Body>, ureq::Error>) -> Result<Vec<u8>> {
    let mut response = response.map_err(|_| {
        anyhow!(
            "Could not reach the sync server. Check the address, connection and TLS certificate."
        )
    })?;
    match response.status().as_u16() {
        200 => (),
        400 => bail!(
            "The sync server could not accept this diary. Update the server, then sync again."
        ),
        401 | 403 => bail!("Sync access denied. Verify the device token."),
        408 => bail!("The transfer took too long. Try again or use a faster connection."),
        409 => bail!("The server changed during sync. Preview again."),
        413 => bail!("This diary exceeds the server's size limit."),
        503 => bail!("The sync server is busy. Try again shortly."),
        300..=399 => bail!("Sync redirects are disabled. Use the final server URL."),
        _ => bail!("Unexpected response from the sync server."),
    }
    // ureq's limit counts what arrives, and a small body can unpack to any size.
    let mut bytes = Vec::new();
    let read = response
        .body_mut()
        .with_config()
        .limit(LIMIT + 1)
        .reader()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes);
    ensure!(
        read.is_ok() && bytes.len() as u64 <= LIMIT,
        "Could not read a complete sync response within the size limit."
    );
    Ok(bytes)
}

/// Five years of diary go from 8.5 to 1.9 MB in 50 ms. A lower level leaves
/// half as much again, and a higher one hardly saves more.
fn compress(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::new(3));
    packed.write_all(bytes)?;
    packed.finish()
}

impl<'a> Client<'a> {
    pub fn new(url: &str, token: &'a str) -> Result<Self> {
        ensure!(
            token.len() == 64
                && token
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "Invalid sync device token."
        );
        // Give up on an unreachable server early. A large diary on a slow
        // line gets as long to arrive as the server allows for sending it.
        let setup = Some(Duration::from_secs(15));
        let agent = Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .timeout_resolve(setup)
            .timeout_connect(setup)
            .timeout_send_request(setup)
            .timeout_recv_response(setup)
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .build()
            .into();
        Ok(Self {
            endpoint: endpoint(url)?,
            agent,
            token,
        })
    }

    /// Returns the diary unless it is the one with this validator, and the
    /// validator of the current one.
    pub fn get(&self, known: Option<&str>) -> Result<(Option<Current>, Option<String>)> {
        let mut request = self
            .agent
            .get(self.endpoint.as_str())
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Nutriterm-History", "ids");
        if let Some(tag) = known {
            request = request.header("If-None-Match", tag);
        }
        let response = request.call();
        let tag = tag(&response);
        if response.as_ref().is_ok_and(|r| r.status() == 304) {
            ensure!(
                known.is_some() && tag.as_deref() == known,
                "The sync response did not confirm this diary. Preview again."
            );
            return Ok((None, tag));
        }
        let new: Download = parse(&receive(response)?, INCOMPATIBLE)?;
        ensure!(
            records::valid_id(&new.diary_id),
            "Invalid sync diary identity."
        );
        records::validate(&new.records)?;
        let history = History::received(new.revision, new.history).context(INCOMPATIBLE)?;
        let state = State {
            diary_id: new.diary_id,
            revision: new.revision,
            schema: new.schema,
            id: history.newest(),
            records: new.records,
        };
        Ok((Some((state, history)), tag))
    }

    /// Returns the answer, and whether the whole body went out.
    fn send(&self, body: &[u8], gzip: bool) -> (Result<Response<Body>, ureq::Error>, bool) {
        // The OS can buffer an entire upload before a slow peer reads it.
        // Allow the transfer budget through the first response byte, while
        // leaving connection setup and reading the small reply bounded.
        let transfer = 15 + (body.len() as u64).div_ceil(128 * 1024).min(165);
        let mut remaining = body;
        let mut request = self
            .agent
            .put(self.endpoint.as_str())
            .config()
            .timeout_send_body(Some(Duration::from_secs(transfer)))
            .timeout_recv_response(Some(Duration::from_secs(transfer)))
            .timeout_recv_body(Some(Duration::from_secs(15)))
            .build()
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .header("Nutriterm-Ack", "etag")
            .header("Content-Length", body.len().to_string());
        if gzip {
            request = request.header("Content-Encoding", "gzip");
        }
        let reply = request.send(ureq::SendBody::from_reader(&mut remaining));
        (reply, remaining.is_empty())
    }

    /// The state still has the number of the revision it was made from, and
    /// its own new id. Returns the saved revision, and its validator if the
    /// server names one.
    pub fn put(
        &self,
        state: &State,
        parent: Option<&str>,
        gzip: bool,
    ) -> Result<(u64, Option<String>), PutError> {
        let next = state.id.as_deref();
        let upload = Upload {
            diary_id: &state.diary_id,
            revision: state.revision,
            parent: parent.filter(|id| next.is_some() && !id.is_empty()),
            next,
            schema: state.schema,
            records: &state.records,
        };
        let bytes = serde_json::to_vec(&upload).map_err(|e| PutError::Rejected(e.into()))?;
        if bytes.len() as u64 > LIMIT {
            return Err(PutError::Rejected(anyhow!(
                "This diary exceeds the 32 MiB sync limit."
            )));
        }
        // A proxy in front can refuse a compressed upload, damage it or hang up
        // on it. Nothing was saved then, so send the same one as it is. On a
        // slow line that would only take longer.
        let mut sent = None;
        if gzip {
            let packed = compress(&bytes).map_err(|e| PutError::Rejected(e.into()))?;
            let (reply, complete) = self.send(&packed, true);
            let again = match &reply {
                Ok(r) => matches!(r.status().as_u16(), 400 | 415),
                Err(ureq::Error::Timeout(_)) => false,
                Err(_) => !complete,
            };
            sent = (!again).then_some((reply, complete));
        }
        let packed = sent.is_some();
        let (reply, complete) = sent.unwrap_or_else(|| self.send(&bytes, false));
        // The server cannot commit an incomplete request. Once the HTTP
        // client has read the final byte, keep the journal on ambiguous
        // failures, even if that byte could still be in a socket buffer.
        // A proxy can send a request again by itself, and then this may be
        // the answer to the second one. With an id, the next download tells.
        let refused = match &reply {
            Ok(r) => match r.status().as_u16() {
                400 | 401 | 403 | 413 | 415 => true,
                408 | 409 | 503 => next.is_none(),
                _ => false,
            },
            Err(_) => !complete,
        };
        let answered = matches!(&reply, Ok(r) if r.status().as_u16() < 500);
        let ack: Ack = receive(reply)
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|_| anyhow!(INCOMPATIBLE)))
            .map_err(|error| {
                if refused {
                    PutError::Rejected(error)
                } else if packed && !answered {
                    PutError::Unanswered(error)
                } else {
                    PutError::Unconfirmed(error)
                }
            })?;
        if ack.diary_id != state.diary_id || ack.revision <= state.revision {
            return Err(PutError::Unconfirmed(anyhow!(
                "Could not confirm the server update. Preview again."
            )));
        }
        let tag = ack
            .etag
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .filter(|value| valid_tag(value))
            .map(str::to_owned);
        Ok((ack.revision, tag))
    }
}

pub(super) fn valid_tag(tag: &str) -> bool {
    tag.strip_prefix("W/\"")
        .and_then(|s| s.strip_suffix('"'))
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
