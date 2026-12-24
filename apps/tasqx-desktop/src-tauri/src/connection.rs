//! The one live daemon connection: who may open it, its reader and writer
//! threads, and how it ends.

use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use crate::events::Sink;
use crate::stream::{open_stream, same_user, shutdown, Stream};

#[cfg(test)]
mod tests;

/// The error string `daemon_connect` returns when a disconnect or a later
/// connect overtook it while it was still opening.
const CONNECT_SUPERSEDED: &str = "connect superseded";

/// The prefix of the error `daemon_connect` returns when nothing listens on
/// the address, followed by `: <address>`. The client turns it into a banner
/// that says so and names the command that starts a daemon (D303).
const DAEMON_NOT_RUNNING: &str = "daemon_not_running";

/// The error string `daemon_send` returns when there is no connection; the
/// client maps it onto its `transport_unavailable` error code.
const TRANSPORT_UNAVAILABLE: &str = "transport_unavailable";

/// The live connection: the queue its writer thread drains, and a handle kept
/// only to shut it down.
struct Connection {
    generation: u64,
    lines: mpsc::Sender<String>,
    stream: Stream,
}

/// The single live connection. `generation` rises on every connect attempt
/// and every disconnect, so a connect still opening can tell it was
/// overtaken, and the threads of a replaced connection can recognise
/// themselves as stale and stay silent. It only changes under the `live`
/// lock, which is what makes the close event exactly once.
#[derive(Default)]
pub(crate) struct Daemon {
    live: Mutex<Option<Connection>>,
    generation: AtomicU64,
}

/// Drop any live connection, silence its threads, and overtake every connect
/// still opening. Answers the new generation, which only a connect reserved by
/// this call may install.
pub(crate) fn reserve(daemon: &Daemon) -> u64 {
    let mut live = daemon.live.lock().expect("daemon connection lock");
    if let Some(conn) = live.take() {
        shutdown(&conn.stream);
    }
    daemon.generation.fetch_add(1, Ordering::SeqCst) + 1
}

/// A disconnect is a reservation nobody claims.
pub(crate) fn close_connection(daemon: &Daemon) {
    reserve(daemon);
}

/// End connection `generation` from one of its own threads. True only for the
/// first caller while it is still the live one, which is the one that emits
/// the close event.
fn end_connection(daemon: &Daemon, generation: u64) -> bool {
    let mut live = daemon.live.lock().expect("daemon connection lock");
    if live.as_ref().map(|conn| conn.generation) != Some(generation) {
        return false;
    }
    daemon.generation.fetch_add(1, Ordering::SeqCst);
    if let Some(conn) = live.take() {
        shutdown(&conn.stream);
    }
    true
}

/// One line per daemon frame until EOF or an I/O error, then one close event.
fn read_lines(sink: impl Sink, daemon: Arc<Daemon>, reader: Stream, generation: u64) {
    let current = || daemon.generation.load(Ordering::SeqCst) == generation;
    let mut reason = "eof".to_string();
    for line in BufReader::new(reader).lines() {
        if !current() {
            return;
        }
        match line {
            Ok(line) => sink.line(line),
            Err(err) => {
                reason = err.to_string();
                break;
            }
        }
    }
    if end_connection(&daemon, generation) {
        sink.closed(reason);
    }
}

/// Write each queued frame in the order `daemon_send` queued it, until the
/// connection is dropped. A failed write ends the connection, and its reason
/// is the close event's.
fn write_lines(
    sink: impl Sink,
    daemon: Arc<Daemon>,
    mut writer: Stream,
    lines: mpsc::Receiver<String>,
    generation: u64,
) {
    for line in lines {
        let write = writer
            .write_all(line.as_bytes())
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush());
        if let Err(err) = write {
            if end_connection(&daemon, generation) {
                sink.closed(err.to_string());
            }
            return;
        }
    }
}

/// Connect to `socket`, replacing any live connection, and start its reader
/// and writer threads. Blocks for as long as the open does. Answers whether the
/// daemon runs as this user (D383).
pub(crate) fn connect<S: Sink + Clone>(
    daemon: &Arc<Daemon>,
    sink: S,
    generation: u64,
    socket: &str,
) -> Result<bool, String> {
    connect_with(daemon, sink, generation, || open_stream(socket)).map_err(|err| {
        if err == DAEMON_NOT_RUNNING {
            format!("{DAEMON_NOT_RUNNING}: {socket}")
        } else {
            err
        }
    })
}

/// The reason a failed open reports. A missing pipe or socket file is "not
/// found", and a Unix socket file a dead daemon left behind refuses the
/// connection: both mean no daemon, which the app explains with a next step.
/// Anything else goes on in the OS's own words.
fn open_failure(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
            DAEMON_NOT_RUNNING.to_string()
        }
        _ => err.to_string(),
    }
}

/// `connect` with the open supplied, so the tests can hold it.
///
/// `generation` comes from `reserve`, which ran in order with every other
/// connect and disconnect. Anything reserved or disconnected since moves the
/// generation on, before the open (which can block for seconds on a busy
/// pipe) or after it, and then nothing is installed: the last request wins,
/// not the last open to finish.
fn connect_with<S: Sink + Clone>(
    daemon: &Arc<Daemon>,
    sink: S,
    generation: u64,
    open: impl FnOnce() -> std::io::Result<Stream>,
) -> Result<bool, String> {
    if daemon.generation.load(Ordering::SeqCst) != generation {
        return Err(CONNECT_SUPERSEDED.to_string());
    }
    let stream = open().map_err(|e| open_failure(&e))?;
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let writer = stream.try_clone().map_err(|e| e.to_string())?;
    let ours = same_user(&stream);
    let (lines, queue) = mpsc::channel();

    let mut live = daemon.live.lock().expect("daemon connection lock");
    if daemon.generation.load(Ordering::SeqCst) != generation {
        drop(live);
        shutdown(&stream);
        return Err(CONNECT_SUPERSEDED.to_string());
    }
    *live = Some(Connection {
        generation,
        lines,
        stream,
    });
    drop(live);

    let (d, s) = (Arc::clone(daemon), sink.clone());
    std::thread::spawn(move || read_lines(s, d, reader, generation));
    let d = Arc::clone(daemon);
    std::thread::spawn(move || write_lines(sink, d, writer, queue, generation));
    Ok(ours)
}

/// Queue one frame for the writer thread. Never blocks on the daemon, so it
/// stays a main-thread command and frames leave in the order they were sent.
pub(crate) fn send(daemon: &Daemon, line: String) -> Result<(), String> {
    let live = daemon.live.lock().expect("daemon connection lock");
    let conn = live.as_ref().ok_or(TRANSPORT_UNAVAILABLE)?;
    conn.lines
        .send(line)
        .map_err(|_| TRANSPORT_UNAVAILABLE.to_string())
}
