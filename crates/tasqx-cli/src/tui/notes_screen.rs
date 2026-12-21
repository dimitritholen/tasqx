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
        if let (false, Some(question)) = (warned, app.unseen_question()) {
            if tui::shows(drawn.buffer, &question) {
                if tui::fresh_answer(input)? {
                    return Ok(Ok(()));
                }
                app.question_seen();
                continue;
            }
        }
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
        Op::Remove {
            id,
            short_id,
            rev,
            body,
        } => {
            let changed = || {
                ApiError::conflict(format!(
                    "note #{short_id} changed since this screen read it, so it was not removed; \
                     it is shown as it is now"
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
mod tests {
    use super::*;
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode;
    use std::time::Duration;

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

    /// A store with three notes, and the numbers of the notes it holds.
    fn three() -> Backend {
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        seed(&mut be);
        be
    }

    fn seed(be: &mut Backend) {
        for body in ["first", "second", "third"] {
            be.call("note.add", &json!({ "body": body })).unwrap();
        }
    }

    fn left(be: &mut Backend) -> Vec<i64> {
        let page = be.call("note.list", &json!({ "status": "all" })).unwrap();
        let mut ids: Vec<i64> = page["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["short_id"].as_i64().unwrap())
            .collect();
        ids.sort_unstable();
        ids
    }

    /// The browser over `be`, and the keys pressed on it.
    fn press(be: &mut Backend, input: &mut dyn tui::Input) {
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        notes_on(&mut term, input, be, &ctx, Filter::default())
            .expect("terminal")
            .expect("store");
    }

    /// Long enough for a person to have read the question.
    const READ: Duration = Duration::from_millis(400);

    /// Task #75, against a store: `x` and then a plain `y` take exactly the
    /// note shown, from the inbox and from the reader, which goes back to the
    /// list.
    #[test]
    fn x_then_y_removes_exactly_the_note_shown() {
        for open in [false, true] {
            let mut input = Script::new().ch('j');
            if open {
                input = input.key(Duration::ZERO, KeyCode::Enter);
            }
            let mut input = input.ch('x').key(READ, KeyCode::Char('y')).ch('q');
            let mut be = three();
            press(&mut be, &mut input);
            assert_eq!(left(&mut be), [1, 3]);
            assert_eq!(input.remaining(), 0);
        }
    }

    /// Every other key keeps the note, and a second `y` finds no question.
    #[test]
    fn any_other_answer_removes_nothing() {
        let ch = KeyCode::Char;
        for no in [
            ch('n'),
            ch('Y'),
            ch('x'),
            ch('j'),
            ch('q'),
            ch('a'),
            KeyCode::Esc,
            KeyCode::Enter,
            KeyCode::Down,
        ] {
            let mut be = three();
            let input = Script::new().ch('j').ch('x').key(READ, no);
            press(&mut be, &mut input.ch('y').ch('q'));
            assert_eq!(left(&mut be), [1, 2, 3], "{no:?}");
        }
    }

    /// Text that arrives as keys, pasted or typed ahead, holds no answer: what
    /// came before the question was on screen is dropped. One write of `xyxy`
    /// used to remove two notes.
    #[test]
    fn a_burst_of_keys_answers_no_question() {
        let mut be = three();
        let burst = Script::new().ch('x').ch('y').ch('x').ch('y');
        // Slower than a paste, but nobody reads a question in this time.
        let burst = burst.key(Duration::from_millis(30), KeyCode::Char('y'));
        let mut input = burst
            .key(READ, KeyCode::Char('n'))
            .key(READ, KeyCode::Char('q'));
        press(&mut be, &mut input);
        assert_eq!(left(&mut be), [1, 2, 3]);
        assert_eq!(input.remaining(), 0);
    }

    /// Keys with something done to the store just before the last but one: by
    /// then the question is on screen, and that key is the `y`.
    struct Meanwhile<F: FnMut()> {
        keys: Script,
        act: Option<F>,
    }

    impl<F: FnMut()> tui::Input for Meanwhile<F> {
        fn next(
            &mut self,
            timeout: Option<Duration>,
        ) -> std::io::Result<Option<ratatui::crossterm::event::Event>> {
            if timeout.is_none() && self.keys.remaining() == 2 {
                if let Some(mut act) = self.act.take() {
                    act();
                }
            }
            self.keys.next(timeout)
        }

        fn now(&self) -> std::time::Instant {
            self.keys.now()
        }
    }

    /// Another client changes the note while its question is on screen: an
    /// edit, and an import that brings other words under the same `_rev`,
    /// which no revision check can see. The words the reader saw are not
    /// there any more, so nothing is removed.
    #[test]
    fn a_note_whose_words_changed_under_the_question_is_not_removed() {
        for import in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("tasks.db");
            let open = || Backend::Local(tasqx_core::Engine::open(path.to_str().unwrap()).unwrap());
            let mut be = open();
            seed(&mut be);
            let mut other = open();
            let act = || {
                if import {
                    let mut all = other.call("store.export", &json!({})).unwrap();
                    let notes = all["notes"].as_array_mut().unwrap();
                    let second = notes.iter_mut().find(|n| n["short_id"] == 2).unwrap();
                    second["body"] = json!("other words, same rev");
                    other.call("store.import", &all).unwrap();
                } else {
                    let edit = json!({ "id": 2, "body": "edited" });
                    other.call("note.update", &edit).unwrap();
                }
            };
            let keys = Script::new().ch('j').ch('x').key(READ, KeyCode::Char('y'));
            let mut input = Meanwhile {
                keys: keys.ch('q'),
                act: Some(act),
            };
            press(&mut be, &mut input);
            assert!(input.act.is_none(), "the store never changed");
            assert_eq!(left(&mut be), [1, 2, 3], "import: {import}");
            let held = be.call("note.get", &json!({ "id": 2 })).unwrap();
            assert_ne!(held["body"], "second");
        }
    }
}
