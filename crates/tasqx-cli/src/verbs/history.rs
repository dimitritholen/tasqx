//! `tasqx undo` and `tasqx history`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::{read_back_or_self, titles_of};
use crate::{render, CmdOutcome};

/// `tasqx undo` — the safety net (DESIGN §5 example 12).
///
/// A line for each change of the step, the one written last first, because
/// "undone" with nothing after it is exactly the answer a user cannot check
/// against what they actually did.
pub(crate) fn run_undo(be: &mut Backend, ctx: &Ctx, step: Option<i64>) -> CmdOutcome {
    let params = step.map_or_else(|| json!({}), |step| json!({ "step": step }));
    let result = be.call("event.revert", &params)?;
    let mut text = String::new();
    // A daemon from before the steps answers with its one change and no list.
    let changes = result["changes"].as_array();
    for change in changes.map_or(std::slice::from_ref(&result), Vec::as_slice) {
        let blocker: Vec<i64> = change["restored"]["depends_on"]
            .as_i64()
            .into_iter()
            .collect();
        let task = read_back_or_self(be, change);
        let titles = titles_of(be, &blocker);
        text += &render::undone(ctx, change, &task, &titles, crate::clock::now());
    }
    if changes.is_some() {
        text += &render::undone_step(ctx, &result);
    }
    Ok((result, text))
}

/// `tasqx undo --list` (D390).
pub(crate) fn run_undo_list(be: &mut Backend, ctx: &Ctx, limit: Option<u64>) -> CmdOutcome {
    let limit = limit.unwrap_or(20);
    let result = be.call("event.steps", &json!({ "limit": limit }))?;
    let steps = result["steps"].as_array().into_iter().flatten();
    let ids = named_tasks(be, steps.filter_map(|s| s["events"].as_array()).flatten());
    let text = render::steps(ctx, &result, &ids, limit, crate::clock::now());
    Ok((result, text))
}

/// The short id of each task a dependency event names, read once.
fn named_tasks<'a>(be: &mut Backend, events: impl Iterator<Item = &'a Value>) -> render::ShortIds {
    let mut ids = render::ShortIds::new();
    for u in events.filter_map(|e| e["payload"]["depends_on"].as_str()) {
        if ids.contains_key(u) {
            continue;
        }
        let task = be.call("task.get", &json!({ "ref": u })).ok();
        if let Some(n) = task.and_then(|t| t["short_id"].as_i64()) {
            ids.insert(u.to_string(), n);
        }
    }
    ids
}

/// `tasqx history <ref>` (D262): `event.list` scoped to the task, which
/// `--json` prints as it came. The task is read first for the header, and so
/// the ref resolves once; each task a dependency event names is read for its
/// short id.
pub(crate) fn run_history(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    limit: Option<u64>,
) -> CmdOutcome {
    let task = be.call("task.get", &json!({ "ref": r#ref }))?;
    let limit = limit.unwrap_or(50);
    let result = be.call("event.list", &json!({ "ref": task["id"], "limit": limit }))?;
    let ids = named_tasks(be, result["events"].as_array().into_iter().flatten());
    let text = render::history(ctx, &task, &result, &ids, limit, crate::clock::now());
    Ok((result, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, Caps};

    /// A daemon from before the steps still runs after an update, and answers
    /// with the one change it took back.
    #[test]
    fn undo_reads_the_answer_of_an_older_daemon() {
        let mut be = Backend::Played(Box::new(|method, _| match method {
            "event.revert" => Ok(json!({
                "reverted": { "event": "e", "op": "accept", "ts": "2026-01-01T00:00:00Z" },
                "short_id": 5, "title": "paint", "restored": { "status": "triage" }, "_rev": 3,
            })),
            _ => Ok(json!({ "short_id": 5, "title": "paint", "status": "triage" })),
        }));
        let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
        let (_, text) = run_undo(&mut be, &ctx, None).expect("undone");
        assert!(text.contains("undid accept"), "{text}");
        assert!(!text.contains("Step"), "{text}");
    }
}
