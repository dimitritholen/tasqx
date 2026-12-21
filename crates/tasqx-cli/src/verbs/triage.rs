//! `tasqx triage`, `accept`, `decline` and `duplicate`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::{echo_write, ids_in, titles_of};
use crate::{render, CmdOutcome};

/// `tasqx accept|decline|duplicate` (D238): one `task.triage` call, echoed as
/// the card every other status change draws.
pub(crate) fn run_triage(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    mut params: Value,
) -> CmdOutcome {
    params["ref"] = json!(r#ref);
    echo_write(be, "task.triage", &params, |be, result, task, now| {
        let moved = ids_in(result, "unblocked", None);
        let titles = titles_of(be, &moved);
        let verb = match result["action"].as_str() {
            Some("accept") => "accepted".to_string(),
            Some("decline") => "declined".to_string(),
            _ => format!(
                "duplicate of #{}",
                result["of"]["short_id"].as_i64().unwrap_or(0)
            ),
        };
        render::status_changed(ctx, &verb, result, task, &titles, now)
    })
}

/// `tasqx triage` (D238): the proposals still in triage, oldest first, each
/// with the tool that filed it and the task it was found on — one
/// `task.triage_list` read, the first [`TRIAGE_PAGE`] of them, and a line
/// naming how many more there are.
pub(crate) fn run_triage_inbox(be: &mut Backend, ctx: &Ctx) -> CmdOutcome {
    let result = be.call("task.triage_list", &json!({ "limit": TRIAGE_PAGE }))?;
    let text = render::triage_inbox(ctx, &result, crate::clock::now());
    Ok((result, text))
}

/// How many proposals `tasqx triage` prints before it says how many more wait.
const TRIAGE_PAGE: u64 = 50;
