//! The idle shutdown decision, asked without a socket or a clock.

use super::*;
use crate::daemon::options::DaemonOptions;

/// Nothing in this tree auto-spawns a daemon yet, so every daemon that runs
/// today was started by a human at a terminal. Shipping a default timeout
/// would make those exit on their own, which is the surprise this must not
/// be — and "off" has to be answerable by the predicate itself, not only by
/// a caller that remembers to check first.
#[test]
fn idle_shutdown_is_off_unless_it_is_configured() {
    assert!(
        DaemonOptions::default().idle_timeout.is_none(),
        "a default daemon must not walk out on its operator"
    );
    // A year of quiet, expressed forwards: `Instant` has no representable
    // past before process start, so the arithmetic that reads naturally
    // (`now - a year`) panics on the machine this runs on.
    let quiet_since = Instant::now();
    assert!(
        !idle_shutdown_due(
            None,
            Some(quiet_since),
            quiet_since + Duration::from_secs(365 * 24 * 3600)
        ),
        "unconfigured means never, however long the quiet has lasted"
    );
}

/// The clock starts when the quiet starts and is not restarted by the quiet
/// continuing. Re-stamping it on every idle observation is the failure that
/// keeps a daemon alive forever while every unit around it still works.
#[test]
fn the_idle_clock_starts_once_and_runs_until_something_happens() {
    let t0 = Instant::now();
    let started = advance_idle_clock(None, false, t0).expect("quiet starts the clock");
    assert_eq!(started, t0);

    let later = t0 + Duration::from_secs(60);
    assert_eq!(
        advance_idle_clock(Some(t0), false, later),
        Some(t0),
        "still quiet: the deadline is measured from when the quiet began"
    );
    assert_eq!(
        advance_idle_clock(Some(t0), true, later),
        None,
        "a client arriving clears the clock"
    );
    assert_eq!(
        advance_idle_clock(None, true, later),
        None,
        "and a busy daemon never has one"
    );
}

/// The deadline is `>=`, like every other deadline in this file
/// ([`idle_expired`], [`send_cancel_due`]): a timeout that only fires past
/// its own value is a timeout nobody can assert on a boundary.
#[test]
fn an_idle_daemon_leaves_exactly_at_its_deadline() {
    let timeout = Duration::from_secs(15 * 60);
    let since = Instant::now();
    assert!(!idle_shutdown_due(
        Some(timeout),
        Some(since),
        since + timeout - Duration::from_millis(1)
    ));
    assert!(idle_shutdown_due(
        Some(timeout),
        Some(since),
        since + timeout
    ));
    assert!(
        !idle_shutdown_due(Some(timeout), None, since + timeout),
        "no idle stretch in progress is not an expired one"
    );
}

/// One assertion per reason to stay, because a dropped disjunct is invisible
/// in a test that only checks the all-quiet case: three of the four terms
/// could vanish and it would still answer `false` for an empty daemon and
/// `true` for a busy one.
#[test]
fn every_reason_to_stay_up_stands_alone() {
    assert!(
        !server_busy(0, 0, false, false),
        "nothing connected, nothing scheduled, nothing listening: free to go"
    );
    assert!(
        server_busy(1, 0, false, false),
        "a connected client is work in hand"
    );
    assert!(
        server_busy(0, 1, false, false),
        "a subscriber would just stop receiving events, with no error to see"
    );
    assert!(
        server_busy(0, 0, true, false),
        "a reminder about to ripen is a delivery nothing else will make"
    );
    assert!(
        server_busy(0, 0, false, true),
        "the OTLP receiver's clients hold no connection here, so nothing else \
         in the predicate can see them"
    );
}

/// What the fourth argument of [`server_busy`] must be fed: traffic, not
/// configuration.
///
/// The first cut of D5 passed `otlp_port.is_some()` there — a constant —
/// and every assertion in `every_reason_to_stay_up_stands_alone` still
/// passed, because they all hand the predicate a literal. `[otlp] enabled`
/// therefore disabled `[daemon] idle_timeout` outright while the daemon's
/// own stderr promised it would exit. This pins the property that made that
/// possible: a receiver that has never been posted to is not work.
#[test]
fn a_bound_but_silent_otlp_port_is_not_a_reason_to_stay() {
    let stretch_began = Instant::now();
    assert!(
        !telemetry_since_idle_began(None, Some(stretch_began)),
        "an open port nobody has posted to is configuration, not work — \
         feeding `otlp_port.is_some()` here is the bug this test exists for"
    );
    assert!(
        telemetry_since_idle_began(
            Some(stretch_began + Duration::from_millis(1)),
            Some(stretch_began)
        ),
        "an export that landed during this quiet stretch is work"
    );
    assert!(
        telemetry_since_idle_began(Some(stretch_began), Some(stretch_began)),
        "including one that landed on the very instant the stretch began"
    );
    assert!(
        !telemetry_since_idle_began(
            Some(stretch_began),
            Some(stretch_began + Duration::from_millis(1))
        ),
        "an export from a stretch already counted and reset must not be \
         re-counted, or the first one ever posted pins the daemon for good"
    );
    assert!(
        !telemetry_since_idle_began(Some(stretch_began), None),
        "no stretch running means nothing has happened 'since' it"
    );
}

/// The reminder horizon, at its three interesting points. A reminder that
/// already ripened counts: the scheduler fires it on its next tick, and that
/// is precisely the moment a shutdown would race a delivery.
#[test]
fn a_reminder_inside_the_window_is_work_and_one_beyond_it_is_not() {
    let now: jiff::Timestamp = "2026-08-03T12:00:00Z".parse().unwrap();
    let horizon = Duration::from_secs(15 * 60);
    let at = |s: &str| Some(s.parse::<jiff::Timestamp>().unwrap());

    assert!(
        !reminder_due_within(None, now, horizon),
        "an empty heap must never pin the daemon"
    );
    assert!(
        reminder_due_within(at("2026-08-03T12:14:59Z"), now, horizon),
        "inside the window we would otherwise have stayed for"
    );
    assert!(
        !reminder_due_within(at("2026-08-03T12:15:01Z"), now, horizon),
        "a reminder further out than the timeout must not cancel the feature"
    );
    assert!(
        reminder_due_within(at("2026-08-03T11:59:00Z"), now, horizon),
        "already ripe, about to fire"
    );
}
