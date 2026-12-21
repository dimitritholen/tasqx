//! The rail's colour.

use super::*;
use serde_json::json;

/// The rail is the card's one loud signal, keyed to what the reader most
/// needs to know: blocked beats everything, an unreadable status is a
/// warning, and the open/active/closed states each carry their own tone.
#[test]
fn the_rail_role_is_keyed_to_status_and_blocked() {
    let t = |v: serde_json::Value| rail_role(&v);
    assert_eq!(
        t(json!({"status": "pending", "blocked": true})),
        "danger",
        "blocked outranks every status"
    );
    assert_eq!(
        t(json!({"status": "Done", "status_unrecognized": true})),
        "warn"
    );
    assert_eq!(t(json!({"status": "active"})), "timer.active");
    assert_eq!(t(json!({"status": "pending"})), "accent");
    assert_eq!(t(json!({"status": "backlog"})), "muted");
    assert_eq!(t(json!({"status": "done"})), "muted");
    assert_eq!(t(json!({"status": "cancelled"})), "muted");
}
