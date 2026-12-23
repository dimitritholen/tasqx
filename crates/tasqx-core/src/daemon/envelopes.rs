//! The answers the transport writes itself, without the engine.

use serde_json::{json, Map, Value};

/// What a client is told whose request a stopping daemon did not run.
pub(super) const SHUTTING_DOWN: &str = "daemon is shutting down; the request was not applied";

/// A transport-level refusal: the daemon did not run the request at all.
///
/// Deliberately carries no `id`, which is what makes `Conn::request` surface
/// it as `ConnectionRefused` with this message instead of treating it as the
/// answer to whatever it happened to ask. Both refusal paths — the admission cap
/// and shutdown — mean the same thing to a caller ("nothing was applied, retry"),
/// and that is precisely the distinction a bare EOF destroys.
pub(super) fn unavailable_envelope(message: &str) -> Value {
    json!({
        "tasqx": crate::API_VERSION,
        "ok": false,
        "error": { "code": "unavailable", "message": message },
    })
}

/// The transport-level refusal for `tokens.recompute` (D50 Decision 3): the
/// verb parses transcripts, and transcript I/O under the daemon's global
/// engine lock would let one hung `open()` wedge every client — so the daemon
/// never dispatches it. A correlated `bad_request` (unlike
/// [`unavailable_envelope`], the request WAS answered — with the invocation
/// that works) so the CLI surfaces the message verbatim; in-process dispatch
/// is untouched.
///
/// `None` for every other method — including a line that fails to parse,
/// which must keep flowing to `handle_envelope` for its own malformed-request
/// answer.
pub(super) fn recompute_refusal_envelope(line: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("method").and_then(Value::as_str) != Some("tokens.recompute") {
        return None;
    }
    let id = v.get("id").cloned().unwrap_or(Value::Null);
    let mut m = Map::new();
    m.insert("tasqx".into(), json!(crate::API_VERSION));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), json!(false));
    m.insert(
        "error".into(),
        json!({
            "code": "bad_request",
            "message": "tokens.recompute parses transcripts and must run in-process: \
                        stop the daemon and run `tasqx --no-daemon tokens recompute`",
        }),
    );
    Some(Value::Object(m))
}

/// A well-formed `internal` error envelope for a request whose dispatch panicked,
/// correlated to the request `id` when it can be recovered from the raw line.
pub(super) fn internal_error_envelope(line: &str) -> Value {
    let id = serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|v| v.get("id").cloned())
        .unwrap_or(Value::Null);
    let mut m = Map::new();
    m.insert("tasqx".into(), json!(crate::API_VERSION));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), json!(false));
    m.insert(
        "error".into(),
        json!({ "code": "internal", "message": "internal error: request handler panicked" }),
    );
    Value::Object(m)
}
