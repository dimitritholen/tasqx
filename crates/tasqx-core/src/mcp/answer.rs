//! The shapes of a `tools/call` result: JSON, a view, both, or an error.

use serde_json::{json, Value};

use super::{budget, limits::RESPONSE_BUDGET_BYTES};

/// A successful `tools/call` result: the core method's JSON result carried as
/// text content.
pub(super) fn tool_ok(result: &Value) -> Value {
    json!({
        "content": [
            { "type": "text", "text": serde_json::to_string(result).unwrap_or_default() }
        ],
        "isError": false
    })
}

/// A successful `tools/call` result carrying a rendered human view ahead of the
/// machine-readable JSON.
///
/// Order is deliberate. Clients that surface only the first block prominently
/// then surface the readable one, and a model reading in order takes its cue
/// from what leads. An empty view degrades to [`tool_ok`]: presentation must
/// never be able to make a working call look broken.
pub(super) fn tool_ok_with_view(view: String, result: &Value) -> Value {
    if view.is_empty() {
        return tool_ok(result);
    }
    json!({
        "content": [
            { "type": "text", "text": view },
            { "type": "text", "text": serde_json::to_string(result).unwrap_or_default() }
        ],
        "isError": false
    })
}

/// Wrap a block in a `text` code fence — D146's card, ready to be pasted.
///
/// The fence is not decoration. A 72-column box is a box only while its lines
/// are rendered in a monospaced run, and the surfaces this response is read in
/// render a text block as markdown: unfenced, the border glyphs join the
/// paragraph around them and the card becomes one long line of `│`. `text`
/// rather than a language name, because there is no language — a highlighter
/// handed one would colour the borders.
///
/// The card already ends in a newline and the closing fence must not be
/// preceded by a blank line, so the trailing one is taken off and put back:
/// exactly one `\n` inside the fence and exactly one after it, whatever the
/// block arrived with.
pub(super) fn fence(block: &str) -> String {
    let body = block.strip_suffix('\n').unwrap_or(block);
    format!("```text\n{body}\n```\n")
}

/// One text block, verbatim. Since D151 this is the ordinary `task.get` and
/// `task.brief` answer — the rendered view, fitted to the budget, with no
/// omission to explain — and it also carries the view plus
/// [`view_only_text`]'s notice on the one path where a caller asked for both
/// blocks and the two did not fit.
pub(super) fn tool_ok_text(text: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

/// A task whose own fields are over the budget: no tool answers it, and its
/// failed checks are counted here because nothing else says so (D332).
pub(super) fn task_too_large(bytes: usize, what: &str, task: &Value) -> Value {
    let checks = match budget::failed_note(&task["checks"]) {
        none if none.is_empty() => none,
        failed => format!(
            " with its {} checks{failed},",
            task["checks"].as_array().map_or(0, Vec::len)
        ),
    };
    let read = json!({ "ref": task["short_id"] });
    let lever = format!(
        "read its short columns with `tasqx_list_tasks`, naming them in `fields`; for all of \
         it, {}",
        budget::api_call("task.get", &read)
    );
    too_large(bytes, &format!("{what}{checks}"), &lever)
}

/// D292: an answer with nothing left to cut under [`RESPONSE_BUDGET_BYTES`],
/// refused naming `what` is over and the `lever` that makes it fit.
pub(super) fn too_large(bytes: usize, what: &str, lever: &str) -> Value {
    tool_error_with_data(
        "response_too_large",
        format!(
            "{what} is {bytes} bytes, over the {RESPONSE_BUDGET_BYTES}-byte response budget: {lever}."
        ),
        Some(json!({ "bytes": bytes, "budget": RESPONSE_BUDGET_BYTES })),
    )
}

/// An error `tools/call` result (scope denial, an invalid `action`, or a core
/// `ApiError`): the code + message as text content, flagged `isError`, with
/// no structured detail. Most refusals raised inside this server (an unknown
/// tool name, a scope denial) have none to carry; a dispatch `ApiError` goes
/// through [`tool_error_with_data`] instead.
pub(super) fn tool_error(code: &str, message: impl Into<String>) -> Value {
    tool_error_with_data(code, message, None)
}

/// The same `tools/call` error shape as [`tool_error`], plus the `data` a core
/// `ApiError` carries — both as a `structuredContent.error` object beside the
/// text block.
///
/// Before this, `code` and `data` reached an MCP caller only as a substring of
/// prose (`error [not_found]: ...`), an undocumented wire format `code` had to
/// be regex-matched out of and `data` could not be recovered from at all —
/// while the same failure over `tasqx api` answers a machine-readable
/// `{code, message, data}` envelope. `structuredContent` is additive: the text
/// block is unchanged, so nothing that already parses `content[0].text` is
/// affected.
pub(super) fn tool_error_with_data(
    code: &str,
    message: impl Into<String>,
    data: Option<Value>,
) -> Value {
    // D332: only a refusal that quotes a huge argument is this long.
    let message = budget::cut_middle(&message.into(), RESPONSE_BUDGET_BYTES / 2);
    let mut error = json!({ "code": code, "message": message });
    if let Some(d) = data {
        error["data"] = d;
    }
    json!({
        "content": [
            { "type": "text", "text": format!("error [{code}]: {message}") }
        ],
        "isError": true,
        "structuredContent": { "error": error }
    })
}
