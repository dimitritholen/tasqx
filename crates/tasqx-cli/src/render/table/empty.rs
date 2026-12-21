//! What an empty table says instead.

use serde_json::Value;

use crate::render::prose;
use crate::theme::Ctx;

/// Extract a string field, sanitized — every field pulled here is display text
/// that may originate from `store.import` or an MCP write tool.
/// True when a `task.list`/`report.summary`/`project.list` result names a
/// store that has NEVER held a task, distinguished from a filter or window
/// that simply matched nothing (#233). Missing the key (an older core, or a
/// hand-built fixture) reads as `false` — the existing dead-end copy — so a
/// build skew never invents a hint about a store it cannot vouch for.
pub(crate) fn store_is_empty(result: &Value) -> bool {
    result
        .get("store_empty")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The two-line getting-started hint every read verb prints in place of its
/// ordinary "nothing here" copy when [`store_is_empty`] is true (#233.1): five
/// verbs (`list`, `next`, `projects`, `report`, `agenda`) used to give a
/// brand-new store five different dead ends, none naming a way forward, on
/// literally the first command a new user runs.
/// Wrapped to the terminal with its indent kept (#346): as one line it ran to
/// 100 cells under `next`, `agenda`, `list`, `projects` and `report`. The
/// commands are quoted the way every other note quotes one, which is also
/// what keeps each of them on one line.
pub(crate) fn onboarding_hint(ctx: &Ctx) -> String {
    format!(
        "No tasks yet.\n{}",
        prose(
            ctx,
            None,
            "`tasqx init <project>` creates one, `tasqx add \"…\"` captures your first \
             task, `tasqx manual` explains the rest.",
            "  ",
        )
    )
}
