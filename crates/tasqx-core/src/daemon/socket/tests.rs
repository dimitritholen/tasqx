//! A socket path the platform cannot hold.

use super::*;

// Unix only: `sun_path` is a Unix domain socket concept, and the message
// this guards is produced only on the `#[cfg(unix)]` branch of `bind`.
#[cfg(unix)]
#[test]
fn a_too_long_socket_path_names_the_limit_and_a_remedy() {
    // XDG_RUNTIME_DIR-derived paths this long are ordinary in containers,
    // WSL and sandboxes (#236.3) — not a user choosing anything unusual.
    let dir = std::env::temp_dir().join("tqd-236-3-a-directory-name-long-enough-to-push-the-full-socket-path-well-past-the-usual-sun-path-capacity-on-any-platform");
    let socket = dir.join("s");
    let socket = socket.to_string_lossy().into_owned();
    assert!(
        socket.len() > 104,
        "fixture path must exceed even the smallest sun_path capacity (BSD/macOS: 104), got {} bytes",
        socket.len()
    );

    let err = bind(&socket).expect_err("a path this long must fail to bind");
    let msg = err.to_string();
    assert!(
        msg.contains(&socket.len().to_string()),
        "message should name the actual path length ({} bytes): {msg}",
        socket.len()
    );
    assert!(
        msg.contains("sun_path"),
        "message should still name the cause: {msg}"
    );
    assert!(
        msg.to_lowercase().contains("shorter") || msg.to_lowercase().contains("choose"),
        "message should suggest a remedy, not just name the cause: {msg}"
    );
}

/// A path of its own for one test, removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        Self(std::env::temp_dir().join(format!("tasqx-{label}-{}", std::process::id())))
    }

    fn socket(&self) -> String {
        self.0.join("s").to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The next daemon may bind as soon as the name is free, and the one before it
/// is still busy telling its last clients that it leaves.
#[test]
fn a_daemon_that_leaves_keeps_the_socket_of_the_next_one() {
    let scratch = Scratch::new("next");
    let socket = scratch.socket();
    let mut old = bind(&socket).expect("bind");
    old.remove_name();
    let next = bind(&socket).expect("the name is free");
    drop(old);
    connect_stream(&socket).expect("the next daemon can be reached");
    drop(next);
    assert!(!std::path::Path::new(&socket).exists(), "it was its own");
}

/// Somebody removed the file of a daemon that runs, and another one started.
#[test]
fn a_daemon_that_lost_its_name_does_not_take_that_of_another() {
    let scratch = Scratch::new("lost");
    let socket = scratch.socket();
    let mut old = bind(&socket).expect("bind");
    std::fs::remove_file(&socket).expect("the file is there");
    let _next = bind(&socket).expect("the name is free");
    old.remove_name();
    drop(old);
    connect_stream(&socket).expect("the other daemon can be reached");
}

/// A daemon that waits for its last calls still has its name, and tells a client
/// that it leaves (D371). To the next daemon it is there all the same.
#[test]
fn the_next_daemon_does_not_bind_while_the_one_before_it_has_the_name() {
    let scratch = Scratch::new("held");
    let socket = scratch.socket();
    let old = bind(&socket).expect("bind");
    let refused = bind(&socket).expect_err("the name is taken");
    assert_eq!(refused.kind(), io::ErrorKind::AddrInUse);
    drop(old);
    bind(&socket).expect("the name is free");
}
