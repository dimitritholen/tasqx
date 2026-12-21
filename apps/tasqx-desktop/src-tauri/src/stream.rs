//! The local socket or named pipe a connection runs over.

#[cfg(windows)]
use crate::pipe;

/// The connection handle. `std::os::unix::net::UnixStream` and `pipe::Pipe`
/// both read, write and `try_clone`, which is the whole interface used here, so
/// one code path covers both platforms.
#[cfg(unix)]
pub(crate) type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub(crate) type Stream = pipe::Pipe;

/// Open a client stream. Unix connects to the socket path; Windows opens the
/// named pipe for overlapped read and write (see `pipe`), waiting out a busy
/// pipe as `connect_stream` in crates/tasqx-core/src/daemon/socket.rs does through
/// `interprocess`. A bare name is given the `\\.\pipe\` prefix the daemon
/// listens on.
#[cfg(unix)]
pub(crate) fn open_stream(socket: &str) -> std::io::Result<Stream> {
    Stream::connect(socket)
}

#[cfg(windows)]
pub(crate) fn open_stream(socket: &str) -> std::io::Result<Stream> {
    let path = if socket.starts_with(r"\\") {
        socket.to_string()
    } else {
        format!(r"\\.\pipe\{socket}")
    };
    pipe::Pipe::open(&path)
}

/// Unblock the reader and writer threads parked on clones of `stream`.
pub(crate) fn shutdown(stream: &Stream) {
    #[cfg(unix)]
    let _ = stream.shutdown(std::net::Shutdown::Both);
    #[cfg(windows)]
    stream.shutdown();
}
