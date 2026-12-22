use serde_json::json;

use super::*;
use crate::render::width;
use crate::theme::{default_theme, Caps};

/// On a terminal, where lines are laid out to its width.
const TERMINAL: Caps = Caps {
    unicode: true,
    ..Caps::PLAIN
};

fn says(cols: usize, automatic: Value) -> String {
    let ctx = Ctx::new(default_theme(), TERMINAL).with_cols(cols);
    let now = "2026-12-22T12:00:00Z".parse().unwrap();
    sync_automatic(
        &ctx,
        &json!({ "set_up": true, "automatic": automatic }),
        now,
    )
}

fn on() -> Value {
    json!({
        "on": true,
        "daemon": true,
        "last": {
            "at": "2026-12-22T11:56:10Z",
            "did": {"version": "0123456789", "pushed": true, "tasks_new": 2, "tasks_updated": 1},
        },
    })
}

#[test]
fn off_says_how_to_turn_it_on() {
    let said = says(100, json!({"on": false, "daemon": false}));
    assert!(said.contains("off"), "{said}");
    assert!(
        said.contains("tasqx config set sync.automatic true"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
}

#[test]
fn on_says_when_the_last_one_was_and_what_it_did() {
    let said = says(100, on());
    for part in [
        "on",
        "last ran 3 min ago",
        "2 new tasks",
        "1 updated",
        "pushed 01234567",
    ] {
        assert!(said.contains(part), "no {part:?} in {said}");
    }
    assert!(!said.contains("daemon"), "{said}");
    let mut without = on();
    without["daemon"] = json!(false);
    assert!(says(100, without).contains("no daemon answered"));
}

#[test]
fn a_failure_says_why_since_when_and_whose_turn_it_is() {
    let mut standing = on();
    standing["failed"] = json!({
        "at": "2026-12-22T11:59:00Z",
        "since": "2026-12-22T09:30:00Z",
        "tries": 4,
        "message": "sync: no network:\n  1. Look at the cable.",
        "for_a_person": false,
    });
    let said = says(100, standing.clone());
    let why = "note: 4 tries failed, the first 2 h ago: no network:\n      1. Look at the cable.\n";
    assert!(said.contains(why), "{said}");
    assert!(said.contains("tries again by itself"), "{said}");
    standing["failed"]["for_a_person"] = json!(true);
    assert!(says(100, standing.clone()).contains("waits for you"));
    for line in says(56, standing).lines() {
        assert!(width(line) <= 56, "{line:?}");
    }
}

#[test]
fn a_store_that_is_not_set_up_has_nothing_to_turn_on() {
    let ctx = Ctx::new(default_theme(), Caps::PLAIN).with_cols(100);
    let result = json!({ "set_up": false, "automatic": {"on": false} });
    assert_eq!(sync_automatic(&ctx, &result, Timestamp::UNIX_EPOCH), "");
}

#[test]
fn a_moment_is_near_or_a_day_and_never_in_the_future() {
    let now: Timestamp = "2026-12-22T12:00:00Z".parse().unwrap();
    let ago = |at: &str| moment_ago(at.parse().unwrap(), now);
    assert_eq!(ago("2026-12-22T11:59:30Z"), "just now");
    assert_eq!(ago("2026-12-22T11:01:00Z"), "59 min ago");
    assert_eq!(ago("2026-12-22T09:00:00Z"), "3 h ago");
    assert_eq!(ago("2026-12-21T11:00:00Z"), "yesterday");
    assert_eq!(
        ago("2026-12-23T12:00:00Z"),
        "just now",
        "the clock went back"
    );
}
