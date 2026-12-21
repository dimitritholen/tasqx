//! The `tasqx pick` driver (DESIGN.md §10, D55, D124): rows out of every
//! task.list page, the alt-screen loop and the one read the screen asks for,
//! and the started-task summary. The widget
//! itself lives in `tui::pick`; the structural TTY gate stays in `execute`,
//! above the store-open, where its ordering is the property.

mod finish;

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{tui, CmdOutcome};
use finish::finish_pick;
#[cfg(test)]
pub(crate) use finish::{nothing_picked, pick_result, picked_summary};

/// The refusal a non-interactive `tasqx pick` gives.
///
/// A constant because it is asserted from two places — the unit test below and
/// `tests/help.rs`, which drives the real binary — and a message pinned by a
/// hand-copied substring in each is a message that drifts out from under both.
/// It names the two commands that answer the same question without a screen,
/// because "needs a terminal" on its own leaves a scripter with nothing to type
/// next; `config edit`'s refusal earns its exit 2 the same way.
pub(crate) const PICK_NEEDS_A_TERMINAL: &str =
    "`tasqx pick` needs an interactive terminal on stdin and stdout \
     (one of them is piped, redirected, or TERM=dumb). `tasqx next` picks the \
     highest-urgency task for you and `tasqx start <ref>` starts it.";

/// `tasqx pick` — browse tasks on a full screen, and start one (D124).
///
/// The pieces this function owns are the ones the state machine must not: the
/// candidate snapshot, the card read, and the write. Everything between them
/// is `tui::pick`.
///
/// # The TTY gate is NOT here
///
/// It runs in [`execute`], above `open_backend`, and the position is load-bearing
/// rather than tidy: reaching this function at all means the store has already
/// been opened — created and migrated, if the machine had none — so a gate here
/// would refuse a pipe *after* writing a database the caller never asked for.
/// That is what shipped, and what D55 and `help.rs` both claimed did not happen.
/// This function may therefore be called only when `tui::is_interactive` has
/// already said yes; `pick_refuses_a_piped_stdout_with_a_nonzero_exit` asserts
/// the ordering by pointing `$TASQX_DB` at a path that must still not exist
/// afterwards.
pub(crate) fn run_pick(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    holder: Option<String>,
) -> CmdOutcome {
    let mut app = open_pick(be, ctx, filter, holder.as_deref(), crate::clock::now())?;
    let chosen = tui::with_terminal(|term| pick_loop(term, &mut tui::Crossterm, be, &mut app))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?;
    finish_pick(be, ctx, holder.as_deref(), &app, chosen)
}

/// `pick` on a terminal another screen already holds: the dashboard's `p`,
/// which stays on the alternate screen it opened rather than handing it back
/// and taking it again (D58, #31). A terminal error is the outer `Err`, so
/// the dashboard ends on it as it would on one of its own.
pub(crate) fn pick_on<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
) -> std::io::Result<CmdOutcome> {
    let mut app = match open_pick(be, ctx, filter, None, crate::clock::now()) {
        Ok(app) => app,
        Err(e) => return Ok(Err(e)),
    };
    let chosen = pick_loop(term, input, be, &mut app)?;
    Ok(finish_pick(be, ctx, None, &app, chosen))
}

/// The screen's state over `filter`'s candidates at `now`, or the refusal an
/// empty set gives (`no_candidates`, exit 4), read before any terminal is
/// touched.
fn open_pick(
    be: &mut Backend,
    ctx: &Ctx,
    filter: &[String],
    holder: Option<&str>,
    now: jiff::Timestamp,
) -> Result<tui::pick::App, ApiError> {
    // The same default and the same argv-preserving parse as `list`: `pick` is
    // a chooser over the working set, so the set it offers must be the set
    // `tasqx` shows, token for token.
    let filter_str = if filter.is_empty() {
        "@working".to_string()
    } else {
        tasqx_core::filter::from_argv(filter)
    };
    // D236: `pick` chooses work, as `next` does, so it always names a chooser.
    let chooser = holder.unwrap_or(tasqx_core::engine::task::SHELL_HOLDER);
    let listed = pick_candidates(be, &filter_str, Some(chooser))?;
    let rows = pick_rows(&listed);
    if rows.is_empty() {
        return Err(no_candidates(&filter_str));
    }
    Ok(tui::pick::App::new(rows, ctx, &filter_str, now))
}

/// The task the reader chose. Everything done to it goes by its UUID; the
/// short id is what the screen showed and what is said about it (D320). A
/// short id is handed out again: undoing the completion of a recurring task
/// takes its successor back, and an import or the next `add` can take the
/// number while the screen is still open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Chosen {
    pub(crate) short_id: i64,
    pub(crate) id: String,
}

/// `e`, or when it says the task is gone, that in terms of the number shown.
pub(crate) fn gone_or(e: ApiError, short_id: i64, done: &str) -> ApiError {
    if e.code == ErrorCode::NotFound {
        ApiError::not_found(tui::pick::gone(short_id, done), e.data)
    } else {
        e
    }
}

/// An empty candidate set is a refusal, not an empty screen.
///
/// Exit 4 with the filter quoted back, because the two ways to get here look
/// identical from the outside — a store with nothing pending, and a filter that
/// excludes everything — and only the text can tell them apart. Opening the
/// screen on zero rows instead would put the user in an alt screen whose only
/// available action is leaving it.
pub(crate) fn no_candidates(filter: &str) -> ApiError {
    ApiError::not_found(
        format!("no task matches `{filter}` — nothing to pick (try `tasqx list {filter}`)"),
        None,
    )
}

/// Every task `filter` selects, in `-urgency` order, read one `task.list` page
/// at a time: `{tasks, count}` with `count` the number read.
///
/// All of them and not the first page, because this is a browser with a
/// search (D124), and a search cannot rank what was never read — the memory
/// screen pages for the same reason. It used to make one call, which D110
/// bounds at 100 rows, so on a larger working set the task the reader was
/// searching for could simply not be there, and the header counted the page
/// as though it were the set.
pub(crate) fn pick_candidates(
    be: &mut Backend,
    filter: &str,
    holder: Option<&str>,
) -> Result<Value, ApiError> {
    // D110's ceiling, so the common store is read in one call: `task.list`
    // scans the whole store each time (D58), and a small page made opening
    // the screen cost one scan per page.
    let mut listed = candidates_in_pages(be, filter, 10_000, holder)?;
    // D236: `pick` chooses work whatever its filter, so another holder's
    // live claim (the rows carry it) is never offered — the list itself
    // hides one only under `@working`.
    if let (Some(chooser), Some(rows)) = (
        holder,
        listed.get_mut("tasks").and_then(Value::as_array_mut),
    ) {
        rows.retain(|t| {
            t.get("claimed_by")
                .and_then(Value::as_str)
                .is_none_or(|by| by == chooser)
        });
        let n = rows.len();
        listed["count"] = json!(n);
    }
    Ok(listed)
}

/// [`pick_candidates`] with the page size named, so a test can make the loop
/// run without seeding ten thousand tasks.
///
/// Pages are read at different instants and a write can land between them,
/// so a task can arrive twice across a boundary; it is kept once, where it
/// first appeared.
pub(crate) fn candidates_in_pages(
    be: &mut Backend,
    filter: &str,
    page: u64,
    holder: Option<&str>,
) -> Result<Value, ApiError> {
    let mut base = json!({ "filter": filter, "sort": ["-urgency"], "limit": page });
    // D236: a holder choosing work for itself; without one the list is a
    // view and shows every claim.
    if let Some(h) = holder {
        base["actor"] = json!(h);
    }
    let pages = task_list_pages(|p| be.call("task.list", p), base)?;
    Ok(merge_pages(pages))
}

/// Every `task.list` page for `base` (its `filter`, `sort`, `fields`, `limit`),
/// in order: `call` is how one page is read (a backend, an in-process
/// engine), and `base` carries no `offset` of its own. The ONE pager, so a
/// page that stops short of `next_offset` cannot be written a fourth way
/// (#1111, #1112, #1124).
///
/// A page that does not advance the offset ends the walk rather than looping.
pub(crate) fn task_list_pages(
    mut call: impl FnMut(&Value) -> Result<Value, ApiError>,
    mut base: Value,
) -> Result<Vec<Value>, ApiError> {
    let mut pages: Vec<Value> = Vec::new();
    let mut offset = 0u64;
    loop {
        base["offset"] = json!(offset);
        let listed = call(&base)?;
        let next = listed["next_offset"].as_u64();
        pages.push(listed);
        match next {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    Ok(pages)
}

/// `task.list` pages as one answer, each task once, in the order it first
/// appeared: `{tasks, count}`.
///
/// The pages are consumed and their rows moved, never copied (D275): on a
/// store read in one page this is every task the store holds, and the two
/// copies it used to make (`cloned()`, then `json!` serialising the result)
/// cost more than the `task.list` that produced them.
pub(crate) fn merge_pages(pages: Vec<Value>) -> Value {
    // `store_empty` rides along: the agenda's getting-started hint reads it.
    let store_empty = pages
        .first()
        .map_or(Value::Null, |p| p["store_empty"].clone());
    let mut seen = std::collections::HashSet::new();
    let tasks: Vec<Value> = pages
        .into_iter()
        .flat_map(|mut p| match p.get_mut("tasks").map(Value::take) {
            Some(Value::Array(rows)) => rows,
            _ => Vec::new(),
        })
        .filter(|t| seen.insert(t["short_id"].as_i64()))
        .collect();
    let mut merged = json!({ "count": tasks.len(), "store_empty": store_empty });
    merged["tasks"] = Value::Array(tasks);
    merged
}

/// The `task.list` answer, as the rows the screen draws.
///
/// Extracted so it is reachable from a test at all: everything around it needs
/// a real terminal, and a mapping that read `id` where it meant `short_id` —
/// which would make every `s` start the wrong task or none at all — would leave
/// the whole suite green with the screen unusable. That is the same hole
/// `settings_rows` was pulled out of `run_config_edit` to close. Each row keeps
/// the task as the store sent it, because `render::task_row` lays it out (D124).
pub(crate) fn pick_rows(result: &Value) -> Vec<tui::pick::Row> {
    result
        .get("tasks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .cloned()
        .map(tui::pick::Row::new)
        .collect()
}

/// Draw, serve the one read the screen asks for, read one key, fold it in.
/// Returns the task to start, or `None` when the reader left without starting
/// anything. A task that is gone by then is said on the screen, which stays.
pub(crate) fn pick_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    app: &mut tui::pick::App,
) -> std::io::Result<Option<Chosen>> {
    pick_loop_at(term, input, be, app, &mut crate::clock::now)
}

/// [`pick_loop`] on the clock `clock`.
fn pick_loop_at<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    app: &mut tui::pick::App,
    clock: &mut dyn FnMut() -> jiff::Timestamp,
) -> std::io::Result<Option<Chosen>> {
    use ratatui::crossterm::event::Event;

    loop {
        // Re-read every iteration, so a resize between key presses changes
        // the page size and the card's width along with everything else.
        let size = term.size()?;
        app.observe(size.width, size.height);
        if let Some((short_id, id)) = app.wanted().map(|r| (r.short_id, r.id.clone())) {
            // The card `tasqx show` prints (D122), read when it is opened. A
            // task that cannot be read says so on the card rather than ending
            // the session: the other tasks are still there to pick.
            match read(be, &id) {
                Err(e) if e.code == ErrorCode::NotFound => app.gone(),
                got => app.set_detail(
                    &id,
                    got.map_err(|e| format!("#{short_id} could not be read: {}", e.message)),
                ),
            }
        }
        // One instant per frame: the running clock is measured from the
        // run's persisted start, so it moves while the reader does, without
        // reading the store again (D312).
        app.retime(clock());
        let warned = tui::drew_warning(term.draw(|f| tui::pick::render(app, f))?.area);
        // Resize and paste events just redraw; only keys are decisions.
        let asked = input.now();
        let Some(Event::Key(key)) = input.next(None)? else {
            continue;
        };
        app.hear(&key, input.now().saturating_duration_since(asked));
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(None);
            }
            continue;
        }
        match app.on_key(key) {
            Some(tui::pick::Action::Start { short_id, id }) => match read(be, &id) {
                Err(e) if e.code == ErrorCode::NotFound => app.gone(),
                // Any other fault is the start's own to report.
                _ => return Ok(Some(Chosen { short_id, id })),
            },
            Some(tui::pick::Action::Cancel) => return Ok(None),
            None => {}
        }
    }
}

/// One task, read by its UUID.
fn read(be: &mut Backend, id: &str) -> Result<Value, ApiError> {
    be.call("task.get", &json!({ "ref": id }))
}

#[cfg(test)]
pub(crate) mod tests;
