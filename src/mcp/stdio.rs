//! `nutriterm mcp`: one message per line on standard input and output, for an
//! assistant on the same computer. It ends when the assistant closes the input.
use super::{read, Code, Error, Message, Request, Tools, LARGEST_MESSAGE};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::sync::{mpsc, Mutex, PoisonError};

/// Requests that may wait behind a slow one before reading stops.
const WAITING: usize = 32;

enum Line {
    Text(Vec<u8>),
    TooLong,
}

/// The next line that isn't blank. A long one is skipped, never kept.
fn next(input: &mut impl BufRead) -> io::Result<Option<Line>> {
    loop {
        let mut line = Vec::new();
        let mut long = false;
        let ended = loop {
            let buffer = match input.fill_buf() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                buffer => buffer?,
            };
            if buffer.is_empty() {
                break true;
            }
            let end = buffer.iter().position(|byte| *byte == b'\n');
            let part = &buffer[..end.unwrap_or(buffer.len())];
            long |= line.len() + part.len() > LARGEST_MESSAGE;
            if long {
                line = Vec::new();
            } else {
                line.extend_from_slice(part);
            }
            let used = part.len() + usize::from(end.is_some());
            input.consume(used);
            if end.is_some() {
                break false;
            }
        };
        if long {
            return Ok(Some(Line::TooLong));
        }
        if !line.trim_ascii().is_empty() {
            return Ok(Some(Line::Text(line)));
        }
        if ended {
            return Ok(None);
        }
    }
}

/// Serve until the input ends. Requests run one at a time and in order, while
/// this thread keeps reading, so a cancelled one that still waits never runs.
pub fn serve(
    mut tools: Tools,
    mut input: impl BufRead,
    output: impl Write + Send,
) -> io::Result<()> {
    let output = Mutex::new(output);
    let send = |reply: &Value| -> io::Result<()> {
        let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
        writeln!(output, "{reply}")?;
        output.flush()
    };
    // Ids that wait or run now, with whether the assistant gave up on them.
    let open: Mutex<Vec<(Value, bool)>> = Mutex::new(Vec::new());
    let open = || open.lock().unwrap_or_else(PoisonError::into_inner);
    let cancelled = |id: &Value| open().iter().any(|(at, given_up)| at == id && *given_up);
    let (queue, requests) = mpsc::sync_channel::<Request>(WAITING);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| -> io::Result<()> {
            for request in requests {
                if !cancelled(&request.id) {
                    let write = tools.writes();
                    let reply = request
                        .answer(write, |name, args| tools.call(name, &args))
                        .unwrap_or_else(|error| error.reply(Some(&request.id)));
                    if !cancelled(&request.id) {
                        send(&reply)?;
                    }
                }
                let mut open = open();
                if let Some(at) = open.iter().position(|(id, _)| *id == request.id) {
                    open.remove(at);
                }
            }
            Ok(())
        });
        while let Some(line) = next(&mut input)? {
            let message = match line {
                Line::Text(line) => read(&line),
                Line::TooLong => Err(Error::new(Code::Request, "Message too large").reply(None)),
            };
            match message {
                Ok(Message::Request(request)) => {
                    open().push((request.id.clone(), false));
                    // The worker only stops early when nobody reads the output.
                    if queue.send(request).is_err() {
                        break;
                    }
                }
                Ok(Message::Notification { method, params }) => {
                    let id = params.get("requestId");
                    if let Some(id) = id.filter(|_| method == "notifications/cancelled") {
                        for (at, given_up) in open().iter_mut() {
                            *given_up |= at == id;
                        }
                    }
                }
                Err(reply) => send(&reply)?,
            }
        }
        drop(queue);
        worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("Tool failed")))
    })
}
