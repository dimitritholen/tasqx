//! The connections refused over the client limit (D327), or because the daemon is
//! leaving (#247).

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::Stream;

use super::admission::MAX_CONCURRENT_CLIENTS;
use super::envelopes::unavailable_envelope;

/// How long a refused connection is kept open for its client to finish sending
/// and read the refusal (D327). A client that hangs up ends it sooner on Unix.
const REFUSED_HOLD: Duration = Duration::from_secs(5);

/// How many refused connections are kept at once; the oldest makes room.
pub(super) const MAX_REFUSED_HELD: usize = 64;

/// What a client over the limit is told.
pub(super) fn limit_reached() -> String {
    format!(
        "daemon client limit ({MAX_CONCURRENT_CLIENTS}) reached; retry after a client disconnects"
    )
}

/// The refused connections, kept open until each client
/// has had time to read why (D327).
///
/// Closing one right after the refusal was written lost the refusal: a client
/// sends its request before it reads, and a send to a closed socket fails. So
/// the bytes a refused client sends are read and thrown away; none of them is
/// ever run.
///
/// The accept loop owns this and never blocks on it: every stream is
/// nonblocking, and there is no thread or queue per refused client. `held` is
/// all there is: a connection that leaves it is closed, read or not.
#[derive(Default)]
pub(super) struct RefusedClients {
    held: VecDeque<(Stream, Instant)>,
}

impl RefusedClients {
    /// Tell the client `why` it is refused, and keep the connection. The id-less
    /// response is transport-level: it does not answer any one request.
    pub(super) fn refuse(&mut self, mut stream: Stream, why: &str, now: Instant) {
        let response = unavailable_envelope(why);
        let told = stream
            .set_nonblocking(true)
            .and_then(|()| stream.write_all(format!("{response}\n").as_bytes()));
        // Without this, dropping the stream hands an unread pipe to
        // interprocess's linger pool, which waits for the client without a
        // limit (see `Drop for Conn`).
        #[cfg(windows)]
        {
            let Stream::NamedPipe(pipe) = &stream;
            pipe.inner().assume_flushed();
        }
        if told.is_err() {
            return;
        }
        if self.held.len() >= MAX_REFUSED_HELD {
            self.held.pop_front();
        }
        self.held.push_back((stream, now + REFUSED_HOLD));
    }

    /// Whether a refused client may still have to read why.
    pub(super) fn any(&self) -> bool {
        !self.held.is_empty()
    }

    /// Discard what the refused clients have sent, and close the connections
    /// that are done or out of time.
    pub(super) fn drain(&mut self, now: Instant) {
        self.held
            .retain_mut(|(stream, until)| now < *until && !discard_input(stream));
    }
}

/// Read and drop one buffer of what `stream` holds: a pass over every held
/// client has to stay short, because no one is admitted meanwhile. Answers
/// whether the client is known to be gone.
fn discard_input(stream: &mut impl Read) -> bool {
    match stream.read(&mut [0u8; 16 * 1024]) {
        // Interprocess answers a nonblocking read of an empty pipe with the
        // same 0 as a closed one, so on Windows only the hold ends it.
        Ok(0) => cfg!(unix),
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        ),
    }
}

#[cfg(test)]
mod tests;
