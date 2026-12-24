//! `watch`'s side of the daemon connection: read the queue, wait for a push,
//! and connect again when it is lost.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::daemon::{self, Unreachable};

use super::watch;

/// The reconnect backoff `run_watch` uses once a subscribed connection dies
/// mid-session (#236.5): starts short so a daemon restart (an upgrade, a
/// crash) is barely noticed, and caps so a pane left open for a day polls at
/// a sane rate rather than spinning.
const WATCH_RECONNECT_INITIAL_DELAY: Duration = Duration::from_millis(200);

const WATCH_RECONNECT_MAX_DELAY: Duration = Duration::from_secs(10);

/// Block until a new connection to `socket` is up, subscribed, and has
/// answered with a fresh queue, retrying with exponential backoff: the pane is
/// meant to be left open for a day, so a daemon restart, an upgrade, or
/// `daemon.idle_timeout` firing must not kill the view permanently (#236.5).
/// `wait` hears each delay and sleeps it.
///
/// One backoff covers all three steps, so a daemon that takes the subscription
/// and drops the read is retried no faster than one that is not there. The
/// caller drops its failed connection first, and each one that fails here is
/// dropped before the wait. Returns an error only when the daemon refuses the
/// question, or when the address is no longer this user's; otherwise the way
/// out is the user asking (Ctrl-C / SIGTERM).
pub(super) fn watch_reconnect(
    socket: &str,
    filter: &str,
    mut wait: impl FnMut(Duration),
) -> Result<(daemon::Conn, Value), String> {
    let mut delay = WATCH_RECONNECT_INITIAL_DELAY;
    loop {
        match daemon::connect(socket) {
            Ok(conn) => {
                if let Some(live) = watch_again(conn, filter)? {
                    return Ok(live);
                }
            }
            Err(Unreachable::NoDaemon) => {}
            // Another program took the name while the daemon was away (D383).
            Err(why) => return Err(why.to_string()),
        }
        wait(delay);
        delay = (delay * 2).min(WATCH_RECONNECT_MAX_DELAY);
    }
}

/// Subscribe on a new connection and read the queue; `None` when it is lost.
fn watch_again(
    mut conn: daemon::Conn,
    filter: &str,
) -> Result<Option<(daemon::Conn, Value)>, String> {
    if conn.subscribe().is_err() {
        return Ok(None);
    }
    watch_first(conn, filter)
}

/// The queue read for the first time over the connection `watch` opened with.
/// `None` when that connection died under it, which is then retried like any
/// later loss; an error only when the daemon refused the question.
pub(super) fn watch_first(
    mut conn: daemon::Conn,
    filter: &str,
) -> Result<Option<(daemon::Conn, Value)>, String> {
    match watch_fetch(&mut conn, filter) {
        Ok(result) => Ok(Some((conn, result))),
        Err(Fetch::Refused(e)) => Err(e),
        Err(Fetch::Lost) => Ok(None),
    }
}

/// The connection's side of `watch_screen`: one [`watch::Update`] per push
/// and one every `refresh`, until nobody is listening. No connection means the
/// one it had is lost, and closed: reaching the daemon again comes first.
pub(super) fn watch_feed(
    mut conn: Option<daemon::Conn>,
    socket: &str,
    filter: &str,
    refresh: Duration,
    tx: &std::sync::mpsc::Sender<watch::Update>,
) {
    use watch::Update;
    let mut read = Instant::now();
    loop {
        let Some(live) = conn.as_mut() else {
            let update = match watch_reconnect(socket, filter, std::thread::sleep) {
                Ok((fresh, result)) => {
                    conn = Some(fresh);
                    read = Instant::now();
                    Update::Queue { result, dropped: 0 }
                }
                Err(e) => Update::Refused(e),
            };
            if tx.send(update).is_err() || conn.is_none() {
                return;
            }
            continue;
        };
        let update = match watch_news(live, refresh.saturating_sub(read.elapsed())) {
            News::Nothing => continue,
            News::Lost => Update::Lost,
            News::Stale { dropped } => match watch_fetch(live, filter) {
                Ok(result) => {
                    read = Instant::now();
                    Update::Queue { result, dropped }
                }
                Err(Fetch::Refused(e)) => {
                    let _ = tx.send(Update::Refused(e));
                    return;
                }
                Err(Fetch::Lost) => Update::Lost,
            },
        };
        if let Update::Lost = update {
            // Closed before the next one is opened: a daemon that stopped
            // answering still counts it against its limit.
            conn = None;
        }
        if tx.send(update).is_err() {
            return;
        }
    }
}

/// What a wait on a subscribed connection came to.
enum News {
    /// A frame that says nothing about the queue.
    Nothing,
    /// The queue must be read again: somebody changed something, `dropped` of
    /// those changes were not pushed one by one, or the clock moved on.
    Stale {
        dropped: i64,
    },
    Lost,
}

/// Wait for a push, but no longer than `limit`.
fn watch_news(conn: &mut daemon::Conn, limit: Duration) -> News {
    match conn.wait_frame(limit) {
        Ok(false) => News::Stale { dropped: 0 },
        Ok(true) => match conn.next_frame() {
            Ok(Some(daemon::Frame::Event(evt))) => News::Stale {
                dropped: evt
                    .pointer("/data/dropped")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            },
            // A stray response (none expected here) is harmless.
            Ok(Some(daemon::Frame::Response(_))) => News::Nothing,
            Ok(None) | Err(_) => News::Lost,
        },
        Err(_) => News::Lost,
    }
}

/// Why [`watch_fetch`] has no answer.
enum Fetch {
    /// The connection died under the request; another may still answer it.
    Lost,
    /// The daemon answered, with an error: asking again changes nothing.
    Refused(String),
}

/// The queue `watch` shows, hottest first, over the socket.
fn watch_fetch(conn: &mut daemon::Conn, filter: &str) -> Result<Value, Fetch> {
    let params = json!({ "filter": filter, "sort": ["-urgency"] });
    let mut env = conn
        .request("task.list", &params)
        .map_err(|_| Fetch::Lost)?;
    if env.get("ok") != Some(&Value::Bool(true)) {
        return Err(Fetch::Refused(format!(
            "daemon error: {}",
            env.get("error").map(|e| e.to_string()).unwrap_or_default()
        )));
    }
    // Taken, not cloned: this reads the whole working set on every push.
    Ok(env
        .as_object_mut()
        .and_then(|o| o.remove("result"))
        .unwrap_or(Value::Null))
}
