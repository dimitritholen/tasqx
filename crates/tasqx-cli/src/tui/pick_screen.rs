//! The `tasqx pick` driver (DESIGN.md §10, D55, D124): rows out of every
//! task.list page, the alt-screen loop and the one read the screen asks for,
//! and the started-task summary. The widget
//! itself lives in `tui::pick`; the structural TTY gate stays in `execute`,
//! above the store-open, where its ordering is the property.

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, tui, verbs, CmdOutcome};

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

/// What the screen's choice comes to: nothing, or the start and its card.
fn finish_pick(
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
    let (result, text) = verbs::echo_write(be, "task.start", &start, |be, result, task, _| {
        let titles = verbs::titles_of(be, &verbs::ids_in(result, "auto_stopped", Some("short_id")));
        picked_summary(ctx, result, task, &titles)
    })
    .map_err(|e| gone_or(e, short_id, "started"))?;
    // The title out of the snapshot the screen was built from, for the
    // `--json` body's identity fields (below).
    let title = app
        .rows()
        .iter()
        .find(|r| r.short_id == short_id)
        .map(|r| r.title.clone())
        .unwrap_or_default();
    Ok((pick_result(short_id, &title, result), text))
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
        if let Some(short_id) = app.wanted() {
            // The card `tasqx show` prints (D122), read when it is opened. A
            // task that cannot be read says so on the card rather than ending
            // the session: the other tasks are still there to pick.
            match read(be, app) {
                Err(e) if e.code == ErrorCode::NotFound => app.gone(short_id),
                got => app.set_detail(
                    short_id,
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
            Some(tui::pick::Action::Start { short_id }) => match read(be, app) {
                Err(e) if e.code == ErrorCode::NotFound => app.gone(short_id),
                // Any other fault is the start's own to report.
                _ => {
                    let id = app.selected().map(|r| r.id.clone()).unwrap_or_default();
                    return Ok(Some(Chosen { short_id, id }));
                }
            },
            Some(tui::pick::Action::Cancel) => return Ok(None),
            None => {}
        }
    }
}

/// The task under the cursor, read by its UUID.
fn read(be: &mut Backend, app: &tui::pick::App) -> Result<Value, ApiError> {
    let id = app.selected().map(|r| r.id.as_str()).unwrap_or_default();
    be.call("task.get", &json!({ "ref": id }))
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
/// that was picked.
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
        obj.insert("short_id".to_string(), json!(short_id));
        obj.insert("title".to_string(), json!(title));
        obj.insert("started".to_string(), json!(!already));
    }
    answer
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// #1124: the one pager hands each page the base params plus its own
    /// `offset`, follows `next_offset` to the end, and stops on a page that
    /// does not advance rather than looping.
    /// Review round 1: at 39x11 the picker showed only the size warning, and
    /// `s` there started the task under the hidden cursor. Every key but the
    /// way out does nothing until the window is big enough again; the store
    /// is the proof.
    #[test]
    fn under_the_floor_a_hidden_s_starts_nothing() {
        use crate::tui::testing::{Recording, Script};
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call("task.add", &json!({ "title": "hidden" })).unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
        let mut input = Script::new().ch('s').ch('q');
        let (body, _) = pick_on(&mut term, &mut input, &mut be, &ctx, &[])
            .expect("terminal")
            .expect("store");
        assert!(body["short_id"].is_null(), "{body}");
        let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert_eq!(task["status"], "pending", "a hidden s started the task");
        assert_eq!(input.remaining(), 0);
    }

    /// Round 2 of the review: the gate read the size BEFORE the draw, so a
    /// window shrunk between that read and the draw showed the warning while
    /// the keys still acted on the full screen. The gate now follows the
    /// frame that was drawn. Size queries: 1 is `Terminal::new`, 2 the
    /// loop's own read, 3 the draw's.
    #[test]
    fn a_resize_between_the_size_read_and_the_draw_still_gates_keys() {
        use crate::tui::testing::{Recording, Script};
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call("task.add", &json!({ "title": "hidden" })).unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let backend = Recording::new(80, 24).resized_at_query(3, 39, 11);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        let mut input = Script::new().ch('s').ch('q');
        let (body, _) = pick_on(&mut term, &mut input, &mut be, &ctx, &[])
            .expect("terminal")
            .expect("store");
        assert_eq!(term.get_frame().area().width, 39, "the shrink never landed");
        assert!(body["short_id"].is_null(), "{body}");
        let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert_eq!(
            task["status"], "pending",
            "a key under the warning started the task"
        );
    }

    /// Review round 1: pick and the work chooser read the clock once, as
    /// they opened, so a run's clock stood still while the reader moved. The
    /// run here was started by an earlier process: the store is closed and
    /// opened again, and the screen reads only what it persisted. Each
    /// redraw measures `now - active_since` at the instant it is drawn.
    #[test]
    fn a_running_clock_read_from_a_reopened_store_moves_at_every_redraw() {
        use crate::tui::testing::{Recording, Script};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tasks.db");
        let db = db.to_str().unwrap();
        let since = {
            let mut be = Backend::Local(tasqx_core::Engine::open(db).expect("store"));
            be.call("task.add", &json!({ "title": "ferry timetable" }))
                .unwrap();
            be.call("task.start", &json!({ "ref": "1" })).unwrap();
            let t = be.call("task.get", &json!({ "ref": "1" })).unwrap();
            t["active_since"]
                .as_str()
                .unwrap()
                .parse::<jiff::Timestamp>()
                .unwrap()
        };
        let mut be = Backend::Local(tasqx_core::Engine::open(db).expect("reopened"));
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let at = |mins: i64| since + jiff::SignedDuration::from_mins(mins);
        let shown = |app: &tui::pick::App| {
            let mut term =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
            term.draw(|f| tui::pick::render(app, f)).unwrap();
            let buf = term.backend().buffer().clone();
            (0..buf.area().height)
                .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut app = open_pick(&mut be, &ctx, &[], None, at(12)).expect("candidates");
        assert!(shown(&app).contains("* 12m"), "{}", shown(&app));

        // Two frames: one before `j`, one before `q`, each a minute apart.
        let mut ticks = vec![at(16), at(17)].into_iter();
        let mut read = 0;
        let mut clock = || {
            read += 1;
            ticks.next().expect("a frame read the clock twice")
        };
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let mut input = Script::new().ch('j').ch('q');
        let chosen =
            pick_loop_at(&mut term, &mut input, &mut be, &mut app, &mut clock).expect("terminal");
        assert_eq!(chosen, None);
        assert_eq!(read, 2, "the clock is read once per frame");
        let text = shown(&app);
        assert!(text.contains("* 17m"), "{text}");
        let task = be.call("task.get", &json!({ "ref": "1" })).unwrap();
        assert_eq!(task["active_since"], json!(since.to_string()), "{task}");
    }

    /// A store where #2 is the next `water the plants`, the successor its
    /// completion made.
    pub(crate) fn with_a_successor() -> Backend {
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call(
            "task.add",
            &json!({ "title": "water the plants", "recurrence": "daily", "due": "2026-09-01" }),
        )
        .unwrap();
        be.call("task.done", &json!({ "ref": "1" })).unwrap();
        let two = be.call("task.get", &json!({ "ref": "2" })).unwrap();
        assert_eq!(two["title"], "water the plants");
        be
    }

    /// What can happen behind an open screen: the completion is undone, which
    /// takes #2 back, and an import brings a task that takes the number.
    pub(crate) fn hand_two_to_another_task(be: &mut Backend) {
        be.call("event.revert", &json!({})).unwrap();
        be.call(
            "store.import",
            &json!({ "tasks": [{
                "id": "0197f000-0000-7000-8000-000000000002",
                "short_id": 2,
                "title": "wipe the disk",
            }] }),
        )
        .unwrap();
        untouched(be);
    }

    /// #2 is the other task, and nothing was done to it.
    pub(crate) fn untouched(be: &mut Backend) {
        let two = be.call("task.get", &json!({ "ref": "2" })).unwrap();
        assert_eq!(two["title"], "wipe the disk");
        assert_eq!(two["status"], "pending", "{two}");
        assert!(two["claimed_by"].is_null(), "{two}");
    }

    /// The screen as `app` would draw it.
    pub(crate) fn text_of(app: &tui::pick::App, w: u16, h: u16) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        term.draw(|f| tui::pick::render(app, f)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Review of D320: the screen read and started by short id, so a number
    /// that passed to another task while it was open had that task's card
    /// shown and its clock started. It goes by the UUID now, and a task that
    /// is gone is said to be, with nothing done.
    #[test]
    fn a_number_that_passed_to_another_task_is_neither_read_nor_started() {
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode;
        const NOW: std::time::Duration = std::time::Duration::ZERO;
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let filter = ["@working".to_string()];
        let open = |be: &mut Backend| {
            let app = open_pick(be, &ctx, &filter, None, crate::clock::now()).unwrap();
            assert_eq!(app.selected().unwrap().short_id, 2);
            app
        };
        let drive = |be: &mut Backend, app: &mut tui::pick::App, mut keys: Script| {
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            let chosen = pick_loop(&mut term, &mut keys, be, app).unwrap();
            assert_eq!(keys.remaining(), 0);
            chosen
        };
        // Left with ctrl-c rather than q, so what the last key said stands.
        // From the list: Enter, then `s`.
        for (key, said) in [
            (KeyCode::Enter, "#2 no longer exists; nothing opened"),
            (KeyCode::Char('s'), "#2 no longer exists; nothing started"),
        ] {
            let mut be = with_a_successor();
            let mut app = open(&mut be);
            hand_two_to_another_task(&mut be);
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            let mut keys = Script::new().key(NOW, key);
            let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
            assert!(end.is_err(), "the screen closed: {end:?}");
            let text = text_of(&app, 80, 24);
            assert!(text.contains(said), "{text}");
            assert!(!text.contains("wipe the disk"), "{text}");
            untouched(&mut be);
        }
        // From a card that was read before the number passed on.
        let mut be = with_a_successor();
        let mut app = open(&mut be);
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let mut keys = Script::new().key(NOW, KeyCode::Enter).ch('j');
        assert!(pick_loop(&mut term, &mut keys, &mut be, &mut app).is_err());
        assert!(text_of(&app, 80, 24).contains("water the plants"));
        hand_two_to_another_task(&mut be);
        assert!(pick_loop(&mut term, &mut Script::new().ch('s'), &mut be, &mut app).is_err());
        let text = text_of(&app, 80, 24);
        assert!(text.contains("nothing started"), "{text}");
        untouched(&mut be);
        // After the choice, before the start.
        let mut be = with_a_successor();
        let mut app = open(&mut be);
        let chosen = drive(&mut be, &mut app, Script::new().ch('s'));
        assert_eq!(chosen.as_ref().map(|c| c.short_id), Some(2));
        hand_two_to_another_task(&mut be);
        let e = finish_pick(&mut be, &ctx, None, &app, chosen).unwrap_err();
        assert_eq!(e.message, "#2 no longer exists; nothing started");
        assert_eq!(e.code, ErrorCode::NotFound);
        untouched(&mut be);
    }

    /// Review of D320: Windows reports a repeat as a press, so an Enter held
    /// on the search opened the card (and, in `work`, launched an agent). It
    /// ends the search and stops there; a second press opens the card.
    #[test]
    fn an_enter_held_on_the_search_opens_no_card_and_a_second_press_does() {
        use crate::tui::testing::{Recording, Script};
        use ratatui::crossterm::event::KeyCode::Enter;
        let ms = std::time::Duration::from_millis;
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call("task.add", &json!({ "title": "ferry fares" }))
            .unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let query = || "/ferry".chars().fold(Script::new(), Script::ch);
        let held = || {
            query()
                .key(ms(0), Enter)
                .key(ms(500), Enter)
                .key(ms(33), Enter)
        };
        for (keys, card) in [
            (held(), false),
            (held().up(ms(5), Enter).tap(ms(700), Enter), true),
            (query().tap(ms(0), Enter).tap(ms(120), Enter), true),
        ] {
            let mut app = open_pick(&mut be, &ctx, &[], None, crate::clock::now()).unwrap();
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            let mut keys = keys;
            let end = pick_loop(&mut term, &mut keys, &mut be, &mut app);
            assert!(end.is_err(), "the screen closed: {end:?}");
            let text = text_of(&app, 80, 24);
            assert_eq!(app.mode() == tui::list::Mode::Detail, card, "{text}");
            let said = text.contains("Let go of enter, then press it again to read #1");
            assert_eq!(said, !card, "{text}");
        }
    }

    #[test]
    fn the_pager_walks_next_offset_and_stops_when_it_does_not_advance() {
        let mut seen: Vec<Value> = Vec::new();
        let pages = task_list_pages(
            |p| {
                seen.push(p.clone());
                Ok(match p["offset"].as_u64().unwrap() {
                    0 => json!({ "tasks": [1], "next_offset": 2 }),
                    2 => json!({ "tasks": [2], "next_offset": 2 }),
                    _ => unreachable!("a stalled page must end the walk"),
                })
            },
            json!({ "filter": "@working", "limit": 2 }),
        )
        .unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(
            seen[0],
            json!({ "filter": "@working", "limit": 2, "offset": 0 })
        );
        assert_eq!(seen[1]["offset"], 2);
        assert_eq!(seen[1]["filter"], "@working");
    }
}
