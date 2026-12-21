//! What the dashboard says when it comes back from another screen.

use tasqx_core::{ApiError, ErrorCode};

use crate::CmdOutcome;

/// What the dashboard does with the notes browser's outcome: a line for its
/// status bar when the browser ended on an error (a list it could not read
/// again after a write), so the dashboard stays rather than closing with it.
pub(crate) fn after_notes(outcome: Result<(), ApiError>) -> Option<String> {
    outcome.err().map(|e| format!("notes: {}", e.message))
}

/// What the dashboard does with `pick`'s outcome, pulled out of the loop so a
/// test can reach it: returns a sentence for the dashboard's status line, or
/// the error that ends the session.
pub(crate) fn after_pick(
    outcome: CmdOutcome,
    picked: &mut Option<String>,
) -> Result<Option<String>, ApiError> {
    match outcome {
        // Backing out of the picker leaves nothing behind. Since D128 that is
        // an ordinary `Ok` rather than a `not_found`, so this arm has to come
        // first — without it the empty render below turns `picked` into
        // `Some("")`, and the dashboard prints a blank line into the
        // scrollback of a user who pressed `q`.
        //
        // The test is `short_id`, NOT D128's `started`, because the two answer
        // different questions. `started` is "did this invocation open a timer",
        // and it is false on an idempotent re-start (D105) — but the reader
        // pressed `s` there and got `render::started`'s "already running"
        // card back, which may not vanish on the way out of the screen. What
        // this arm asks is whether the picker acted on a task at all, and only
        // a leave comes back without one. Reading the render's emptiness
        // instead would work by accident, and would quietly stop recording a
        // start whose echo came back empty.
        Ok((body, _)) if body["short_id"].is_null() => {}
        // Every start of the session reaches the scrollback, not only the
        // last: each one can have auto-stopped another timer (D124(g)).
        Ok((_, render)) => picked.get_or_insert_with(String::new).push_str(&render),
        // A start `task.start` refused, or a task that is gone: it changed
        // under the browser, a race with another writer, since `pick` refuses
        // what it can see itself. Said on the dashboard's status line; the
        // dashboard stays.
        Err(e) if matches!(e.code, ErrorCode::Conflict | ErrorCode::NotFound) => {
            return Ok(Some(e.message));
        }
        // Anything else ends the session, as a failed read does everywhere
        // else in this loop.
        Err(e) => return Err(e),
    }
    Ok(None)
}

/// The task `pick` started, or found running already: its number and UUID.
pub(super) fn started_in(outcome: &CmdOutcome) -> Option<(i64, String)> {
    let (body, _) = outcome.as_ref().ok()?;
    let id = body["id"].as_str()?;
    Some((body["short_id"].as_i64()?, id.to_string()))
}
