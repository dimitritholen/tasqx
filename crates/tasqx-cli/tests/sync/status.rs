//! `tasqx sync --status`: not set up, set up, and synced.

use serde_json::Value;

use crate::world::World;

#[test]
fn status_says_not_set_up_until_setup_and_then_names_the_connector_and_the_last_sync() {
    let world = World::new("status");
    let a = world.machine("a");

    let before = a.json(&["sync", "--status"]);
    assert_eq!(before["set_up"], false, "{before}");
    assert_eq!(before["connector"], Value::Null, "{before}");
    assert!(
        a.ok(&["sync", "--status"]).contains("not set up"),
        "the human form says so"
    );

    a.set_up();
    let configured = a.json(&["sync", "--status"]);
    assert_eq!(configured["set_up"], true, "{configured}");
    assert_eq!(configured["connector"], "dir", "{configured}");
    assert_eq!(configured["version"], Value::Null, "never synced yet");
    assert!(a.ok(&["sync", "--status"]).contains("never synced"));

    a.ok(&["init", "home"]);
    let synced = a.json(&["sync"]);
    let after = a.json(&["sync", "--status"]);
    assert_eq!(after["version"], synced["version"], "{after}");
    assert!(after["synced_at"].is_string(), "{after}");
    let text = a.ok(&["sync", "--status"]);
    assert!(
        text.contains("today"),
        "a relative day, not an instant: {text}"
    );
    let short: String = synced["version"]
        .as_str()
        .unwrap()
        .chars()
        .take(8)
        .collect();
    assert!(text.contains(&short), "the version, short: {text}");
}
