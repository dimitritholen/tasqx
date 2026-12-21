//! `tasqx annotate` and `unannotate`, and where a note's text comes from.

use std::io::{IsTerminal, Read};

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::verbs::echo::echo_write;
use crate::verbs::editor::{editor_body, editor_command};
use crate::{render, CmdOutcome};

/// All of stdin, verbatim (as `import -` reads it); empty or blank is refused
/// so a closed pipe never stores a blank note.
fn stdin_body() -> Result<String, tasqx_core::ApiError> {
    let mut s = String::new();
    std::io::stdin()
        .read_to_string(&mut s)
        .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read stdin: {e}")))?;
    if s.trim().is_empty() {
        return Err(tasqx_core::ApiError::bad_request(
            "stdin is empty: no note stored",
        ));
    }
    Ok(s)
}

/// The current text of annotation `id` on `task`, to pre-fill the editor.
fn annotation_body(be: &mut Backend, task: &str, id: &str) -> Result<String, tasqx_core::ApiError> {
    let t = be.call("task.get", &json!({ "ref": task }))?;
    t.get("annotations")
        .and_then(Value::as_array)
        .and_then(|a| {
            // D211: the id, a unique prefix of 8+ characters, or the 1-based
            // position `show` prints (the page is the whole list here).
            let pos = id.parse::<usize>().ok().filter(|_| id.len() < 8);
            let mut hit = a.iter().enumerate().filter(|(i, n)| {
                n["id"] == id
                    || pos == Some(i + 1)
                    || (id.len() >= 8 && n["id"].as_str().is_some_and(|x| x.starts_with(id)))
            });
            let first = hit.next();
            let exact = first.filter(|(_, n)| n["id"] == id);
            exact
                .or(first.filter(|_| hit.next().is_none()))
                .map(|(_, n)| n)
        })
        .and_then(|n| n["body"].as_str())
        .map(str::to_string)
        .ok_or_else(|| tasqx_core::ApiError::bad_request(format!("no annotation {id} on {task}")))
}

/// `tasqx annotate` — add a note, with `--edit <id>` correct one in place
/// (`annotation.update`, D165), or with `--move <id> --to <task>` send it to
/// another task (`annotation.move`, D211).
pub(crate) fn run_annotate(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    edit: Option<String>,
    move_to: Option<(String, String)>,
    text: Vec<String>,
) -> CmdOutcome {
    // #1114: `-` and a bare verb on a pipe read stdin; a bare verb on a
    // terminal opens the editor (on the note's current text under `--edit`).
    let body = match text.as_slice() {
        _ if move_to.is_some() => String::new(),
        [dash] if dash == "-" => stdin_body()?,
        [] if !std::io::stdin().is_terminal() => stdin_body()?,
        [] => {
            let initial = match &edit {
                Some(id) => annotation_body(be, &r#ref, id)?,
                None => String::new(),
            };
            editor_body(&editor_command(), &initial)?
        }
        _ => text.join(" "),
    };
    let (method, params) = match (edit, move_to) {
        (_, Some((id, to))) => (
            "annotation.move",
            json!({ "ref": r#ref, "annotation_id": id, "to": to }),
        ),
        (Some(id), None) => (
            "annotation.update",
            json!({ "ref": r#ref, "annotation_id": id, "body": body }),
        ),
        (None, None) => ("annotation.add", json!({ "ref": r#ref, "body": body })),
    };
    echo_write(be, method, &params, |_, result, task, now| {
        let word = match method {
            "annotation.move" => format!("note moved to #{}", result["to"]["short_id"]),
            "annotation.update" => "note edited".to_string(),
            _ => "annotated".to_string(),
        };
        render::annotated(ctx, result, task, now, &word)
    })
}

/// `tasqx unannotate` — scrub one annotation's text by id (D113).
///
/// A hard delete, not a hide: `annotation.remove` overwrites the body in the
/// store, and the answer carries only the id and the removal instant — never
/// the text, since echoing it back would recreate the leak this verb exists to
/// close.
pub(crate) fn run_unannotate(
    be: &mut Backend,
    ctx: &Ctx,
    r#ref: String,
    annotation_id: String,
) -> CmdOutcome {
    echo_write(
        be,
        "annotation.remove",
        &json!({ "ref": r#ref, "annotation_id": annotation_id }),
        |_, _, task, now| render::annotation_removed(ctx, task, now),
    )
}

#[cfg(test)]
mod tests;
