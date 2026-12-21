//! Codex's own ids for the sessions a launch ran, found after it exits and
//! recorded on the task (D256).

use serde_json::{json, Value};

use crate::backend::Backend;

use super::hook_hint::hint_once;
use super::store_calls::{cleanup, not_done};

/// Codex's own ids for the session(s) this launch ran (D256): those its
/// SessionStart hook wrote to `file`, else the rollout codex started in `cwd`
/// since `since`. That fallback means the hook did not run, which is said
/// once; two such rollouts (another codex beside this one) leave the launch's
/// unknown, and none is taken.
pub(super) fn codex_sessions(
    file: &std::path::Path,
    cwd: &std::path::Path,
    since: jiff::Timestamp,
) -> Vec<String> {
    let hooked: Vec<String> = std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    if !hooked.is_empty() {
        return hooked;
    }
    let found = tasqx_core::tokens::codex::sessions_started(
        &tasqx_core::tokens::codex::default_roots(),
        cwd,
        since,
    );
    if found.is_empty() {
        // No session at all: codex never got that far, and has no hook to
        // be told about.
        return found;
    }
    hint_once();
    if found.len() > 1 {
        eprintln!(
            "tasqx: warning: {} codex sessions started in this directory while it ran, and \
             which was this one is unknown: none is recorded, so its tokens are not measured",
            found.len()
        );
        return Vec::new();
    }
    found
}

/// Each id on a start of the task, where D247's fallback finds the session's
/// rollout by it; what was not recorded is said on stderr.
pub(super) fn record_sessions(be: &mut Backend, params: &Value, ids: &[String]) {
    for id in ids {
        if let Some(why) = record_session(be, params, id) {
            eprintln!(
                "tasqx: warning: codex session {id} was not recorded ({why}); its tokens will \
                 not be measured"
            );
        }
    }
}

/// One id, recorded as a start and a stop at the same moment: the clock is
/// already stopped, so no time is added; `keep`, so no other clock is
/// stopped. `None` when recorded, or refused because the agent closed the
/// task; otherwise why it was not recorded.
fn record_session(be: &mut Backend, params: &Value, id: &str) -> Option<String> {
    let mut start = params.clone();
    start["session_id"] = json!(id);
    start["client"] = json!("codex");
    start["keep"] = json!(true);
    match be.call("task.start", &start) {
        // A clock still running (another actor's, or a cleanup stop lost on
        // the connection) makes the start a no-op, and it is not ours to stop.
        Ok(v) if v["already_running"] == true => Some("the task's clock is still running".into()),
        Ok(_) => {
            let fix = format!(
                "tasqx stop {} --holder {}",
                params["ref"].as_str().unwrap_or(""),
                params["actor"].as_str().unwrap_or("")
            );
            // The two calls read separate clocks and a stop may be delayed,
            // so the interval is taken back: the net is exactly zero.
            let secs = cleanup(be, "task.stop", params, &fix)
                .and_then(|v| tasqx_core::datetime::duration_secs(v["interval"].as_str()?))
                .unwrap_or(0);
            if secs > 0 {
                let adj = json!({
                    "ref": params["ref"],
                    "delta": format!("-{secs}s"),
                    "reason": "tasqx work: recording the codex session id adds no time",
                });
                let _ = be.call("task.adjust_tracked", &adj);
            }
            None
        }
        Err(e) if not_done(&e) => Some(e.message),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use tasqx_core::Engine;

    use super::*;

    /// The task still running after the cleanup stop (another actor's
    /// clock, or a stop lost on the connection): `task.start` answers
    /// `already_running` and writes nothing, so the codex id is not recorded,
    /// and the clock is not this launch's to stop.
    #[test]
    fn a_still_running_clock_is_left_alone_and_the_id_is_said_unrecorded() {
        let mut be = Backend::Local(Engine::open_in_memory().unwrap());
        be.call("task.add", &json!({ "title": "t" })).unwrap();
        be.call(
            "task.start",
            &json!({ "ref": 1, "actor": "other", "keep": true }),
        )
        .unwrap();
        let params = json!({ "ref": 1, "actor": "work:codex:1" });
        let why = record_session(&mut be, &params, "x-real");
        assert_eq!(why.as_deref(), Some("the task's clock is still running"));
        let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert_eq!(
            t["status"], "active",
            "another actor's interval was stopped: {t}"
        );
    }
}
