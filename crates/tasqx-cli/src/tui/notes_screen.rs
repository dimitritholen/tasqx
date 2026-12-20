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
    loop {
        let size = term.size()?;
        app.observe(size.width, size.height);
        let drawn = term.draw(|f| tui::notes::render(app, &ctx.theme, &ctx.caps, f))?;
        let warned = tui::drew_warning(drawn.area);
        let Some(Event::Key(key)) = input.next(None)? else {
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
        match app.on_key(key) {
            Outcome::Quit => return Ok(Ok(())),
            Outcome::Stay => {}
            Outcome::Do(op) => {
                let said = apply(be, &op).map_err(|e| e.message);
                match read_notes(be, project) {
                    Ok(notes) => app.reload(notes),
                    Err(e) => return Ok(Err(e)),
                }
                app.said(said);
            }
        }
    }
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
        Op::Remove { id, short_id, rev } => {
            // `note.remove` takes no rev, so the one read is compared here:
            // a note edited since the screen read it is not removed unseen.
            let held = be.call("note.get", &json!({ "id": id }))?;
            if held["_rev"].as_i64() != Some(*rev) {
                return Err(ApiError::conflict(format!(
                    "note #{short_id} changed since this screen read it, so it was not removed; \
                     it is shown as it is now"
                )));
            }
            be.call("note.remove", &json!({ "id": id }))?;
            Ok(format!("Removed note #{short_id}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::testing::{Recording, Script};

    /// Review round 1: under the floor the browser shows only the warning, and
    /// `a` there archived the note under the hidden cursor. Every key but the
    /// way out does nothing until the window is big enough again.
    #[test]
    fn under_the_floor_a_hidden_a_archives_nothing() {
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call("note.add", &json!({ "body": "keep me" })).unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
        let mut input = Script::new().ch('a').ch('q');
        notes_on(&mut term, &mut input, &mut be, &ctx, Filter::default())
            .expect("terminal")
            .expect("store");
        let open = be.call("note.list", &json!({ "status": "open" })).unwrap();
        assert_eq!(
            open["notes"].as_array().map(Vec::len),
            Some(1),
            "a hidden a archived the note"
        );
        assert_eq!(input.remaining(), 0);
    }
}
