//! `tasqx undo` and `tasqx history`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::{echo_write, titles_of};
use crate::{render, CmdOutcome};

/// `tasqx undo` — the safety net (DESIGN §5 example 12).
///
/// No params on the wire, and none to collect: `event.revert` reverses the
/// newest event in the log or refuses. The whole of this function is therefore
/// the call and the line it prints — and that line is the point, because
/// "undone" with nothing after it is exactly the answer a user cannot check
/// against what they actually did.
pub(crate) fn run_undo(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    echo_write(be, "event.revert", &json!({}), |be, result, task, now| {
        let blocker: Vec<i64> = result
            .get("restored")
            .and_then(|r| r.get("depends_on"))
            .and_then(Value::as_i64)
            .into_iter()
            .collect();
        let titles = titles_of(be, &blocker);
        render::undone(ctx, result, task, &titles, now)
    })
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
