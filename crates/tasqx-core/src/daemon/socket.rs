//! The local socket: its name on each platform, bind, connect and clean up.

use std::io;

use interprocess::local_socket::prelude::*;
#[cfg(unix)]
use interprocess::local_socket::GenericFilePath;
#[cfg(windows)]
use interprocess::local_socket::GenericNamespaced;
use interprocess::local_socket::{Listener, ListenerOptions, Stream};

/// On Windows, map an arbitrary `--socket` string onto a valid named-pipe name.
/// A bare, already-safe name (e.g. the default `tasqx-default`) is used as-is,
/// so the pipe is `\\.\pipe\tasqx-default`; a filesystem-looking path is
/// sanitized and given a stable hash suffix so distinct paths never collide.
#[cfg(windows)]
fn win_pipe_name(raw: &str) -> String {
    let safe = !raw.is_empty()
        && raw.len() <= 200
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if safe {
        return raw.to_string();
    }
    let mut base = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
            base.push(c);
        } else {
            base.push('_');
        }
    }
    if base.len() > 80 {
        base.truncate(80);
    }
    // FNV-1a over the full raw string for a stable, collision-resistant suffix.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in raw.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("tasqx-{base}-{:08x}", h as u32)
}

/// Check `socket` against the platform's real `sockaddr_un.sun_path` capacity
/// before handing it to `interprocess`, and fail with the actual and maximum
/// lengths plus a remedy when it does not fit (#236.3). `interprocess` itself
/// refuses an over-long path, but its message names the field
/// (`sun_path`) and not the numbers or what to do about it — exactly the term
/// that means nothing to someone who has never seen a `sockaddr_un`. The
/// default socket address is derived from `XDG_RUNTIME_DIR`, which containers,
/// WSL and sandboxes routinely set to something long, so this is reachable
/// without the user choosing anything unusual.
#[cfg(unix)]
fn check_unix_socket_path_length(socket: &str) -> io::Result<()> {
    // `sockaddr_un.sun_path` is a fixed-size byte array whose length is a
    // libc/platform detail (108 on Linux, 104 on the BSDs and macOS) — reading
    // it off the real struct, as `interprocess` does internally, is what keeps
    // this check honest on every OS in CI rather than hardcoding one number
    // that is wrong on the others.
    let capacity = unsafe { std::mem::zeroed::<libc::sockaddr_un>() }
        .sun_path
        .len();
    // The kernel counts the trailing NUL terminator as part of the path's
    // storage, so the path's own byte length must leave room for it.
    let max_len = capacity - 1;
    let len = socket.len();
    if len > max_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "socket path exceeds the {max_len}-byte sun_path limit (this path is \
                 {len}). Choose a shorter --socket path, e.g. under /tmp."
            ),
        ));
    }
    Ok(())
}

/// Bind a blocking listener at `socket`. On Unix a stale socket file left by a
/// crashed daemon is removed first (DESIGN §2: no custom lockfile, but a dead
/// path must not wedge a restart).
pub(super) fn bind(socket: &str) -> io::Result<Listener> {
    #[cfg(windows)]
    {
        let s = win_pipe_name(socket);
        let name = s.as_str().to_ns_name::<GenericNamespaced>()?;
        ListenerOptions::new().name(name).create_sync()
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        remove_if_stale(socket);
        if let Some(parent) = std::path::Path::new(socket).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        check_unix_socket_path_length(socket)?;
        let name = socket.to_fs_name::<GenericFilePath>()?;
        let listener = ListenerOptions::new().name(name).create_sync()?;
        if let Err(error) = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(socket);
            return Err(error);
        }
        Ok(listener)
    }
}

/// Open a client stream to `socket`. Fails fast if no daemon is listening.
pub(super) fn connect_stream(socket: &str) -> io::Result<Stream> {
    #[cfg(windows)]
    {
        let s = win_pipe_name(socket);
        let name = s.as_str().to_ns_name::<GenericNamespaced>()?;
        Stream::connect(name)
    }
    #[cfg(unix)]
    {
        let name = socket.to_fs_name::<GenericFilePath>()?;
        Stream::connect(name)
    }
}

#[cfg(unix)]
fn remove_if_stale(socket: &str) {
    let p = std::path::Path::new(socket);
    if p.exists() && connect_stream(socket).is_err() {
        let _ = std::fs::remove_file(p);
    }
}

/// Remove the Unix socket file on clean shutdown (no-op for Windows pipes,
/// which vanish with the last handle).
pub(super) fn cleanup(socket: &str) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(socket);
    }
    #[cfg(windows)]
    {
        let _ = socket;
    }
}

#[cfg(all(test, unix))]
mod tests;
