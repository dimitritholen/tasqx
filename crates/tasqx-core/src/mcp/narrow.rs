//! What an answer leaves out unless the caller asked for it: ranks, echoed
//! bodies, null columns and doc previews.

use serde_json::{json, Value};

use super::{prepare::PreparedCall, spec::ToolSpec, McpServer};

impl McpServer<'_> {
    /// The row narrowings this transport applies to an answer it widened or
    /// that the caller opted out of: the annotation body echo, the default
    /// task row's nulls and the browse page's doc rows.
    pub(super) fn narrow_rows(spec: &ToolSpec, prepared: &PreparedCall, result: &mut Value) {
        // The opt-out half of D72/D75's echo: the caller already holds
        // every byte of `body` (it is right there in the request this
        // is a response to), so a caller who says so gets a length
        // rather than the bytes again. The frozen `annotation.add`
        // result itself is untouched by this — `dispatch` still
        // returns the full ANNOTATION shape D56 froze, and a caller of
        // `tasqx api` always gets it whole; only this transport's OWN
        // presentation of it is rewritten, on request.
        if spec.present.body_opt_out && !prepared.include_body {
            if let Some(body_len) = result["annotation"]["body"].as_str().map(str::len) {
                if let Some(obj) = result["annotation"].as_object_mut() {
                    obj.remove("body");
                    obj.insert("body_bytes".to_string(), json!(body_len));
                }
            }
        }
        // The other half of D152's default row: a key the caller
        // never named AND whose value is null says nothing, so it is
        // dropped. Before the budget, not after, so the fit
        // counts the bytes actually sent. Rows under an explicit
        // `fields` are byte-identical to `dispatch`'s own, nulls
        // included — this transport narrows only what it widened.
        if prepared.fields_defaulted_by_us {
            if let Some(rows) = result.get_mut("tasks").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(obj) = row.as_object_mut() {
                        obj.retain(|_, v| !v.is_null());
                    }
                }
            }
        }
        // D154's row narrowing, D152's one relation over and done
        // HERE rather than in the arguments because `memory.list` has
        // no projection param to ask with: the four kept keys are what
        // a browse page is read for — which doc, what it is called,
        // where it came from, how fresh it is — and the five dropped
        // ones are `project`, `created`, `_rev` and the
        // 160-character `body_preview`/`body_truncated` pair that made
        // one call 42.7 KB. Unlike a default `task.list` row, a null
        // is KEPT: these four are the row's identity, and a shape that
        // changes with the data is one a caller has to probe. A doc is
        // read whole with `tasqx_get_memory`, which is what the tool
        // description says to do.
        if spec.present.narrow_docs && !prepared.include_preview {
            if let Some(rows) = result.get_mut("docs").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(obj) = row.as_object_mut() {
                        obj.retain(|k, _| {
                            matches!(k.as_str(), "id" | "title" | "source" | "modified")
                        });
                    }
                }
            }
        }
    }
}

/// Drop the fused `rank` and `score` from every hit in `hits` (D154, D196:
/// `score` is the same number, negated). Anything but an array is left alone.
pub(super) fn strip_rank(hits: Option<&mut Value>) {
    for hit in hits.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(obj) = hit.as_object_mut() {
            obj.remove("rank");
            obj.remove("score");
        }
    }
}
