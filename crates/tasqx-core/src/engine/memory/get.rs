//! `memory.get`: one doc, whole or a slice of its body.

use super::search_params::refs_root;
use super::*;

/// #229 item 4: validate a memory `id`'s SHAPE before the store is ever
/// asked about it — mirroring `resolve_ref_value_on`'s `bad_request` for a
/// task ref that cannot possibly be a short_id or a UUID. Every memory id
/// this engine ever mints is a UUID (`memory_add`'s `clock::uuid_v7()`), so a
/// string that fails to parse as one is a malformed request, not a store
/// miss — the two must not share one exit code (DESIGN.md's `2`
/// bad_request vs `4` not_found contract exists so a script can branch
/// without parsing JSON).
pub(super) fn require_uuid_shape(id: &str) -> Result<(), ApiError> {
    if Uuid::parse_str(id).is_ok() {
        return Ok(());
    }
    Err(ApiError::bad_request(format!(
        "memory id is not a UUID: {id} — expected a UUID like the one memory.add returns"
    )))
}

impl Engine {
    /// `memory.get` — read one knowledge document whole, by the `id`
    /// `memory.search` printed.
    ///
    /// The subsystem could store prose and could not hand it back. A search hit
    /// carries a `snippet()` excerpt — measured at 60 to 88 characters on real
    /// documents — plus an id that no verb accepted, so a doc written over MCP
    /// in the morning was, by the afternoon, findable and unreadable. Its
    /// author had no route to it at all; a reader on the same machine had
    /// `store.export`, which dumps every task, project and document in the
    /// store to recover one of them, and which `UNEXPOSED_METHODS` withholds
    /// from MCP for exactly that size. That table also already concedes the
    /// client is elsewhere — it withholds `memory.import` because "the
    /// filesystem the CLI reads is not the one an MCP client is on".
    ///
    /// This is D64's asymmetry one noun over. That entry fixed writing without
    /// retracting; writing without reading was the other half, and a retrieval
    /// surface whose whole value is that what it returns can be trusted is
    /// worth nothing if what it returns is 8% of the document.
    ///
    /// **Docs only.** An annotation id is refused with the route that does
    /// work rather than served here: annotations already have a read path
    /// (`memory.search` names their task as `task:#<short_id>`, and `task.get`
    /// returns the bodies), and a second spelling of a reachable behaviour is
    /// the drift D30 warns about. The refusal names `task.get`, because an id
    /// that is real and rejected with a bare "not found" is the worst of both.
    ///
    /// `max_body_bytes` and `body_offset` slice the body (D305); with neither
    /// the doc is answered whole, the shape this method has always had. See
    /// `slice_doc_body`.
    pub fn memory_get(&self, p: &Value) -> Result<Value, ApiError> {
        let id = req_str(p, "id")?;
        require_uuid_shape(&id)?;
        // D235: a bad `workdir` is the request's fault, refused before the
        // store is asked (bad_request before not_found).
        let root = refs_root(p)?;
        let cap = opt_u64(p, "max_body_bytes")?;
        let offset = opt_u64(p, "body_offset")?;
        let found = self
            .conn
            .query_row(
                "SELECT id, source, title, body, created, modified, project, rev, standing, \
                 origin_path, origin_mtime, origin_size \
                 FROM docs WHERE id = ?1",
                params![id],
                |r| {
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "source": r.get::<_, Option<String>>(1)?,
                        "title": r.get::<_, String>(2)?,
                        "body": r.get::<_, String>(3)?,
                        "created": r.get::<_, String>(4)?,
                        "modified": r.get::<_, String>(5)?,
                        "project": r.get::<_, Option<String>>(6)?,
                        "_rev": r.get::<_, i64>(7)?,
                        // #101: read as an integer, because SQLite has no
                        // boolean type of its own.
                        "standing": r.get::<_, i64>(8)? != 0,
                        // #788/D180: null on every doc nobody imported from a
                        // file — stated, not omitted, so a client can tell
                        // "no origin" from "this build does not know".
                        "origin_path": r.get::<_, Option<String>>(9)?,
                        "origin_mtime": r.get::<_, Option<i64>>(10)?,
                        "origin_size": r.get::<_, Option<i64>>(11)?,
                    }))
                },
            )
            .optional()?;
        if let Some(mut doc) = found {
            // D235: the cited code gone from the caller's checkout, checked
            // only when the caller names it; null otherwise.
            doc["stale_refs"] = match root {
                Some(root) => json!(
                    crate::memory_doc::verify_refs(
                        doc["source"].as_str(),
                        doc["body"].as_str().unwrap_or_default(),
                        doc["project"].as_str(),
                        root.as_ref(),
                    )
                    .stale_refs
                ),
                None => Value::Null,
            };
            // After the refs check, which reads the whole body.
            if cap.is_some() || offset.is_some() {
                slice_doc_body(&mut doc, offset, cap);
            }
            return Ok(doc);
        }
        // The id might be a real annotation, which `memory.search` returns
        // alongside docs and which this method deliberately does not serve.
        let annotation_task: Option<i64> = self
            .conn
            .query_row(
                "SELECT t.short_id FROM annotations a JOIN tasks t ON t.id = a.task_id \
                 WHERE a.id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Err(match annotation_task {
            Some(short_id) => ApiError::not_found(
                format!(
                    "{id} is an annotation on task #{short_id}, not a memory doc — \
                     read it with task.get on #{short_id}"
                ),
                Some(json!({ "id": id, "task": short_id })),
            ),
            None => ApiError::not_found(format!("no memory doc with id {id}"), None),
        })
    }
}

/// `memory.get`'s slice of a doc body (D305): from `offset` (stepped back to
/// a character boundary, and echoed as `body_offset` when given), at most
/// `cap` bytes (cut back to one), and never less than one character.
///
/// D148's marker, one read over, plus the one fact a DOC needs that a note
/// does not: a note cut at 16 KB is read whole by raising the cap, a 1 MB doc
/// raised to its size is the response nobody can carry. So a cut tail names
/// `next_body_offset`, the call that reads on, and `body_bytes` is the whole
/// body's length on any read that is not the whole body.
fn slice_doc_body(doc: &mut Value, offset: Option<u64>, cap: Option<u64>) {
    let Some(obj) = doc.as_object_mut() else {
        return;
    };
    let Some(Value::String(body)) = obj.remove("body") else {
        return;
    };
    let total = body.len();
    let mut start = offset.map_or(0, |o| usize::try_from(o).unwrap_or(usize::MAX).min(total));
    while !body.is_char_boundary(start) {
        start -= 1;
    }
    let rest = &body[start..];
    let cap = cap.map_or(usize::MAX, |c| usize::try_from(c).unwrap_or(usize::MAX));
    let mut end = rest.len().min(cap);
    while !rest.is_char_boundary(end) {
        end -= 1;
    }
    // A cap below the next character still takes that character, so a cut
    // always moves `next_body_offset` on and a walk cannot stall (D305).
    if end == 0 {
        end = rest.chars().next().map_or(0, char::len_utf8);
    }
    if offset.is_some() {
        obj.insert("body_offset".to_string(), json!(start));
    }
    obj.insert("body".to_string(), json!(&rest[..end]));
    if end < rest.len() {
        obj.insert("body_truncated".to_string(), json!(true));
        obj.insert("next_body_offset".to_string(), json!(start + end));
    }
    if end < total {
        obj.insert("body_bytes".to_string(), json!(total));
    }
}
