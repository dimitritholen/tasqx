//! One request on a [`Conn`]: how long it may take (D296), the answer that belongs
//! to it, and the refusal behind a send that failed (D327).

use std::io;
#[cfg(test)]
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{Conn, Frame};

/// How long a client looks for a refusal after its send failed (D327).
const REFUSAL_READ_LIMIT: Duration = Duration::from_secs(1);

/// How long [`Conn::request`] waits for a daemon's answer, from the moment it
/// starts sending (D296).
///
/// Before it there was no limit at all: a daemon that accepted the connection
/// and then stopped answering (a deadlock, a long tick under the engine mutex)
/// hung every routed command, and every TUI and board client, for ever. A
/// daemon that stops answering is now said, the way D74/D106 say a daemon that
/// leaves. Thirty seconds is far past any ordinary answer, which takes
/// milliseconds even on a 5k-task store, and short enough that a person at a
/// prompt is not left wondering.
pub(super) const REPLY_DEADLINE: Duration = Duration::from_secs(30);

/// The deadline for [`BULK_METHODS`]: a whole store or a whole docs folder
/// moved in one request, which a daemon can honestly spend minutes on. Cutting
/// the client off there would report a failure for a write that then lands.
const BULK_REPLY_DEADLINE: Duration = Duration::from_secs(10 * 60);

/// Methods whose single request can legitimately outlast [`REPLY_DEADLINE`].
///
/// The two reports are here because a date-scoped answer still replays the
/// relevant events across the whole store (`report.outcomes`) or rebuilds every
/// tracked interval (`report.summary`), so their cost grows with the store's
/// history rather than with the window asked for.
const BULK_METHODS: &[&str] = &[
    "store.import",
    "store.export",
    "memory.import",
    "memory.refresh",
    "report.outcomes",
    "report.summary",
];

fn reply_deadline_for(method: &str) -> Duration {
    if BULK_METHODS.contains(&method) {
        BULK_REPLY_DEADLINE
    } else {
        REPLY_DEADLINE
    }
}

/// The error a request that ran past its deadline answers with. It does not
/// claim the request failed: the daemon may be busy rather than stuck, and a
/// write it is still holding may yet land.
fn reply_timeout(after: Duration) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!(
            "daemon did not answer in {}s; it may be wedged or still busy, and a write \
             it was sent may still land, so check the store before retrying. To go on \
             without it, run the command with --no-daemon and $TASQX_DB naming the \
             daemon's store; `tasqx watch` and `tasqx board` need a daemon, so restart \
             it for those",
            after.as_secs_f64()
        ),
    )
}

impl Conn {
    /// Send a request envelope and return the correlated response envelope,
    /// retaining event pushes and responses for other IDs that arrive while
    /// waiting. Safe to call on a subscribed connection.
    ///
    /// Bounded by a reply deadline (D296): 30 s, or longer for the bulk methods
    /// (`store.import`, `memory.import` and their kin). Past it the call fails with
    /// [`io::ErrorKind::TimedOut`] and the connection is spent.
    pub fn request(&mut self, method: &str, params: &Value) -> io::Result<Value> {
        self.request_as(None, method, params)
    }

    /// [`Conn::request`] with the envelope's `actor` set, so the events the
    /// call writes name who made it (#638: the board sends `board`).
    pub(crate) fn request_as(
        &mut self,
        actor: Option<&str>,
        method: &str,
        params: &Value,
    ) -> io::Result<Value> {
        self.spent()?;
        let limit = self
            .reply_deadline
            .unwrap_or_else(|| reply_deadline_for(method));
        // An answer that arrives in time can still be handed back late: parsing
        // a large frame takes time no transport check sees. So the deadline is
        // checked once more on the way out.
        self.within(limit, |conn| {
            let answer = conn.exchange(actor, method, params)?;
            conn.within_deadline().map(|()| answer)
        })
    }

    /// Run `io` with `limit` for all of its reads and writes together. Past it
    /// the call fails and the connection is spent.
    pub(super) fn within<T>(
        &mut self,
        limit: Duration,
        io: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        // A limit too far off for `Instant` to hold is no deadline at all,
        // rather than a panic in the addition.
        let deadline = Instant::now().checked_add(limit);
        #[cfg(windows)]
        let _ticket = deadline.map(|deadline| self.arm(deadline)).transpose()?;
        self.set_deadline(deadline);
        let outcome = io(self);
        self.set_deadline(None);
        match outcome {
            // Only the deadline produces these on a blocking connection: the
            // socket timeout (`WouldBlock` on Unix), a refused call or an
            // expired check ([`Bounded`], [`Conn::within_deadline`]) or the
            // watchdog's cancel (`TimedOut`).
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                Err(self.end(reply_timeout(limit)))
            }
            other => other,
        }
    }

    /// `TimedOut` once the current request's deadline has passed. For the
    /// steps no transport call guards: an answer already queued in
    /// `pending_responses` or buffered in the reader, and the parse.
    fn within_deadline(&self) -> io::Result<()> {
        match self.writer.deadline {
            Some(deadline) if Instant::now() >= deadline => {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            }
            _ => Ok(()),
        }
    }

    /// Apply `deadline` to both halves, or lift it with `None`.
    pub(super) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.reader.get_mut().deadline = deadline;
        self.writer.deadline = deadline;
    }

    /// One request's send and its wait for the correlated answer. Every
    /// underlying read and write is bounded by the deadline [`Conn::request_as`]
    /// set on the halves.
    fn exchange(&mut self, actor: Option<&str>, method: &str, params: &Value) -> io::Result<Value> {
        self.id += 1;
        let request_id = json!(self.id);
        let mut env = json!({
            "tasqx": crate::API_VERSION,
            "id": request_id,
            "method": method,
            "params": params,
        });
        if let Some(a) = actor {
            env["actor"] = json!(a);
        }
        if let Err(e) = self.send_line(&env.to_string()) {
            let e = self.refusal_behind(e);
            return Err(self.end(e));
        }
        #[cfg(test)]
        if let Some(pause) = self.pause_after_send {
            thread::sleep(pause);
        }

        self.within_deadline()?;
        if let Some(i) = self
            .pending_responses
            .iter()
            .position(|response| response.get("id") == Some(&request_id))
        {
            return Ok(self
                .pending_responses
                .remove(i)
                .expect("position came from this queue"));
        }

        loop {
            self.within_deadline()?;
            match self.read_wire_frame()? {
                None => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "daemon closed the connection",
                    ))
                }
                Some(Frame::Event(v)) => self.pending_events.push_back(v),
                Some(Frame::Response(v)) if v.get("id") == Some(&request_id) => return Ok(v),
                Some(Frame::Response(v)) => match refusal(&v) {
                    Some(refused) => return Err(refused),
                    None => self.pending_responses.push_back(v),
                },
            }
        }
    }

    /// What a failed send answers: the refusal the daemon wrote before it
    /// closed, if there is one, and otherwise the send's own error (D327).
    /// A send that ran out of time says nothing about a closed daemon, so it
    /// is not followed by a read. The read gets [`REFUSAL_READ_LIMIT`], because
    /// a failed send does not prove that the daemon stopped writing.
    fn refusal_behind(&mut self, sent: io::Error) -> io::Error {
        if matches!(
            sent.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ) {
            return sent;
        }
        let limit = Instant::now() + REFUSAL_READ_LIMIT;
        let limit = self.writer.deadline.map_or(limit, |d| d.min(limit));
        self.set_deadline(Some(limit));
        #[cfg(windows)]
        let Ok(_ticket) = self.arm(limit) else {
            return sent;
        };
        while let Ok(Some(frame)) = self.read_wire_frame() {
            if let Frame::Response(v) = frame {
                if let Some(refused) = refusal(&v) {
                    return refused;
                }
            }
        }
        sent
    }

    /// Subscribe to live `task.changed` pushes on this connection.
    ///
    /// An answer that is not `ok: true` is an error: nobody was registered, so
    /// no push will come, and a caller that waits for one waits for good.
    pub fn subscribe(&mut self) -> io::Result<()> {
        let answer = self.request("subscribe", &json!({}))?;
        if answer.get("ok") == Some(&Value::Bool(true)) {
            return Ok(());
        }
        let message = answer
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("the daemon did not accept the subscription");
        Err(io::Error::other(message.to_string()))
    }
}

/// The error an `unavailable_envelope` stands for, or `None` for any other
/// response, an id-less `bad_request` included.
fn refusal(v: &Value) -> Option<io::Error> {
    let error = v.get("error")?;
    if v.get("id").is_some() || error.get("code")?.as_str() != Some("unavailable") {
        return None;
    }
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("daemon refused the connection");
    Some(io::Error::new(io::ErrorKind::ConnectionRefused, message))
}

#[cfg(test)]
mod tests;
