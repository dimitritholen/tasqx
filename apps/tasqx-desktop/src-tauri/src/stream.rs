//! The local socket or named pipe a connection runs over.

#[cfg(windows)]
use crate::{
    pipe,
    pipe_owner::{self, Sid},
};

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
/// listens on. A pipe of another user is refused before anything is sent (D383).
#[cfg(unix)]
pub(crate) fn open_stream(socket: &str) -> std::io::Result<Stream> {
    Stream::connect(socket)
}

#[cfg(windows)]
pub(crate) fn open_stream(socket: &str) -> std::io::Result<Stream> {
    open_stream_as(socket, &pipe_owner::current_user()?)
}

/// [`open_stream`] for the user `me`, so that a test can be somebody else.
#[cfg(windows)]
fn open_stream_as(socket: &str, me: &Sid) -> std::io::Result<Stream> {
    use std::io::{Error, ErrorKind};
    use std::os::windows::io::AsHandle;

    let path = if socket.starts_with(r"\\") {
        socket.to_string()
    } else {
        format!(r"\\.\pipe\{socket}")
    };
    let pipe = pipe::Pipe::open(&path).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => Error::other(pipe_owner::locked(socket)),
        _ => e,
    })?;
    pipe_owner::check(pipe.as_handle(), me, socket).map_err(Error::other)?;
    Ok(pipe)
}

/// Whether the daemon at the other end runs as this user. The page offers
/// nothing that sends a secret when it does not (D383).
#[cfg(unix)]
pub(crate) fn same_user(stream: &Stream) -> bool {
    // SAFETY: geteuid only answers a number.
    peer_uid(stream).is_ok_and(|uid| uid == unsafe { libc::geteuid() })
}

/// `open_stream` gives no other stream.
#[cfg(windows)]
pub(crate) fn same_user(_: &Stream) -> bool {
    true
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &Stream) -> std::io::Result<libc::uid_t> {
    use std::os::fd::AsRawFd;

    // SAFETY: all zeros are a valid ucred.
    let mut peer: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let (level, name) = (libc::SOL_SOCKET, libc::SO_PEERCRED);
    let into = (&raw mut peer).cast();
    // SAFETY: the kernel writes at most `size` bytes, the size of `peer`.
    match unsafe { libc::getsockopt(stream.as_raw_fd(), level, name, into, &mut size) } {
        0 => Ok(peer.uid),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn peer_uid(stream: &Stream) -> std::io::Result<libc::uid_t> {
    use std::os::fd::AsRawFd;

    let (mut uid, mut gid) = (0, 0);
    // SAFETY: both point at numbers of this function's own.
    match unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } {
        0 => Ok(uid),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Unblock the reader and writer threads parked on clones of `stream`.
pub(crate) fn shutdown(stream: &Stream) {
    #[cfg(unix)]
    let _ = stream.shutdown(std::net::Shutdown::Both);
    #[cfg(windows)]
    stream.shutdown();
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::CreateNamedPipeW;

    /// A client that is not the owner's refuses, and hangs up without a byte.
    #[test]
    fn a_pipe_of_another_user_is_refused_before_anything_is_sent() {
        let name = format!("tasqx-desktop-theirs-{}", std::process::id());
        let path = format!(r"\\.\pipe\{name}");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let (mode, none) = (PIPE_ACCESS_DUPLEX, std::ptr::null());
        // SAFETY: `wide` ends in a zero and outlives the call.
        let server = unsafe { CreateNamedPipeW(wide.as_ptr(), mode, 0, 1, 512, 512, 0, none) };
        assert_ne!(server, INVALID_HANDLE_VALUE);
        // SAFETY: the pipe was just made and is this test's own.
        let _server = unsafe { OwnedHandle::from_raw_handle(server) };

        // `S-1-5-21-1-2-3-1001`: an ordinary user, of no computer.
        let me = Sid(vec![0x0000_0501, 0x0500_0000, 21, 1, 2, 3, 1001]);
        let why = open_stream_as(&name, &me).err().expect("not theirs to use");
        assert!(why.to_string().contains("sent nothing"), "{why}");

        let (mut byte, mut read) = ([0u8; 1], 0);
        // SAFETY: the buffer is one byte, as the call is told.
        let got = unsafe {
            ReadFile(
                server,
                byte.as_mut_ptr(),
                1,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        let end = std::io::Error::last_os_error().raw_os_error();
        assert_eq!((got, read), (0, 0), "nothing left the client");
        assert_eq!(end, Some(ERROR_BROKEN_PIPE as i32));
    }
}
