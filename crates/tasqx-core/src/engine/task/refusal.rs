//! The conflicts a task verb answers with.

use super::*;
use crate::datetime::local_day::clock::date_said;

/// "a" or "an" for a status name in a transition-conflict message
/// (`"cannot {verb} a {status} task"`). #229 item 15: `active` is the one
/// status in the set that starts with a vowel, so every one of these
/// machine-assembled messages read "a active task" the moment the task
/// actually reached this branch in that status — reachable in practice from
/// `task_reopen` (only `done`/`cancelled -> pending`, so any of
/// backlog/pending/active can land here), and defended against everywhere
/// else it could ever become reachable too, since "does the vowel rule hold"
/// is not a property any one call site should have to re-derive.
pub(super) fn article_for_status(status: Status) -> &'static str {
    if status.as_str().starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

impl Engine {
    /// D238: a proposal is not work yet — `start` and `done` name the verb
    /// that makes it so.
    pub(super) fn triage_refusal(task: &Task, verb: &str) -> ApiError {
        ApiError::conflict(format!(
            "cannot {verb} #{0}: it is in triage, a proposal nobody has accepted yet; \
             accept it first with `tasqx accept {0}` (task.triage action accept)",
            task.short_id
        ))
    }

    /// Names the field(s) still holding a future date on a `backlog` task,
    /// and the exact `--clear` command that releases it. Appended to
    /// `task.done`'s and `task.start`'s refusal so "I scheduled it for
    /// Monday and finished it Friday" has a next step in the response
    /// instead of stopping at the transition table with no way out — every
    /// other refusal in this tool names the verb that gets a caller unstuck
    /// (`undo`'s messages, `no project named X (create it with
    /// \`tasqx init X\`)`) and this one was the outlier (tasqx audit #160).
    ///
    /// Only `task.status == Status::Backlog` ever calls this, and a task
    /// resolves to `Backlog` (via `effective_status`) only when at least one
    /// of `wait`/`scheduled` is still ahead of `now` — so at least one field
    /// is always found; an empty `fields` here would mean `effective_status`
    /// and this walk disagree about what "future" means; nothing was found
    /// wrong, so nothing renders rather than a hint that reads as a full
    /// sentence with no field named.
    pub(super) fn backlog_escape_hint(task: &Task, now: Timestamp) -> String {
        let fields: Vec<(&'static str, &str)> = [
            ("wait", task.wait.as_deref()),
            ("scheduled", task.scheduled.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, v)| v.filter(|d| is_future_at(Some(d), now)).map(|d| (name, d)))
        .collect();
        if fields.is_empty() {
            return String::new();
        }
        let named = fields
            .iter()
            .map(|(name, date)| format!("`{name}` ({})", date_said(date)))
            .collect::<Vec<_>>()
            .join(" and ");
        let clears = fields
            .iter()
            .map(|(name, _)| format!("--clear {name}"))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            " — it is deferred by {named}; clear it first with `tasqx modify {} {clears}`",
            task.short_id
        )
    }
}

/// The conflict a stale `expected_rev` on a task answers with, in the CLI's
/// words; `mcp_surface_message` rewrites both remedies from `data` (D169).
/// Shared by `task.modify` and `annotation.update` (D165), which guard the
/// same `_rev`.
pub(in crate::engine) fn stale_rev(exp: i64, task: &Task) -> ApiError {
    ApiError::new(
        crate::ErrorCode::Conflict,
        format!(
            "expected_rev {exp} but task is at rev {}: re-read with \
             `tasqx show {} --json` and retry with --expected-rev {}",
            task.rev, task.short_id, task.rev
        ),
        Some(json!({
            "expected": exp,
            "current": task.rev,
            "task": { "short_id": task.short_id, "title": task.title },
        })),
    )
}

/// #638: `task.modify`'s optimistic-concurrency guard for the lifecycle verbs
/// (`start`, `stop`, `done`, `cancel`, `reopen`), checked against the row read
/// under the write lock, so a board drag never lands on a task somebody else
/// changed since the card was drawn.
pub(in crate::engine) fn guard_rev(expected: Option<i64>, task: &Task) -> Result<(), ApiError> {
    match expected {
        Some(exp) if exp != task.rev => Err(stale_rev(exp, task)),
        _ => Ok(()),
    }
}
