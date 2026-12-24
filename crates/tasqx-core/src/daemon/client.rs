//! A client's connection to a daemon: opened, read frame by frame, and closed.
//! A request and its deadline are in `request`.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{RecvHalf, SendHalf};
use serde_json::Value;

use self::bounded::Bounded;
use self::request::REPLY_DEADLINE;
use super::reach::{reach, Unreachable};

mod bounded;
#[cfg(windows)]
mod reply_watchdog;
mod request;

/// A connected client. Wraps the split stream so a single connection can both
/// issue request/response calls and read unsolicited event pushes.
pub struct Conn {
    reader: BufReader<Bounded<RecvHalf>>,
    writer: Bounded<SendHalf>,
    id: u64,
    /// Event pushes observed while a request waits for its correlated response.
    /// `next_frame` drains these first so TTY watch refreshes again and stream
    /// watch emits every event rather than losing the notification.
    pending_events: VecDeque<Value>,
    /// Response envelopes for request IDs other than the active request.
    pending_responses: VecDeque<Value>,
    /// Overrides `reply_deadline_for` for every request on this connection;
    /// `None` in production. Tests set it so a deadline is not 30 seconds long.
    reply_deadline: Option<Duration>,
    /// The error of the request that ended this connection: one that ran past
    /// its deadline, or whose send failed. Part of a frame may have been read
    /// or written, so neither side can find the next frame boundary and every
    /// later call fails with the same error.
    ended: Option<(io::ErrorKind, String)>,
    #[cfg(test)]
    pause_after_send: Option<Duration>,
}

/// Try to connect to a daemon at `socket`. Returns `None` immediately (no
/// hang) if nothing is listening — the CLI uses this to fall back to the
/// in-process path.
pub fn try_connect(socket: &str) -> Option<Conn> {
    connect(socket).ok()
}

/// [`try_connect`], saying why there is no connection. A pipe of another user is
/// refused here, before anything is sent, so for every client (D383).
pub fn connect(socket: &str) -> Result<Conn, Unreachable> {
    let stream = reach(socket)?;
    let (recv, send) = stream.split();
    Ok(Conn {
        reader: BufReader::new(Bounded::new(recv)),
        writer: Bounded::new(send),
        id: 0,
        pending_events: VecDeque::new(),
        pending_responses: VecDeque::new(),
        reply_deadline: None,
        ended: None,
        #[cfg(test)]
        pause_after_send: None,
    })
}

/// On Windows a dropped client closes its pipe now, not whenever interprocess's
/// linger pool gets to it (#1168).
///
/// interprocess 2.4.2's local-socket `flush` is a no-op on Windows (its
/// `named_pipe/local_socket/stream.rs`), so a handle that has written anything
/// is still marked unflushed at drop and is handed to the process-wide linger
/// pool. That pool closes handles in turn, each after a `FlushFileBuffers` that
/// waits for the peer to read everything. One peer that has stopped reading
/// stalls every close queued behind it, and until this client's close lands the
/// daemon's reader sees no EOF and keeps the client's admission slot.
///
/// Nothing is lost by skipping the wait: [`Conn::request`] returns only after
/// the daemon answered, which it does only after reading the frame, and a
/// connection the daemon refused or hung up on is never read again anyway.
#[cfg(windows)]
impl Drop for Conn {
    fn drop(&mut self) {
        let SendHalf::NamedPipe(send) = &self.writer.io;
        send.as_ref().assume_flushed();
    }
}

impl Conn {
    /// Use `deadline` for every request on this connection instead of the
    /// per-method one (D296). Test support only, through
    /// `test_support::set_reply_deadline`: a routed command keeps the default.
    #[cfg(feature = "test-support")]
    pub(crate) fn set_reply_deadline(&mut self, deadline: Duration) {
        self.reply_deadline = Some(deadline);
    }

    /// The error every call on a connection answers once a request ended it.
    fn spent(&self) -> io::Result<()> {
        match &self.ended {
            Some((kind, message)) => Err(io::Error::new(*kind, message.clone())),
            None => Ok(()),
        }
    }

    /// End the connection with `error`, and hand it back.
    fn end(&mut self, error: io::Error) -> io::Error {
        self.ended = Some((error.kind(), error.to_string()));
        error
    }

    /// Have the watchdog cancel this connection's I/O from `deadline` on.
    #[cfg(windows)]
    fn arm(&self, deadline: Instant) -> io::Result<reply_watchdog::Ticket> {
        use std::os::windows::io::{AsHandle, AsRawHandle};
        let RecvHalf::NamedPipe(recv) = &self.reader.get_ref().io;
        let handle = recv.as_handle().as_raw_handle() as usize;
        reply_watchdog::arm(handle, deadline).ok_or_else(|| {
            io::Error::other("could not start the thread that bounds daemon replies")
        })
    }

    /// Write one framed line (appends the newline if absent).
    pub fn send_line(&mut self, line: &str) -> io::Result<()> {
        self.spent()?;
        self.writer.write_all(line.as_bytes())?;
        if !line.ends_with('\n') {
            self.writer.write_all(b"\n")?;
        }
        self.writer.flush()
    }

    /// Read one line; `Ok(None)` on EOF (daemon gone).
    pub fn read_line(&mut self) -> io::Result<Option<String>> {
        self.spent()?;
        let mut s = String::new();
        let n = self.reader.read_line(&mut s)?;
        if n == 0 {
            Ok(None)
        } else {
            Ok(Some(s))
        }
    }

    /// Read and classify one frame directly from the transport, without
    /// consulting either retained inbox.
    fn read_wire_frame(&mut self) -> io::Result<Option<Frame>> {
        loop {
            let Some(line) = self.read_line()? else {
                return Ok(None);
            };
            if let Some(frame) = Frame::parse(&line)? {
                return Ok(Some(frame));
            }
        }
    }

    /// Wait for the first bytes of a frame, leaving them in the reader; `false`
    /// at the end of the connection. A signal does not end the wait: on Unix a
    /// read with a timeout is interrupted by one (`watch` hears `SIGWINCH`).
    fn frame_started(&mut self) -> io::Result<bool> {
        loop {
            match self.reader.fill_buf() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                filled => return filled.map(|bytes| !bytes.is_empty()),
            }
        }
    }

    /// Surface retained events first, then unrelated responses, then new wire
    /// input. Events take priority because each one is a dirty signal for TTY
    /// watch and an individually emitted record for non-TTY watch.
    ///
    /// Waits for a frame to start for as long as that takes. One that has
    /// started must be whole within the reply deadline (D296): a peer that
    /// stops half way fails the call with [`io::ErrorKind::TimedOut`], and the
    /// connection is spent.
    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        self.spent()?;
        if let Some(v) = self.pending_events.pop_front() {
            return Ok(Some(Frame::Event(v)));
        }
        if let Some(v) = self.pending_responses.pop_front() {
            return Ok(Some(Frame::Response(v)));
        }
        let limit = self.reply_deadline.unwrap_or(REPLY_DEADLINE);
        loop {
            if !self.frame_started()? {
                return Ok(None);
            }
            let Some(line) = self.within(limit, Self::read_line)? else {
                return Ok(None);
            };
            if let Some(frame) = Frame::parse(&line)? {
                return Ok(Some(frame));
            }
        }
    }

    /// Wait up to `limit` for [`Conn::next_frame`] to have something to say,
    /// the end of the connection included; `false` when nothing came. A caller
    /// with work of its own to do on a clock waits here instead of in the read.
    ///
    /// Nothing is taken off the wire, so an expired wait loses nothing and
    /// leaves the connection as it was, where an expired request spends it.
    pub fn wait_frame(&mut self, limit: Duration) -> io::Result<bool> {
        self.spent()?;
        if !self.pending_events.is_empty()
            || !self.pending_responses.is_empty()
            || !self.reader.buffer().is_empty()
        {
            return Ok(true);
        }
        let deadline = Instant::now().checked_add(limit);
        #[cfg(windows)]
        let ticket = deadline.map(|deadline| self.arm(deadline)).transpose()?;
        self.set_deadline(deadline);
        let outcome = self.frame_started();
        self.set_deadline(None);
        #[cfg(windows)]
        drop(ticket);
        match outcome {
            Ok(_) => Ok(true),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }
}

/// A line read from the daemon: either an unsolicited event or a response.
pub enum Frame {
    /// An unsolicited push (a `task.changed` broadcast). It carries an `event`
    /// key and no request id, and it is the `event` key the reader classifies
    /// on: id-absence cannot be the test, because the transport-level refusal
    /// `unavailable_envelope` builds is id-less too and has to arrive as a
    /// [`Frame::Response`] for [`Conn::request`] to turn it into
    /// `ConnectionRefused` rather than park it as a push nobody is waiting for.
    /// Correlating a push with a pending request is what this enum exists to
    /// make impossible.
    Event(Value),
    /// The correlated answer to a request this client sent.
    Response(Value),
}

impl Frame {
    /// One line off the wire; `None` for a blank one.
    fn parse(line: &str) -> io::Result<Option<Frame>> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(line)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Some(if v.get("event").is_some() {
            Frame::Event(v)
        } else {
            Frame::Response(v)
        }))
    }
}

#[cfg(test)]
mod tests;
