//! Reaching a daemon: a stream to one of this user, or why there is none.

use std::fmt;

use interprocess::local_socket::Stream;

#[cfg(windows)]
use super::pipe_owner::{self, Sid};
use super::socket::connect_stream;

/// Why there is no connection to a daemon. In no case was anything sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreachable {
    /// Nothing answers at the address.
    NoDaemon,
    /// Something has the address, and the system does not let this user open it
    /// (Windows). In the words for the person who asked.
    Locked(String),
    /// Something of another user has the address (Windows, D383). In the words
    /// for the person who asked.
    NotOurs(String),
}

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unreachable::NoDaemon => f.write_str("no daemon reachable"),
            Unreachable::Locked(why) | Unreachable::NotOurs(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Unreachable {}

/// Open a stream to the daemon at `socket`, of which the other end is this
/// user's. On Unix the socket's rights see to that: it is 0600, in a folder that
/// only its user can write in (D383).
#[cfg(unix)]
pub(super) fn reach(socket: &str) -> Result<Stream, Unreachable> {
    connect_stream(socket).map_err(|_| Unreachable::NoDaemon)
}

#[cfg(windows)]
pub(super) fn reach(socket: &str) -> Result<Stream, Unreachable> {
    let me = pipe_owner::current_user().map_err(|e| {
        Unreachable::NotOurs(format!(
            "tasqx cannot see which user it runs as ({e}), so it does not use the pipe `{socket}`"
        ))
    })?;
    reach_as(socket, &me)
}

/// [`reach`] for the user `me`, so that a test can be somebody else.
#[cfg(windows)]
pub(super) fn reach_as(socket: &str, me: &Sid) -> Result<Stream, Unreachable> {
    use std::os::windows::io::AsHandle;

    let stream = connect_stream(socket).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => Unreachable::Locked(pipe_owner::locked(socket)),
        _ => Unreachable::NoDaemon,
    })?;
    let Stream::NamedPipe(pipe) = &stream;
    pipe_owner::check(pipe.inner().as_handle(), me, socket).map_err(Unreachable::NotOurs)?;
    Ok(stream)
}

#[cfg(all(test, windows))]
mod tests;
