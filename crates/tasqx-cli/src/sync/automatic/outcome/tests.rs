//! Task #315: what happens between the end of a sync and the moment that the
//! daemon sees it.

use std::time::{Duration, Instant};

use super::super::plan::{Plan, Seen, Times};
use super::*;
use crate::sync::setup_id;
use crate::sync::state::{read_state, write_state, State};
use crate::sync::tests::{scratch, set_up};

const FOR_A_PERSON: i32 = 2;
const BADLY: i32 = 1;

fn exit(code: i32) -> Exit {
    #[cfg(unix)]
    let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
    #[cfg(windows)]
    let status = std::os::windows::process::ExitStatusExt::from_raw(code.cast_unsigned());
    Ok(Some(status))
}

/// A store that has synced, and what the daemon knows when it starts the next.
fn synced(tag: &str) -> (PathBuf, State, Before) {
    let store = scratch(tag).join("tasks.db");
    let state = State {
        event: Some("e1".into()),
        synced_at: Some("2026-12-23T10:00:00Z".into()),
        ..set_up()
    };
    let settings = state.dir(&store).unwrap();
    std::fs::create_dir_all(&settings).unwrap();
    setup_id::renew(&settings).unwrap();
    writes(&store, &state);
    let before = Before::of(&store);
    (store, state, before)
}

/// Write the connection, at a time that no other write has.
fn writes(store: &Path, state: &State) {
    let last = written(store);
    while written(store) == last {
        write_state(&state_path(store), state).unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn is_set_up_again(store: &Path) {
    setup_id::renew(&set_up().dir(store).unwrap()).unwrap();
    writes(store, &set_up());
    report::forget(store);
}

/// Whether it is due within seconds, as the daemon looks again.
fn is_tried_again(store: &Path, (how, left): (Ended, Option<SystemTime>)) -> bool {
    let now = Instant::now();
    let mut plan = Plan::new(Times::default(), now);
    plan.ended(now, how, left);
    let seen = Seen {
        last: "e2".into(),
        mark: read_state(&state_path(store)).unwrap().unwrap().event,
        written: written(store),
    };
    let mut looks = (2..20).map(|seconds| now + Duration::from_secs(seconds));
    looks.any(|look| plan.is_due(look, &seen))
}

/// One that ends for a person, the first time or once more, and then `comes`.
fn is_seen(tag: &str, comes: fn(&Path, State)) {
    for earlier in [false, true] {
        let (store, state, mut before) = synced(tag);
        let wrong = ApiError::bad_request("wrong passphrase");
        if earlier {
            report::failed(&store, &wrong);
            before = Before::of(&store);
        }
        report::failed(&store, &wrong);
        comes(&store, state);
        let ended = before.ended(exit(FOR_A_PERSON));
        assert!(is_tried_again(&store, ended), "earlier: {earlier}");
        let failed = report::read(&store)["failed"].clone();
        assert!(failed.is_null(), "it is over: {failed}");
    }
}

#[test]
fn a_setup_right_after_it_ended_is_seen_at_the_next_look() {
    is_seen("outcome-setup", |store, _| is_set_up_again(store));
}

#[test]
fn a_sync_by_hand_right_after_it_ended_is_seen_too() {
    is_seen("outcome-by-hand", |store, mut state| {
        state.synced_at = Some("2026-12-23T10:05:00Z".into());
        writes(store, &state);
        report::forget_failure(store);
    });
}

/// It writes the connection itself when it gave a task another number.
#[test]
fn what_it_wrote_itself_is_nobody_who_came() {
    let (store, state, before) = synced("outcome-own");
    writes(&store, &state);
    report::failed(&store, &ApiError::bad_request("wrong passphrase"));
    assert!(!is_tried_again(&store, before.ended(exit(FOR_A_PERSON))));
    assert_eq!(report::read(&store)["failed"]["tries"], 1);
}

#[test]
fn a_failure_that_it_did_not_say_is_said_for_it() {
    let (store, _, before) = synced("outcome-unsaid");
    assert_eq!(before.ended(exit(BADLY)).0, Ended::Badly);
    let failed = report::read(&store)["failed"].clone();
    assert_eq!(failed["for_a_person"], false, "{failed}");
}

#[test]
fn nothing_is_said_of_a_connection_that_is_gone_or_another() {
    let (store, _, before) = synced("outcome-gone");
    std::fs::remove_file(state_path(&store)).unwrap();
    before.ended(Err("took over 30 minutes and was stopped".into()));
    assert_eq!(report::read(&store), serde_json::json!({}));

    let (store, _, before) = synced("outcome-another");
    is_set_up_again(&store);
    before.ended(exit(BADLY));
    assert_eq!(report::read(&store), serde_json::json!({}));
}

#[test]
fn one_that_was_stopped_with_the_daemon_is_no_failure() {
    let (store, _, before) = synced("outcome-stopped");
    assert_eq!(before.ended(Ok(None)).0, Ended::GaveWay);
    assert_eq!(before.ended(exit(GAVE_WAY)).0, Ended::GaveWay);
    assert_eq!(report::read(&store), serde_json::json!({}));
}

/// The system kills one when memory runs out.
#[cfg(unix)]
#[test]
fn one_that_a_signal_ended_is_a_failure() {
    let (store, _, before) = synced("outcome-signal");
    let killed = std::os::unix::process::ExitStatusExt::from_raw(libc::SIGKILL);
    assert_eq!(before.ended(Ok(Some(killed))).0, Ended::Badly);
    assert_eq!(report::read(&store)["failed"]["tries"], 1);
}
