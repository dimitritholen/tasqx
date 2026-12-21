//! A stored body on its way out and back (D241, D305, D332): a read cuts it to
//! a prefix only, and an update that would put such a cut in the place of the
//! whole body is refused.

use serde_json::{json, Value};

use super::answer::{too_large, tool_error};
use super::budget::{api_call, json_size, plain};
use super::limits::{ANNOTATION_BODY_CAP, RESPONSE_BUDGET_BYTES};
use super::spec::ToolSpec;
use crate::dispatch::dispatch;
use crate::engine::Engine;

/// The read that returns a body whole, for [`Prep::refuse_cut_body`].
#[derive(Clone, Copy, PartialEq)]
pub(super) enum CutBodyRead {
    /// `note.get`, the `get_note` action.
    Note,
    /// `memory.get`, the `get_memory` action.
    Doc,
    /// `task.get`, whose view cuts each annotation.
    Annotation,
}

/// Refuse a `body` that is a strict prefix of the one it would replace, unless
/// the call says `replace_body: true` (D332). A caller chooses its own cap, so
/// no size tells a cut read from an edit; only the caller can. A doc is also
/// read in slices from the middle, so for a doc any shorter body counts (D305).
///
/// `note.update`, `memory.update` and `annotation.update` themselves store what
/// they are sent.
pub(super) fn refuse_cut_body(engine: &Engine, spec: &ToolSpec, args: &Value) -> Result<(), Value> {
    let (Some(read), Some(body)) = (spec.prep.refuse_cut_body, args["body"].as_str()) else {
        return Ok(());
    };
    if args["replace_body"] == json!(true) {
        return Ok(());
    }
    let Some((what, stored, page)) = stored_body(engine, read, args) else {
        return Ok(());
    };
    let shorter = body.len() < stored.len();
    if !shorter || !(read == CutBodyRead::Doc || stored.starts_with(body)) {
        return Ok(());
    }
    Err(tool_error(
        "conflict",
        format!(
            "this body is shorter than the stored {what} ({} of {} bytes) and is probably a cut \
             read or a slice of it. Pass `replace_body: true` to replace the whole body, or read \
             it whole with {page}max_body_bytes = {}) and resend",
            body.len(),
            stored.len(),
            whole_cap(stored.len() as u64)
        ),
    ))
}

/// What the update in `args` would replace: its name, its whole stored body,
/// and the read that selects it, open for the cap. `None` when there is none
/// to read: the update itself then refuses.
fn stored_body(
    engine: &Engine,
    read: CutBodyRead,
    args: &Value,
) -> Option<(&'static str, String, String)> {
    let held = |method: &str, key: &str| {
        let found = dispatch(engine, method, &json!({ key: args[key] })).ok()?;
        Some(found)
    };
    let (what, body, page) = match read {
        CutBodyRead::Note => {
            let note = held("note.get", "id")?;
            (
                "note",
                note["body"].clone(),
                "tasqx_browse get_note (".into(),
            )
        }
        CutBodyRead::Doc => {
            let doc = held("memory.get", "id")?;
            (
                "doc",
                doc["body"].clone(),
                "tasqx_browse get_memory (".into(),
            )
        }
        CutBodyRead::Annotation => {
            let task = held("task.get", "ref")?;
            let rows = task["annotations"].as_array()?;
            let at = annotation_at(rows, &plain(&args["annotation_id"]))?;
            // A page of history counts from the newest.
            let page = format!(
                "tasqx_get_task (annotations_offset = {}, annotations_limit = 1, ",
                rows.len() - 1 - at
            );
            ("annotation", rows[at]["body"].clone(), page)
        }
    };
    Some((what, body.as_str()?.to_string(), page))
}

/// The index of the annotation `name` names, as `annotation.update` reads it:
/// an id, a prefix of 8 characters or more, or a 1-based position.
fn annotation_at(rows: &[Value], name: &str) -> Option<usize> {
    let named = |row: &Value| row["id"].as_str().is_some_and(|id| id.starts_with(name));
    let by_id = || rows.iter().position(named);
    let by_position = || name.parse::<usize>().ok()?.checked_sub(1);
    let at = (name.len() >= 8).then(by_id).flatten();
    at.or_else(by_position).filter(|at| *at < rows.len())
}

/// The `max_body_bytes` that reads a body of `bytes` whole: past the default
/// cap, because only a raised one is answered past the budget (D148).
fn whole_cap(bytes: u64) -> u64 {
    bytes.max(ANNOTATION_BODY_CAP + 1)
}

/// A `memory.get` or `note.get` answer cut to [`RESPONSE_BUDGET_BYTES`] by its
/// serialized size (D305), always to a prefix of the body it holds; or the
/// `response_too_large` refusal when not even one character of body fits
/// beside its own fields.
///
/// Quotes, backslashes and control characters grow on the wire, and unevenly,
/// so a ratio taken over the whole slice misjudges a body whose escapes
/// cluster at one end. The cut is a bisection over the slice's character
/// boundaries instead, each candidate measured, and it never re-reads the
/// store.
///
/// A caller who raised `max_body_bytes` past the default asked for the bytes
/// on purpose, D148's escape, and is answered as asked.
pub(super) fn fit_body(method: &str, args: &Value, first: Value) -> Result<Value, Value> {
    let raised = args["max_body_bytes"]
        .as_u64()
        .is_some_and(|c| c > ANNOTATION_BODY_CAP);
    if raised || json_size(&first) <= RESPONSE_BUDGET_BYTES {
        return Ok(first);
    }
    // Every character end but the last: the whole slice is already over.
    let body = first["body"].as_str().unwrap_or_default();
    let ends: Vec<usize> = body.char_indices().map(|(at, _)| at).skip(1).collect();
    let size = |end: &usize| json_size(&cut_at(method, &first, *end));
    let fitting = ends.partition_point(|end| size(end) <= RESPONSE_BUDGET_BYTES);
    if let Some(last) = fitting.checked_sub(1) {
        return Ok(cut_at(method, &first, ends[last]));
    }
    let whole = api_call(method, &json!({ "id": first["id"] }));
    Err(too_large(
        ends.first().map_or_else(|| json_size(&first), size),
        "its own fields, such as its title,",
        &format!("{whole}, which has no payload limit"),
    ))
}

/// `read` with its body cut at byte `end`, naming the read that goes on: a
/// doc's `next_body_offset`, or the cap that reads a note whole.
fn cut_at(method: &str, read: &Value, end: usize) -> Value {
    let body = read["body"].as_str().unwrap_or_default();
    let start = read["body_offset"].as_u64().unwrap_or(0);
    let total = read["body_bytes"]
        .as_u64()
        .unwrap_or(start + body.len() as u64);
    let mut cut = read.clone();
    cut["body"] = json!(&body[..end]);
    cut["body_truncated"] = json!(true);
    if method == "note.get" {
        cut["read_whole"] = json!(format!("max_body_bytes: {}", whole_cap(total)));
    } else {
        cut["next_body_offset"] = json!(start + end as u64);
    }
    cut["body_bytes"] = json!(total);
    cut
}
