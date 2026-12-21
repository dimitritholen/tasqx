//! What `pick` leaves behind: the start and its card, or nothing.

use serde_json::{json, Value};

use super::{gone_or, Chosen};
use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, tui, CmdOutcome};

/// What the screen's choice comes to: nothing, or the start and its card.
///
/// Everything after the write goes by the UUID too (D320): the card is read
/// back by it, and the `--json` body names the task by the number and title
/// `task.start` answered with, which are the ones it has now.
pub(super) fn finish_pick(
    be: &mut Backend,
    ctx: &Ctx,
    holder: Option<&str>,
    app: &tui::pick::App,
    chosen: Option<Chosen>,
) -> CmdOutcome {
    let Some(Chosen { short_id, id }) = chosen else {
        return nothing_picked();
    };
    // D236: started as the claim holder the pick ran as, the clock anonymous.
    let mut start = json!({ "ref": id, "keep": false });
    if let Some(h) = holder {
        start["holder"] = json!(h);
    }
    let result = be
        .call("task.start", &start)
        .map_err(|e| gone_or(e, short_id, "started"))?;
    let task = be.call("task.get", &json!({ "ref": id }));
    let task = task.unwrap_or_else(|_| result.clone());
    let text = picked_summary(ctx, &result, &task, &stopped_titles(be, &result));
    // The row's title, for an answer that names none.
    let row = app.rows().iter().find(|r| r.id == id);
    let title = row.map(|r| r.title.as_str()).unwrap_or_default();
    Ok((pick_result(short_id, title, result), text))
}

/// The titles of the tasks the start stopped, each read by its UUID and
/// keyed by the number the answer gives it.
fn stopped_titles(be: &mut Backend, result: &Value) -> render::Titles {
    let stopped = result.get("auto_stopped").and_then(Value::as_array);
    let read = |be: &mut Backend, row: &Value| {
        let n = row.get("short_id")?.as_i64()?;
        let t = be
            .call("task.get", &json!({ "ref": row.get("id")? }))
            .ok()?;
        Some((n, t.get("title")?.as_str()?.to_string()))
    };
    stopped
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|row| read(be, row))
        .collect()
}

/// Leaving the browser without starting a task: exit 0, and nothing in the
/// scrollback (D128).
///
/// This was exit 4 for as long as `pick` was D55's CHOOSER — a screen whose
/// entire output was the start, so producing nothing was a run that failed.
/// D124 made it the task BROWSER: `j`/`k` move, `/` searches, Enter opens
/// `show`'s card, and `s` is the one key that writes. Reading without starting
/// anything is now the ordinary way to use it, and a browser you close is not
/// a failed run — a shell that treats `q` as an error breaks `pick && …`, a
/// prompt indicator, and any script that opens it to look.
///
/// What is still non-zero is a request that could not be SERVED:
/// [`no_candidates`] (exit 4) and the piped refusal (exit 2). The distinction
/// D128 draws is between a session the user ended and a question tasqx could
/// not answer.
///
/// The body says `started: false` because the exit code no longer can. Both
/// arms carry the field — [`pick_result`] sets it from `task.start`'s own
/// `already_running`, so an idempotent re-start reports `false` here too — and
/// `tasqx --json pick` answers "did this start a task" in the body rather than
/// in `$?`.
pub(crate) fn nothing_picked() -> CmdOutcome {
    Ok((json!({ "started": false }), String::new()))
}

/// The scrollback record `pick` leaves behind once the alt screen is gone:
/// `render::started`, the line `tasqx start` prints.
///
/// Since #75, `task.start` answers with the task's id and title and with what
/// it auto-stopped (D6), and `render::started` prints both. This used to add
/// a `#N  title` header over that, and D101's screen-local stand-in printed
/// the stop again from a snapshot of its own, so the task was named twice and
/// the stop said twice with two different durations. D101 said its stand-in
/// would be deleted once #75 landed; D124 did.
pub(crate) fn picked_summary(
    ctx: &Ctx,
    result: &Value,
    task: &Value,
    titles: &render::Titles,
) -> String {
    render::started(ctx, result, task, titles, crate::clock::now())
}

/// The `--json` body: `task.start`'s own answer, plus the identity of the task
/// that was picked where the answer does not carry it. `task.start` names the
/// task by its number and title now, and those win over the row the screen
/// read: a number can move on while the screen is open (D320).
///
/// `task.start` returns `{id, interval_started}` — a UUID and a timestamp. That
/// is the right answer for a caller who supplied the ref, and a useless one
/// here, because the ref is the thing `pick` was asked to determine. The three
/// added fields are the CLI's own composition (as `agenda`'s `--json` body is),
/// never a change to what the method returns: the method's keys are passed
/// through untouched beside them.
///
/// `started` is the third, and D128 is what makes it load-bearing rather than
/// decorative: both outcomes exit 0 now, so the body is the only place a
/// script can read whether a task was started. [`nothing_picked`] sets it
/// false.
///
/// It is read off `task.start`'s own answer rather than assumed, because
/// reaching this function does NOT mean a timer opened: `task.start` is
/// idempotent on an already-active task, where it answers `already_running`
/// and opens no interval (D105). Stamping `started: true` unconditionally made
/// that body assert `already_running: true` and `started: true` at once, which
/// no script can read. The two may never both be true.
pub(crate) fn pick_result(short_id: i64, title: &str, mut answer: Value) -> Value {
    let already = answer
        .get("already_running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(obj) = answer.as_object_mut() {
        obj.entry("short_id").or_insert(json!(short_id));
        obj.entry("title").or_insert(json!(title));
        obj.insert("started".to_string(), json!(!already));
    }
    answer
}
