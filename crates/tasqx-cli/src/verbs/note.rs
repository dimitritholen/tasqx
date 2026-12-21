//! `tasqx note` and `tasqx notes`.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::command::NoteAction;
use crate::theme::Ctx;
use crate::verbs::echo::read_back_or_self;
use crate::{render, CmdOutcome};

/// `tasqx note …` (D241): capture a note, print one, or change one. A first
/// word naming a note followed by anything but a subverb is refused rather
/// than stored, because `tasqx note 42 "…"` annotated task 42 until the
/// `note` alias of `annotate` went.
pub(crate) fn run_note(
    be: &mut Backend,
    ctx: &Ctx,
    action: Option<NoteAction>,
    text: Vec<String>,
    project: Option<String>,
) -> CmdOutcome {
    let Some(action) = action else {
        let (mark, words) = crate::argv::note_words(&text);
        let first = words.first().map(String::as_str).unwrap_or_default();
        // `note archive 7`, or a lone `note rm`: a command typed the wrong
        // way round, refused rather than stored. `note edit the readme` is text.
        if mark == Some(crate::argv::NOTE_SUBVERB)
            && words.get(1).is_none_or(|w| crate::argv::names_a_note(w))
        {
            let n = words.get(1).map_or("<n>", String::as_str);
            return Err(tasqx_core::ApiError::bad_request(format!(
                "did you mean: tasqx note {n} {first}? To store this as text, put -- before it"
            )));
        }
        if mark.is_none() && crate::argv::names_a_note(first) {
            if words.len() == 1 {
                // Printing files nothing: refused like `archive --project`,
                // never silently dropped.
                if project.is_some() {
                    return Err(tasqx_core::ApiError::bad_request(format!(
                        "`tasqx note {first}` prints a note and takes no --project"
                    )));
                }
                let result = be.call("note.get", &json!({ "id": first }))?;
                let text = render::note_shown(ctx, &result, crate::clock::now());
                return Ok((result, text));
            }
            return Err(tasqx_core::ApiError::bad_request(format!(
                "`tasqx note {first}` takes edit, archive, unarchive, rm or promote next; \
                 to annotate task {first}, use: tasqx annotate {first} \"…\""
            )));
        }
        let mut params = json!({ "body": words.join(" ") });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        let result = be.call("note.add", &params)?;
        let text = note_echo(ctx, "Noted", &result, NoteLine::WithBody);
        return Ok((result, text));
    };
    let (result, text) = match action {
        NoteAction::Edit { id, text } => {
            // Pinned to the rev read here, so an edit landing in between is
            // a conflict rather than overwritten.
            let held = be.call("note.get", &json!({ "id": id }))?;
            let result = be.call(
                "note.update",
                &json!({
                    "id": id,
                    "body": crate::argv::note_words(&text).1.join(" "),
                    "expected_rev": held["_rev"],
                }),
            )?;
            let text = note_echo(ctx, "Updated note", &result, NoteLine::WithBody);
            (result, text)
        }
        NoteAction::Archive { id } => {
            let result = be.call("note.update", &json!({ "id": id, "status": "archived" }))?;
            let text = note_echo(ctx, "Archived note", &result, NoteLine::HeadOnly);
            (result, text)
        }
        NoteAction::Unarchive { id } => {
            let result = be.call("note.update", &json!({ "id": id, "status": "open" }))?;
            let text = note_echo(ctx, "Unarchived note", &result, NoteLine::HeadOnly);
            (result, text)
        }
        NoteAction::Rm { id } => {
            // Read first: the removal's answer no longer carries the text,
            // and the echo says what is gone.
            let gone = be.call("note.get", &json!({ "id": id }))?;
            let result = be.call("note.remove", &json!({ "id": id }))?;
            let head = note_echo(ctx, "Removed note", &result, NoteLine::HeadOnly);
            let head = head.trim_end();
            let plain = format!("Removed note #{}", result["short_id"]);
            let room = ctx.cols.saturating_sub(render::width(&plain) + 5);
            let line = render::san(render::note_first_line(gone["body"].as_str().unwrap_or("")));
            let text = format!(
                "{head}  {}  {}\n",
                ctx.mid(),
                render::truncate(&line, room, ctx.caps.unicode)
            );
            (result, text)
        }
        NoteAction::Promote { id, to, title } => {
            let mut params = json!({ "id": id, "to": to });
            if let Some(t) = title {
                params["title"] = json!(t);
            }
            let result = be.call("note.promote", &params)?;
            let mut text = if let Some(task) = result.get("task") {
                let card = read_back_or_self(be, task);
                render::added(ctx, &card, crate::clock::now())
            } else {
                format!(
                    "Stored {}  ·  {}\n",
                    render::san(result["doc"]["id"].as_str().unwrap_or("?")),
                    render::san(result["doc"]["title"].as_str().unwrap_or("?"))
                )
            };
            text.push_str(&note_echo(
                ctx,
                "Archived note",
                &result["note"],
                NoteLine::HeadOnly,
            ));
            (result, text)
        }
    };
    Ok((result, text))
}

/// Whether a note write's echo carries the note's first line.
#[derive(Clone, Copy)]
enum NoteLine {
    WithBody,
    HeadOnly,
}

/// A note write's echo: the verb, the note's number and, for a write that
/// set the text, its first line, whole, so a URL in it stays copyable. The
/// outcome carries the weight, as every write echo's does (D126).
fn note_echo(ctx: &Ctx, verb: &str, note: &Value, line: NoteLine) -> String {
    let head = format!(
        "{} #{}",
        ctx.paint("card.strong", verb),
        note["short_id"].as_i64().unwrap_or(0)
    );
    match line {
        NoteLine::WithBody => format!(
            "{head}  {}  {}\n",
            ctx.mid(),
            render::san(render::note_first_line(note["body"].as_str().unwrap_or("")))
        ),
        NoteLine::HeadOnly => format!("{head}\n"),
    }
}

/// `tasqx notes` (D241): one `note.list` read, drawn as a table.
pub(crate) fn run_notes(be: &mut Backend, ctx: &Ctx, params: Value) -> CmdOutcome {
    let result = be.call("note.list", &params)?;
    let open_only = params["status"] == "open";
    let text = render::notes_table(ctx, &result, crate::clock::now(), open_only);
    Ok((result, text))
}
