//! A transport half that keeps to the deadline of the current request.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use interprocess::local_socket::{RecvHalf, SendHalf};

/// One half of the client transport, with the current request's deadline
/// applied to every underlying `read` and `write` (D296).
///
/// The deadline is one instant for the whole request. `BufRead::read_line` and
/// `write_all` make as many calls as the bytes need, so a bound set once around
/// a frame gave each of those calls the whole remaining time again, and a peer
/// that dripped a reply a byte at a time held the client for as long as it
/// liked. Here every call first refuses if the deadline has passed. On Unix it
/// then sets the socket timeout to exactly what is left. On Windows the
/// watchdog cancels the call that is blocked when the deadline passes.
pub(super) struct Bounded<T> {
    pub(super) io: T,
    pub(super) deadline: Option<Instant>,
    /// Whether a socket timeout is set and must be lifted before an unbounded
    /// call (Unix; never set on Windows).
    timeout_set: bool,
}

impl<T: SocketTimeout> Bounded<T> {
    pub(super) fn new(io: T) -> Self {
        Bounded {
            io,
            deadline: None,
            timeout_set: false,
        }
    }

    fn before_io(&mut self) -> io::Result<()> {
        match self.deadline {
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::Error::from(io::ErrorKind::TimedOut));
                }
                match self.io.set_socket_timeout(Some(left)) {
                    Ok(set) => self.timeout_set = set,
                    Err(e) if closed_by_peer(&e) => {}
                    Err(e) => return Err(e),
                }
            }
            None if self.timeout_set => match self.io.set_socket_timeout(None) {
                Ok(_) => self.timeout_set = false,
                Err(e) if closed_by_peer(&e) => {}
                Err(e) => return Err(e),
            },
            None => {}
        }
        Ok(())
    }
}

/// Whether a failure to set a socket timeout only says that the peer closed:
/// macOS answers `EINVAL` for that. No timeout is needed then, because a call
/// on a closed socket cannot block: a read returns what the peer left and then
/// EOF, and a write fails.
fn closed_by_peer(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::InvalidInput
}

impl<T: Read + SocketTimeout> Read for Bounded<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.before_io()?;
        self.io.read(buf)
    }
}

impl<T: Write + SocketTimeout> Write for Bounded<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.before_io()?;
        self.io.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}

/// The socket's own I/O timeout, where the platform has one. Answers whether a
/// timeout is now set.
pub(super) trait SocketTimeout {
    fn set_socket_timeout(&self, timeout: Option<Duration>) -> io::Result<bool>;
}

impl SocketTimeout for RecvHalf {
    #[cfg(unix)]
    fn set_socket_timeout(&self, timeout: Option<Duration>) -> io::Result<bool> {
        use interprocess::local_socket::traits::RecvHalf as _;
        self.set_timeout(timeout).map(|()| timeout.is_some())
    }

    /// Named pipes have none; the reply watchdog stands in.
    #[cfg(windows)]
    fn set_socket_timeout(&self, _: Option<Duration>) -> io::Result<bool> {
        Ok(false)
    }
}

impl SocketTimeout for SendHalf {
    #[cfg(unix)]
    fn set_socket_timeout(&self, timeout: Option<Duration>) -> io::Result<bool> {
        use interprocess::local_socket::traits::SendHalf as _;
        self.set_timeout(timeout).map(|()| timeout.is_some())
    }

    #[cfg(windows)]
    fn set_socket_timeout(&self, _: Option<Duration>) -> io::Result<bool> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
