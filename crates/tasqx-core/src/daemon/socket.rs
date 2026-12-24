//! The local socket: its name on each platform, bind, connect and clean up.

use std::io;

use interprocess::local_socket::prelude::*;
#[cfg(unix)]
use interprocess::local_socket::GenericFilePath;
#[cfg(windows)]
use interprocess::local_socket::GenericNamespaced;
use interprocess::local_socket::{Listener, ListenerOptions, Stream};
#[cfg(windows)]
use interprocess::os::windows::{
    local_socket::ListenerOptionsExt,
    security_descriptor::{
        AsSecurityDescriptorExt, AsSecurityDescriptorMutExt, SecurityDescriptor,
    },
};

#[cfg(windows)]
use super::pipe_owner;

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

/// A daemon's listener, and the name clients find it by.
///
/// On Unix that name is a file, and it stays when the listener closes. This
/// removes it, once, and only while it is the file this listener was bound to:
/// as soon as it is gone the next daemon may bind there, and that one's file is
/// not ours to remove.
#[derive(Debug)]
pub(super) struct Bound {
    // Before the listener, so that it drops first. An open listener keeps its
    // inode, so no other file can have the same number while it is compared.
    #[cfg(unix)]
    file: SocketFile,
    listener: Listener,
}

impl std::ops::Deref for Bound {
    type Target = Listener;

    fn deref(&self) -> &Listener {
        &self.listener
    }
}

impl Bound {
    /// Let nobody new find the listener, which stays open for who came already.
    /// Nothing to do for a Windows pipe, whose name goes with its last handle.
    pub(super) fn remove_name(&mut self) {
        #[cfg(unix)]
        self.file.remove();
    }
}

#[cfg(unix)]
#[derive(Debug)]
struct SocketFile {
    path: String,
    /// Device and inode; `None` once there is nothing of ours to remove.
    id: Option<(u64, u64)>,
}

#[cfg(unix)]
impl SocketFile {
    fn at(path: &str) -> Self {
        Self {
            path: path.to_string(),
            id: Self::id(path),
        }
    }

    fn id(path: &str) -> Option<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }

    fn remove(&mut self) {
        let ours = self.id.take();
        if ours.is_some() && ours == Self::id(&self.path) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(unix)]
impl Drop for SocketFile {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Bind a blocking listener at `socket`. On Unix a stale socket file left by a
/// crashed daemon is removed first (DESIGN §2: no custom lockfile, but a dead
/// path must not wedge a restart).
pub(super) fn bind(socket: &str) -> io::Result<Bound> {
    #[cfg(windows)]
    {
        let s = win_pipe_name(socket);
        let name = s.as_str().to_ns_name::<GenericNamespaced>()?;
        let listener = ListenerOptions::new()
            .name(name)
            .security_descriptor(of_this_user()?)
            .create_sync()
            .map_err(|e| name_taken(e, socket))?;
        Ok(Bound { listener })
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
        // The listener's own reclaim removes whatever has the name when it drops,
        // the next daemon's file too.
        let listener = ListenerOptions::new()
            .name(name)
            .reclaim_name(false)
            .create_sync()?;
        let file = SocketFile::at(socket);
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
        Ok(Bound { file, listener })
    }
}

/// Rights that name this user as the owner and leave the rest to the system: an
/// elevated daemon's pipe would belong to the group Administrators, and a client
/// could not tell whose it is (D383).
#[cfg(windows)]
fn of_this_user() -> io::Result<SecurityDescriptor> {
    let me = pipe_owner::current_user()?;
    let sd = SecurityDescriptor::new()?;
    // SAFETY: `me` holds a whole SID and outlives the borrow, and `sd`, which
    // would free its owner, never drops with that one in it: the copy has its own.
    unsafe {
        let mut sd = std::mem::ManuallyDrop::new(sd);
        sd.set_owner(me.0.as_ptr().cast_mut().cast(), false)?;
        sd.to_owned_sd()
    }
}

/// Windows says "Access is denied" when the first instance of a pipe is asked
/// for and the name is in use, whoever has it.
#[cfg(windows)]
fn name_taken(e: io::Error, socket: &str) -> io::Error {
    if e.kind() != io::ErrorKind::PermissionDenied {
        return e;
    }
    io::Error::new(
        e.kind(),
        format!(
            "another program already has the pipe `{socket}`. Usually that is a tasqx daemon \
             that runs already; it can also be a program of another user. Stop it, or give this \
             daemon a name of its own with --socket"
        ),
    )
}

/// Open a client stream to `socket`, whoever is at the other end: a client goes
/// through [`super::reach`]. Fails fast if no daemon is listening.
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

#[cfg(all(test, unix))]
mod tests;
