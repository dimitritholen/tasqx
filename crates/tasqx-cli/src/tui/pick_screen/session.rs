//! The loop: draw, wait, act, read again.

use std::time::Duration;

use ratatui::crossterm::event::Event;
use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use super::{pick_candidates, pick_rows, Chosen};
use crate::backend::Backend;
use crate::tui;
use crate::tui::ticker::Ticker;
use crate::work::work_candidates;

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
pub(super) fn pick_loop_at<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    app: &mut tui::pick::App,
    clock: &mut dyn FnMut() -> jiff::Timestamp,
) -> std::io::Result<Option<Chosen>> {
    // No mark: the rows were read before this loop began, so the first tick
    // reads them again rather than miss a write in between.
    let mut ticker = Ticker::new(None, input.now());
    // How long the loop has waited for the next event, over every tick in
    // between: a held Enter is told from a fresh one by it (D320).
    let mut waited = Duration::ZERO;
    loop {
        // Re-read every iteration, so a resize between key presses changes
        // the page size and the card's width along with everything else.
        let size = term.size()?;
        app.observe(size.width, size.height);
        if app.wanted().is_some() {
            read_text(be, app);
        }
        // One instant per frame: the running clock is measured from the
        // run's persisted start, so it moves while the reader does, without
        // reading the store again (D312).
        app.retime(clock());
        let warned = tui::drew_warning(term.draw(|f| tui::pick::render(app, f))?.area);
        let asked = input.now();
        let event = event_within(ticker.left(asked), input)?;
        // How long the frame was there before the event came.
        let shown = input.now().saturating_duration_since(asked);
        waited += shown;
        let Some(event) = event else {
            refresh(be, app, &mut ticker, input.now(), clock());
            ticker.ended(input.now());
            continue;
        };
        let waited = std::mem::take(&mut waited);
        // Resize and paste events just redraw; only keys are decisions.
        let Event::Key(key) = event else {
            continue;
        };
        app.hear(&key, waited, shown);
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
            Some(tui::pick::Action::Start { short_id, id }) => {
                if still_starts(be, app, &id) {
                    return Ok(Some(Chosen { short_id, id }));
                }
            }
            Some(tui::pick::Action::Cancel) => return Ok(None),
            None => {}
        }
    }
}

/// The next event, or `None` when the tick comes first. One that is due runs
/// before a key that is queued (#33).
fn event_within(left: Duration, input: &mut dyn tui::Input) -> std::io::Result<Option<Event>> {
    if left.is_zero() {
        return Ok(None);
    }
    input.next(Some(left))
}

/// A tick: the list and the open text read again when the store moved. A read
/// that fails is said on the strip and tried again at the next tick, and the
/// screen stays.
///
/// Always on, whatever `dashboard.refresh` says: that setting leaves the
/// dashboard its `r`, and this screen has no key to read the list again.
fn refresh(
    be: &mut Backend,
    app: &mut tui::pick::App,
    ticker: &mut Ticker,
    now: std::time::Instant,
    at: jiff::Timestamp,
) {
    let read = ticker.due(be, now).and_then(|due| {
        let Some(due) = due else {
            return Ok(());
        };
        let listed = if app.choose {
            work_candidates(be)?
        } else {
            pick_candidates(be, &app.asked, Some(&app.me))?
        };
        app.replace(pick_rows(&listed), at);
        ticker.caught_up(due, now);
        read_text(be, app);
        Ok(())
    });
    let failed = |e: ApiError| format!("the list could not be read again: {}", e.message);
    app.unread = read.err().map(failed);
}

/// Read the open task, if one is open: the card `tasqx show` prints (D122). A task that
/// cannot be read says so on the card rather than ending the session: the
/// other tasks are still there to pick.
fn read_text(be: &mut Backend, app: &mut tui::pick::App) {
    let Some((short_id, id)) = app.reading().map(|r| (r.short_id, r.id.clone())) else {
        return;
    };
    match read(be, &id) {
        Err(e) if e.code == ErrorCode::NotFound => app.gone(),
        got => app.set_detail(
            &id,
            got.map_err(|e| format!("#{short_id} could not be read: {}", e.message)),
        ),
    }
}

/// Whether the task `s` asked for can start, by an answer read now.
fn still_starts(be: &mut Backend, app: &mut tui::pick::App, id: &str) -> bool {
    if app.sent_blind() {
        return false;
    }
    match read(be, id) {
        Err(e) if e.code == ErrorCode::NotFound => {
            app.gone();
            false
        }
        // Done or claimed since it was read: said, and nothing starts.
        Ok(task) => app.recheck(id, &task),
        // Any other fault is the start's own to report.
        Err(_) => true,
    }
}

/// One task, read by its UUID.
fn read(be: &mut Backend, id: &str) -> Result<Value, ApiError> {
    be.call("task.get", &json!({ "ref": id }))
}
