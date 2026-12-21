//! The client's roots (D314): asking for them when the launch directory names
//! no checkout, and reading the reply.

use serde_json::{json, Value};

use super::McpServer;

/// D314: how long a `roots/list` request waits for its reply.
pub(super) const ROOTS_REPLY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

impl McpServer<'_> {
    /// D314: the notifications this server acts on. `initialized` asks for
    /// the client's roots when the launch directory names no checkout, and
    /// runs no sweep; a changed root list is asked for again. Every other
    /// notification is ignored.
    pub(super) fn notification(&self, method: &str) {
        match method {
            "notifications/initialized" if self.initialized.get() => {
                let in_checkout = self
                    .workdir()
                    .is_some_and(|d| crate::memory_doc::git_toplevel(&d.join("_")).is_some());
                if self.client_roots.get() && !in_checkout && !self.roots_mode.get() {
                    self.roots_mode.set(true);
                    self.request_roots();
                }
            }
            "notifications/roots/list_changed" if self.roots_mode.get() => self.request_roots(),
            _ => {}
        }
    }

    /// D314: queue a `roots/list` request. A reply still owed to an earlier
    /// one is dropped when it arrives: only the latest list counts.
    fn request_roots(&self) {
        let n = self.sent_requests.get() + 1;
        self.sent_requests.set(n);
        let id = json!(format!("tasqx-roots-{n}"));
        let by = std::time::Instant::now() + self.roots_deadline;
        *self.pending_roots.borrow_mut() = Some((id.clone(), by));
        self.outbox
            .borrow_mut()
            .push(json!({ "jsonrpc": "2.0", "id": id, "method": "roots/list" }));
    }

    /// D314: a reply from the client. Only the one to the latest `roots/list`
    /// counts, and only before its deadline: a superseded or late reply is
    /// dropped, and nothing is sent for it. Its first root, when it is a local
    /// `file://` directory path, becomes the workdir; a list that is empty
    /// or starts with any other root puts the launch directory back; an
    /// error keeps the last root the session had. An error with no `id` (the
    /// client could not read a request) settles nothing.
    pub(super) fn take_response(&self, msg: &Value) {
        let Some(id) = msg.get("id") else {
            crate::log::line(
                "mcp",
                "the client could not read a request this server sent",
            );
            return;
        };
        let Some((pending, by)) = self.pending_roots.borrow().clone() else {
            crate::log::line("mcp", "ignored a reply to no open request this server sent");
            return;
        };
        if &pending != id {
            crate::log::line("mcp", "ignored a reply to no open request this server sent");
            return;
        }
        *self.pending_roots.borrow_mut() = None;
        if std::time::Instant::now() >= by {
            crate::log::line(
                "mcp",
                "ignored a roots/list reply that came after its deadline",
            );
            return;
        }
        if msg.get("error").is_some() {
            crate::log::line("mcp", "roots/list failed; kept the session's directory");
            return;
        }
        let first = msg["result"]["roots"]
            .as_array()
            .and_then(|r| r.first())
            .and_then(|r| r["uri"].as_str())
            .and_then(file_uri_path);
        let dir = match first {
            Some(dir) => {
                crate::log::line(
                    "mcp",
                    &format!("the session follows the client root {}", dir.display()),
                );
                Some(dir)
            }
            None => {
                crate::log::line(
                    "mcp",
                    "roots/list gave no local root; back to the launch directory",
                );
                self.launch_dir.clone()
            }
        };
        *self.workdir.borrow_mut() = dir;
    }
}

/// D314: the local path a `file://` root URI names, or `None` for another
/// scheme, a remote host, bad percent-encoding, bytes that are not UTF-8 or a
/// path that is not absolute. On Windows `file:///C:/x` is `C:/x`, and the
/// decoded path must be drive-rooted, so no spelling reaches a UNC share or
/// a device path (`\\?\`, `\\.\`).
pub(super) fn file_uri_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut it = path.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let mut path = String::from_utf8(bytes).ok()?;
    if cfg!(windows) {
        let b = path.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            path.remove(0);
        }
        let b = path.as_bytes();
        let drive_rooted = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\');
        if !drive_rooted {
            return None;
        }
    }
    let path = std::path::PathBuf::from(path);
    path.is_absolute().then_some(path)
}
