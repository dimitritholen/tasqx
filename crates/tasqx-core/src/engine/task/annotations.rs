//! The notes a detail read returns.

use super::*;

/// A task's live notes, newest first, paged (`Engine::annotations_page`).
pub(super) const ANNOTATIONS_PAGE_SQL: &str = "SELECT id, body, created FROM annotations \
     WHERE task_id = ?1 AND removed IS NULL ORDER BY id DESC LIMIT ?2 OFFSET ?3";

/// D148: write one annotation row's `body`, cut to `cap` BYTES and marked when
/// it did not fit. `None` is no cap.
///
/// It takes the body rather than reading it back off the row for a mechanical
/// reason worth knowing: `util`'s source scan bans `.get("…").and_then(as_…)`
/// anywhere under `engine/`, because that shape cannot tell an absent param
/// from a wrong-typed one. This is a row this function is BUILDING and not a
/// param at all, but a source scan cannot see the difference — and a guard with
/// a per-site exception is a guard nobody trusts. Passing the value in is also
/// simply the honest signature.
///
/// A row that already fits is left exactly as it was — same `body`, and neither
/// new key — so the frozen v1 answer is unchanged for every ordinary note and a
/// reader asks "was this cut?" by presence rather than by comparing a boolean
/// on every row of every response.
///
/// **The cut walks back to a `char` boundary.** `&body[..cap]` panics inside a
/// codepoint, and the bodies this project stores are prose full of em dashes
/// and accents, so an arbitrary byte cap lands mid-character routinely: the
/// naive version turns a READ of a perfectly good task into a 500. Walking down
/// takes at most three steps (UTF-8 is at most four bytes per character) and
/// yields the LONGEST prefix that is both within the cap and valid UTF-8 — a
/// cap of 0, or one shorter than the first character, yields an empty body,
/// which is the degenerate end of the same rule rather than a special case.
///
/// `body_bytes` is the ORIGINAL length, because it is the one fact the reader
/// cannot recover from what arrived, and the renderer needs it to name the
/// exact call that reads the note whole.
pub(in crate::engine) fn put_body(row: &mut Map<String, Value>, body: String, cap: Option<u64>) {
    let original = body.len();
    let cap = match cap {
        Some(c) => usize::try_from(c).unwrap_or(usize::MAX),
        None => usize::MAX,
    };
    if original <= cap {
        row.insert("body".to_string(), json!(body));
        return;
    }
    let mut end = cap;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    row.insert("body".to_string(), json!(&body[..end]));
    row.insert("body_bytes".to_string(), json!(original));
    row.insert("body_truncated".to_string(), json!(true));
}

impl Engine {
    /// Annotations of a task as `[{id, body, created}]`, oldest first.
    /// One page of a task's annotations, newest end first, plus how many there
    /// are in total.
    ///
    /// `limit` is `None` for "all of them" — the JSON API answered `task.get`
    /// whole from v1 onwards and may not start dropping rows on its own. The
    /// window is taken from the RECENT end and the page is then reversed back
    /// into chronological order, because the page is read as a history while
    /// the interesting end of a long one is the near end.
    ///
    /// **The ordering is `id` and only `id` (D142).** `created` is TEXT written
    /// by [`crate::datetime::now`], whose fractional second is variable-length, and
    /// under BINARY collation an older stamp can sort above a newer one — the
    /// defect [`crate::storage::event_id_floor`] documents at length for
    /// `events.ts`. Sorting on it paged a newer annotation out and an older one
    /// into its place. `id` is UUIDv7, minted in creation order, unique, and
    /// already the PRIMARY KEY, so one column settles both the order and the
    /// tie that `created` could never settle on its own.
    ///
    /// `max_body` is D148's per-row cap in BYTES: a body over it is replaced by
    /// its longest prefix that fits and still ends on a `char` boundary, and the
    /// row gains `body_bytes` (the ORIGINAL length) and `body_truncated: true`.
    /// `None` is no cap and no new keys, so the answer a caller who passed
    /// nothing has read since v1 is byte-identical.
    pub(super) fn annotations_page(
        &self,
        task_id: &str,
        limit: Option<u64>,
        offset: u64,
        max_body: Option<u64>,
    ) -> Result<(Vec<Value>, u64), ApiError> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM annotations WHERE task_id = ?1 AND removed IS NULL",
            params![task_id],
            |r| r.get(0),
        )?;
        let total = total.max(0) as u64;
        // SQLite reads a negative LIMIT as "no limit", which is how "all of
        // them" and "the newest N" stay one query rather than two that could
        // disagree about the ordering.
        let sql_limit = match limit {
            Some(n) => i64::try_from(n).unwrap_or(i64::MAX),
            None => -1,
        };
        let sql_offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(ANNOTATIONS_PAGE_SQL)?;
        let rows = stmt.query_map(params![task_id, sql_limit, sql_offset], |r| {
            annotation_row(r, max_body)
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        v.reverse();
        Ok((v, total))
    }

    /// One live annotation of this task in `annotations_page`'s row shape:
    /// the one named `id`, or the first under `order`.
    pub(super) fn one_annotation(
        &self,
        task_id: &str,
        id: Option<&String>,
        order: &str,
        max_body: Option<u64>,
    ) -> Result<Option<Value>, ApiError> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT id, body, created FROM annotations WHERE task_id = ?1 \
                     AND removed IS NULL AND (?2 IS NULL OR id = ?2) {order} LIMIT 1"
                ),
                params![task_id, id],
                |r| annotation_row(r, max_body),
            )
            .optional()?)
    }

    /// The tombstones `annotation.remove` left on this task: `{id, removed}`
    /// per scrubbed row, oldest first, and never the text — D113's whole point
    /// is that the text is gone from storage, not merely hidden.
    ///
    /// Its own array rather than rows inside `annotations` (D148).
    /// `annotations`, `annotations_total` and `annotations_next_offset` are the
    /// page arithmetic every client already reads, and a tombstone folded into
    /// them would change what "the third annotation" means on every task that
    /// ever had one removed. Beside them it is additive: a client that never
    /// looks is unaffected.
    pub(super) fn removed_annotations(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, removed FROM annotations WHERE task_id = ?1 AND removed IS NOT NULL \
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "removed": r.get::<_, String>(1)?,
            }))
        })?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }
}

/// One `SELECT id, body, created FROM annotations` row as the ANNOTATION
/// object `task.get` returns, body capped per D148.
fn annotation_row(r: &rusqlite::Row, max_body: Option<u64>) -> rusqlite::Result<Value> {
    let mut row = Map::new();
    row.insert("id".to_string(), json!(r.get::<_, String>(0)?));
    put_body(&mut row, r.get::<_, String>(1)?, max_body);
    row.insert("created".to_string(), json!(r.get::<_, String>(2)?));
    Ok(Value::Object(row))
}
