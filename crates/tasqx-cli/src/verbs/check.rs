//! `tasqx check` and `tasqx git`: the acceptance checks and the commits a task
//! carries.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::command::{CheckAction, GitAction};
use crate::theme::Ctx;
use crate::verbs::echo::echo_write;
use crate::{render, CmdOutcome};

/// #624: an all-digit word is a check's 1-based `position` — a uuid never is —
/// so `tasqx check set 42 2 passed` works without copying an id.
fn check_named(r#ref: &str, check_id: &str) -> Value {
    match check_id.parse::<i64>() {
        Ok(n) if check_id.bytes().all(|b| b.is_ascii_digit()) => {
            json!({ "ref": r#ref, "position": n })
        }
        _ => json!({ "ref": r#ref, "check_id": check_id }),
    }
}

/// `tasqx check add|set|rm` (D138) — acceptance criteria on a task.
pub(crate) fn run_check(be: &mut Backend, ctx: &Ctx, action: &CheckAction) -> CmdOutcome {
    let (method, params, word) = match action {
        CheckAction::Add { r#ref, body } => {
            // `argv::prepass` hid the dashes of a body that opens like a flag.
            let body = body
                .iter()
                .map(|t| crate::argv::unescaped(t))
                .collect::<Vec<_>>()
                .join(" ");
            if body.trim().is_empty() {
                return Err(ApiError::bad_request(
                    "a check needs a criterion — what has to be true for this task to be done?",
                ));
            }
            (
                "check.add",
                json!({ "ref": r#ref, "body": body }),
                "check added",
            )
        }
        CheckAction::Set {
            r#ref,
            check_id,
            state,
            evidence,
        } => {
            let mut p = check_named(r#ref, check_id);
            p["state"] = json!(state);
            if let Some(e) = evidence {
                p["evidence"] = Value::String(e.clone());
            }
            let word = match state.as_str() {
                "passed" => "check passed",
                "failed" => "check failed",
                _ => "check reopened",
            };
            ("check.set", p, word)
        }
        CheckAction::Remove { r#ref, check_id } => (
            "check.remove",
            check_named(r#ref, check_id),
            "check removed",
        ),
    };
    echo_write(be, method, &params, |_, result, task, now| {
        let id = result
            .pointer("/check/id")
            .or_else(|| result.get("check_id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        render::check_changed(ctx, word, task, id, now)
    })
}

/// `tasqx git event` (D239) — a PR event, reported by whatever watched it.
pub(crate) fn run_git(be: &mut Backend, ctx: &Ctx, action: &GitAction) -> CmdOutcome {
    let GitAction::Event {
        event,
        branch,
        pr,
        sha,
        task,
    } = action;
    let mut params = json!({ "event": event, "branch": branch });
    for (key, value) in [("pr", pr), ("sha", sha), ("task", task)] {
        if let Some(v) = value {
            params[key] = json!(v);
        }
    }
    echo_write(be, "git.event", &params, |_, r, t, now| {
        render::git_event(ctx, r, t, now)
    })
}
