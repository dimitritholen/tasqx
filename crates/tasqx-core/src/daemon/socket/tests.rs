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
