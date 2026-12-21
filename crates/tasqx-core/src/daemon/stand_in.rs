//! Stand-in daemons for client tests (feature `test-support`).

use std::io::{self, BufRead, BufReader, Write};
use std::thread;
use std::time::Duration;

use interprocess::local_socket::prelude::*;
use serde_json::Value;

use super::socket::bind;

/// A stand-in daemon for client tests outside this crate: bind `socket` now,
/// then on its own thread accept one connection and hold it for `hold` without
/// reading or answering, and close it. A `hold` of zero hangs up at once.
#[cfg(feature = "test-support")]
pub(crate) fn silent_daemon(socket: &str, hold: Duration) -> io::Result<thread::JoinHandle<()>> {
    let listener = bind(socket)?;
    Ok(crate::log::spawn(move || {
        if let Ok(held) = listener.accept() {
            thread::sleep(hold);
            drop(held);
        }
    }))
}

/// A daemon at `socket` that says what a test tells it to: it serves `conns`
/// connections, one after the other, and hands each request to `answer` with
/// the connection's number. The frames `answer` returns are sent, a response
/// under the request's id and a bare string as it is, with no newline; `None`
/// hangs up. The next connection is accepted
/// only once the last one is closed, so a client that keeps a failed one open
/// is never served again.
#[cfg(feature = "test-support")]
pub(crate) fn scripted_daemon(
    socket: &str,
    conns: usize,
    mut answer: impl FnMut(usize, &Value) -> Option<Vec<Value>> + Send + 'static,
) -> io::Result<thread::JoinHandle<()>> {
    let listener = bind(socket)?;
    Ok(crate::log::spawn(move || {
        for n in 0..conns {
            let Ok(stream) = listener.accept() else {
                return;
            };
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            while stream.read_line(&mut line).is_ok_and(|n| n > 0) {
                let request: Value = serde_json::from_str(&line).unwrap_or_default();
                line.clear();
                let Some(frames) = answer(n, &request) else {
                    break;
                };
                for mut frame in frames {
                    if let Value::String(raw) = &frame {
                        let _ = stream.get_mut().write_all(raw.as_bytes());
                        continue;
                    }
                    if frame.get("event").is_none() {
                        frame["id"] = request["id"].clone();
                    }
                    if writeln!(stream.get_mut(), "{frame}").is_err() {
                        break;
                    }
                }
            }
        }
    }))
}
