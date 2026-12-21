//! One line per task per state change.

use super::*;

#[test]
fn repeated_transient_failures_log_only_on_state_transitions() {
    let mut state = ErrorTransition::default();
    assert!(state.enter(1, "disk busy"));
    assert!(
        !state.enter(1, "disk busy"),
        "the same failure must be rate-limited"
    );
    assert!(
        state.enter(1, "disk I/O"),
        "a changed failure is observable"
    );
    // Two ticks in which #1 reports nothing: it recovered.
    state.begin_tick();
    state.begin_tick();
    assert!(
        state.enter(1, "disk I/O"),
        "re-entering after recovery is observable"
    );
}

#[test]
fn a_second_failing_task_does_not_defeat_the_failure_dedupe() {
    let mut state = ErrorTransition::default();
    assert!(state.enter(1, "could not record reminder for #1: disk busy"));
    assert!(state.enter(2, "could not record reminder for #2: disk busy"));
    state.begin_tick();
    assert!(
        !state.enter(1, "could not record reminder for #1: disk busy"),
        "two tasks failing in the same tick must not make every line a transition"
    );
    assert!(
        !state.enter(2, "could not record reminder for #2: disk busy"),
        "two tasks failing in the same tick must not make every line a transition"
    );
}

#[test]
fn a_recovery_on_one_task_does_not_unsuppress_another() {
    let mut state = ErrorTransition::default();
    assert!(state.enter(1, "could not record reminder for #1: disk busy"));
    assert!(state.enter(2, "could not record reminder for #2: disk busy"));

    // Tick 2: #2 fires cleanly — it reports nothing at all — while #1 keeps
    // failing. #2's success must not speak for #1.
    state.begin_tick();
    assert!(
        !state.enter(1, "could not record reminder for #1: disk busy"),
        "another task's recovery must not re-arm the failing task's line"
    );

    // Tick 3: #2 fails again. That is genuinely new for #2 and prints, but
    // #1's ongoing failure must stay quiet.
    state.begin_tick();
    assert!(
        state.enter(2, "could not record reminder for #2: disk busy"),
        "a failure returning after recovery is observable"
    );
    assert!(
        !state.enter(1, "could not record reminder for #1: disk busy"),
        "another task's failure must not re-arm the failing task's line"
    );
}
