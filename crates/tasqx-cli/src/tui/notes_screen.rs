//! The notes browser's driver (D241, task #929): `tasqx notes` on a terminal,
//! and `N` from the dashboard. The widget lives in `tui::notes`; this reads
//! the notes, runs the alt-screen loop and makes the writes the screen asks
//! for, through the same `note.*` calls `tasqx note` makes.

use serde_json::json;
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::tui::notes::{Filter, Note, Op, Outcome};
use crate::{render, tui};

/// Every note of the project the screen was opened on (or of the store),
/// open and archived alike: the screen filters by status itself, so `a`
/// can bring a note back in the same session.
fn read_notes(be: &mut Backend, project: Option<&str>) -> Result<Vec<Note>, ApiError> {
    let mut params = json!({ "status": "all" });
    if let Some(p) = project {
        params["project"] = json!(p);
    }
    let page = be.call("note.list", &params)?;
    let now = crate::clock::now();
    Ok(page["notes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|n| {
            let added = n["created"]
                .as_str()
                .and_then(|s| s.parse::<jiff::Timestamp>().ok())
                .map_or_else(String::new, |t| render::day_ago(t, now));
            Note::new(n, added)
        })
        .collect())
}

/// Browse notes on a full screen until the reader leaves.
pub(crate) fn run_notes_screen(
    be: &mut Backend,
    ctx: &Ctx,
    filter: Filter,
) -> Result<(), ApiError> {
    let project = filter.project.clone();
    let mut app = tui::notes::App::new(
        read_notes(be, project.as_deref())?,
        filter,
        ctx.caps.unicode,
    );
    tui::with_terminal(|term| {
        notes_loop(
            term,
            &mut tui::Crossterm,
            be,
            ctx,
            &mut app,
            project.as_deref(),
        )
    })
    .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?
}

/// The notes browser on a terminal another screen already holds: the
/// dashboard's `N`, which stays on its alternate screen (D58, #31).
pub(crate) fn notes_on<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    ctx: &Ctx,
    filter: Filter,
) -> std::io::Result<Result<(), ApiError>> {
    let project = filter.project.clone();
    let notes = match read_notes(be, project.as_deref()) {
        Ok(notes) => notes,
        Err(e) => return Ok(Err(e)),
    };
    let mut app = tui::notes::App::new(notes, filter, ctx.caps.unicode);
    notes_loop(term, input, be, ctx, &mut app, project.as_deref())
}

/// Keys in, writes out, until the reader leaves. A refusal is the reader's to
/// see, never the end of the session; only a list that cannot be read again
/// ends it, as the inner `Err`.
fn notes_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    ctx: &Ctx,
    app: &mut tui::notes::App,
    project: Option<&str>,
) -> std::io::Result<Result<(), ApiError>> {
    use ratatui::crossterm::event::Event;
    let mut keys = tui::keys::Keys::new(input);
    loop {
        let size = term.size()?;
        app.observe(size.width, size.height);
        let drawn = term.draw(|f| tui::notes::render(app, &ctx.theme, &ctx.caps, f))?;
        let warned = tui::drew_warning(drawn.area);
        let question = app.unseen_question().filter(|_| !warned);
        if question.is_some_and(|q| tui::shows(drawn.buffer, &q)) {
            if keys.drop_typed()? {
                return Ok(Ok(()));
            }
            app.question_seen();
            // A resize may be among what was dropped.
            continue;
        }
        let Some((Event::Key(key), again)) = keys.next(None)? else {
            continue;
        };
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(Ok(()));
            }
            continue;
        }
        if again && app.is_asking() {
            app.still_held(&key);
            continue;
        }
        match app.on_key(key) {
            Outcome::Quit => return Ok(Ok(())),
            Outcome::Stay => {}
            Outcome::Do(op) => {
                if let Err(e) = perform(be, app, &op, project) {
                    return Ok(Err(e));
                }
            }
        }
    }
}

/// Make the write, read the list again and say what happened.
fn perform(
    be: &mut Backend,
    app: &mut tui::notes::App,
    op: &Op,
    project: Option<&str>,
) -> Result<(), ApiError> {
    let said = apply(be, op).map_err(|e| e.message);
    app.reload(read_notes(be, project)?);
    app.said(said);
    Ok(())
}

/// One write, and the line that says what it did.
fn apply(be: &mut Backend, op: &Op) -> Result<String, ApiError> {
    match op {
        Op::Status {
            id,
            short_id,
            rev,
            to,
        } => {
            be.call(
                "note.update",
                &json!({ "id": id, "status": to, "expected_rev": rev }),
            )?;
            let verb = if *to == "open" {
                "Unarchived"
            } else {
                "Archived"
            };
            Ok(format!("{verb} note #{short_id}"))
        }
        Op::Promote {
            id,
            short_id,
            rev,
            to,
        } => {
            let out = be.call(
                "note.promote",
                &json!({ "id": id, "to": to, "expected_rev": rev }),
            )?;
            Ok(match out.get("task") {
                Some(t) => format!(
                    "Promoted note #{short_id} to task #{} and archived it",
                    t["short_id"]
                ),
                None => format!(
                    "Promoted note #{short_id} to the memory doc {:?} and archived it",
                    render::san(out["doc"]["title"].as_str().unwrap_or(""))
                ),
            })
        }
        Op::Remove {
            id,
            short_id,
            rev,
            body,
        } => {
            let changed = || {
                ApiError::conflict(format!(
                    "kept note #{short_id}: it changed since it was read"
                ))
            };
            // The words are compared here because an import can change them
            // without a new rev; the rev, where the row is deleted (#166).
            let held = be.call("note.get", &json!({ "id": id }))?;
            if held["body"].as_str() != Some(body) {
                return Err(changed());
            }
            be.call("note.remove", &json!({ "id": id, "expected_rev": rev }))
                .map_err(|e| match e.code {
                    tasqx_core::ErrorCode::Conflict => changed(),
                    _ => e,
                })?;
            Ok(format!("Removed note #{short_id}"))
        }
    }
}

#[cfg(test)]
mod tests;
