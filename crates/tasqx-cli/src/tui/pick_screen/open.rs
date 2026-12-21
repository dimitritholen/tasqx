//! Reading what `pick` opens on: a scope and the task to select in it.

use tasqx_core::ApiError;

use super::{no_candidates, pick_candidates, pick_rows};
use crate::backend::Backend;
use crate::theme::Ctx;
use crate::tui;

/// [`browse`], or the refusal an empty set gives (`no_candidates`, exit 4),
/// read before any terminal is touched.
pub(crate) fn open_pick(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    holder: Option<&str>,
    now: jiff::Timestamp,
) -> Result<tui::pick::App, ApiError> {
    let app = browse(be, ctx, filter, holder, now)?;
    if app.rows().is_empty() {
        return Err(no_candidates(&filter_text(filter)));
    }
    Ok(app)
}

/// The filter as the store reads it: `list`'s default when none was given, and
/// the same argv-preserving parse. `pick` is a chooser over the working set, so
/// the set it offers must be the set `tasqx` shows, token for token.
fn filter_text(filter: &[String]) -> String {
    if filter.is_empty() {
        "@working".to_string()
    } else {
        tasqx_core::filter::from_argv(filter)
    }
}

/// The screen's state over `filter`'s candidates at `now`, also when there are
/// none: from the dashboard an empty scope is an empty list the reader sees.
pub(super) fn browse(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    holder: Option<&str>,
    now: jiff::Timestamp,
) -> Result<tui::pick::App, ApiError> {
    let filter_str = filter_text(filter);
    // D236: `pick` chooses work, as `next` does, so it always names a chooser.
    let chooser = holder.unwrap_or(tasqx_core::engine::task::SHELL_HOLDER);
    let listed = pick_candidates(be, &filter_str, Some(chooser))?;
    let rows = pick_rows(&listed);
    Ok(tui::pick::App::new(rows, ctx, &filter_str, now).held_by(chooser))
}
