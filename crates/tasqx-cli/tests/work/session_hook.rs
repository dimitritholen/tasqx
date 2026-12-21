//! `tasqx hook` answers only the session it was launched for.

use super::support::{assert_silent, hook_as, hook_json, stderr, Store, SESSION};
use std::process::Output;

/// `tasqx hook claude` as Claude Code runs it: the hook JSON on stdin, the
/// work session's env (or none) around it.
fn hook(s: &Store, env: &[(&str, &str)], stdin: &str) -> Output {
    hook_as(s, "claude", env, stdin)
}

/// D248: in the session it belongs to, SessionStart and SessionEnd are
/// entry points that record nothing yet; tokens come from completion-time
/// attribution, not from the hook.
#[test]
fn the_hook_in_its_own_session_accepts_start_and_end_and_writes_nothing() {
    let s = Store::new("hook-match");
    s.seed();
    let before = s.events();
    let env = [("TASQX_WORK_TASK", "1"), ("TASQX_WORK_SESSION", SESSION)];
    for event in ["SessionStart", "SessionEnd"] {
        let out = hook(&s, &env, &hook_json(SESSION, event));
        assert_silent(&s, &out, before);
    }
}

/// Another session's hook (a nested `claude`, a stale env) is not this
/// session's business: silent, even for an event it would complain about.
#[test]
fn the_hook_for_another_session_is_silent() {
    let s = Store::new("hook-other");
    s.seed();
    let before = s.events();
    let env = [("TASQX_WORK_TASK", "1"), ("TASQX_WORK_SESSION", SESSION)];
    let other = "0199f0e2-0000-7000-8000-000000000002";
    let out = hook(&s, &env, &hook_json(other, "NoSuchEvent"));
    assert_silent(&s, &out, before);
    // No session in the JSON at all is not this session either.
    let out = hook(&s, &env, r#"{"hook_event_name":"NoSuchEvent"}"#);
    assert_silent(&s, &out, before);
    // Nor is a session-less JSON when no session was started.
    let out = hook(
        &s,
        &[("TASQX_WORK_TASK", "1")],
        r#"{"hook_event_name":"NoSuchEvent"}"#,
    );
    assert_silent(&s, &out, before);
}

/// Outside a `tasqx work` session the hook does nothing, not even read its
/// input: a hook left in someone's settings never complains.
#[test]
fn the_hook_outside_a_work_session_is_silent_whatever_it_is_fed() {
    let s = Store::new("hook-outside");
    s.seed();
    let before = s.events();
    let out = hook(&s, &[], "not json at all");
    assert_silent(&s, &out, before);
}

/// A fault never breaks the agent: unreadable input or an event this build
/// does not know is said on stderr, and the exit is still 0.
#[test]
fn a_hook_fault_goes_to_stderr_and_still_exits_zero() {
    let s = Store::new("hook-fault");
    s.seed();
    let before = s.events();
    let env = [("TASQX_WORK_TASK", "1"), ("TASQX_WORK_SESSION", SESSION)];
    for input in [
        "not json at all".to_string(),
        hook_json(SESSION, "NoSuchEvent"),
    ] {
        let out = hook(&s, &env, &input);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(stderr(&out).contains("tasqx hook claude"), "{out:?}");
        assert_eq!(s.events(), before);
    }
    assert!(stderr(&hook(&s, &env, &hook_json(SESSION, "NoSuchEvent"))).contains("NoSuchEvent"));
}
