//! Which task a launch is for, when none was named: the pick browser as a
//! chooser over the tasks a launch can claim.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::tui;
use crate::tui::pick_screen::{no_candidates, pick_candidates, pick_loop, pick_rows, Chosen};

#[cfg(test)]
mod tests;

/// The pick browser over `@working`, as a chooser. `None` when the reader left.
pub(super) fn choose_task(be: &mut Backend, ctx: &Ctx) -> Result<Option<Chosen>, ApiError> {
    let mut app = chooser(be, ctx)?;
    tui::with_terminal(|term| pick_loop(term, &mut tui::Crossterm, be, &mut app))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))
}

/// The chooser's state, the cursor on `task.next`'s answer, or the refusal an
/// empty set gives, read before any terminal is touched.
pub(super) fn chooser(be: &mut Backend, ctx: &Ctx) -> Result<tui::pick::App, ApiError> {
    let filter = "@working";
    let rows = pick_rows(&work_candidates(be)?);
    if rows.is_empty() {
        return Err(no_candidates(filter));
    }
    let next = be.call("task.next", &json!({}))?["task"]["short_id"].as_i64();
    Ok(tui::pick::App::new(rows, ctx, filter, crate::clock::now()).choosing(next))
}

/// The tasks the chooser offers: `@working` less what the launch could not
/// claim and start as its own fresh `work:` holder, which no task is held by
/// yet: a task with a live claim, or with a clock already running.
pub(super) fn work_candidates(be: &mut Backend) -> Result<Value, ApiError> {
    let mut listed = pick_candidates(be, "@working", None)?;
    if let Some(rows) = listed.get_mut("tasks").and_then(Value::as_array_mut) {
        rows.retain(|t| t["claimed_by"].is_null() && t["status"] != "active");
        let n = rows.len();
        listed["count"] = json!(n);
    }
    Ok(listed)
}
