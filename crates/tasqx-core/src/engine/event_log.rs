//! `event.list`: the audit log, newest first.

use super::*;

impl Engine {
    /// `event.list` — the audit log, newest first. Params: `limit` (default 50),
    /// at most one scope — either `ref` (one task) or `entity` (a whole
    /// [`Entity`] class) — an optional `from` lower bound (D59), `ops`,
    /// the operations to keep, and `id`, the one event to find (D366).
    /// `statuses` adds what each event left its task as.
    ///
    /// `entity` is validated against the closed vocabulary rather than passed
    /// into the `WHERE` clause; the comment below records why an empty list was
    /// the wrong answer to a typo.
    ///
    /// `from` takes the same date grammar every other caller-picked bound takes
    /// (D33 — `due.before:` and friends), so `-30d`, `yesterday` and
    /// `2026-07-20` all work. It is a **lower bound, not an exact filter**: it
    /// is applied against the time-ordered `id`, and promises no events older
    /// than roughly that instant. [`storage::event_id_floor`] carries the whole
    /// argument for why the `ts` column cannot serve this and why the bound
    /// leans a second the over-inclusive way.
    pub fn event_list(&self, p: &Value) -> Result<Value, ApiError> {
        // Checked, not `as i64`: a value above i64::MAX wrapped negative, and
        // SQLite reads a negative LIMIT as UNLIMITED — the exact opposite of
        // the bound the caller asked for, handed back at `ok: true`. Same
        // wording as `memory.search` (engine/memory/search_params.rs), which already gated
        // this; the two page-size parameters must not disagree.
        let limit = i64::try_from(opt_u64(p, "limit")?.unwrap_or(50)).map_err(|_| {
            ApiError::bad_request(format!(
                "`limit` must be at most {}, or omitted for the default",
                i64::MAX
            ))
        })?;

        // Every bound value in one list, and every placeholder index derived
        // from its position in that list.
        //
        // This replaces a hand-written `?1`/`?2` pair whose own comment said it
        // was readable because there were exactly two arms. `from` combines
        // independently with both scopes, so two arms became four, and a
        // hand-indexed placeholder across four arms is how the scope filter ends
        // up handed the limit and LIMIT handed an entity name — the failure
        // `event_list_applies_the_limit_in_every_scoping_arm` already exists to
        // catch once. Deriving the index removes the chance rather than testing
        // for it.
        let mut preds: Vec<String> = Vec::new();
        let mut binds: Vec<SqlValue> = Vec::new();

        // `order: "append"` (D256): the store's append order, `rowid`, which
        // an imported or synced event cannot sort out of place the way it can
        // the time-ordered id. `from` is an id range, so the two do not mix.
        let append = match opt_str(p, "order")?.as_deref() {
            None => false,
            Some("append") => true,
            Some(other) => {
                return Err(ApiError::bad_request(format!(
                    "unknown `order` {other:?} (expected \"append\", or omit it for id order)"
                )))
            }
        };
        if append && p.get("from").is_some() {
            return Err(ApiError::bad_request(
                "`order: \"append\"` and `from` cannot be combined: `from` bounds the id \
                 range, which append order does not follow",
            ));
        }

        // Optional scoping: `ref` (a task) or `entity` (a type name).
        self.scope_predicate(p, &mut preds, &mut binds)?;
        ops_predicate(p, &mut preds, &mut binds)?;

        // `from`, filtered on the time-ordered `id` rather than on `ts` — see
        // `storage::event_id_floor` for why the obvious column is the wrong one.
        //
        // Read as literally `opt_when(p, "from", ...)`: the D33 drift guard in
        // `dispatch/tests.rs` finds the keys an engine method reads by scanning this
        // source for `(p,"` and `p.get("`, so spelling it any other way makes
        // the key invisible to the guard and reddens it blaming PARAMS.
        if let Some(when) = opt_when(p, "from", crate::clock::now())? {
            // `parse_when` returns the canonical RFC3339 form, so this cannot
            // fail — but an `unwrap` here would turn a future grammar change
            // into a panic in a read path, and the store is the wrong place to
            // learn that.
            let ts = parse_ts(&when).ok_or_else(|| {
                ApiError::bad_request(format!("`from` resolved to an unreadable instant {when:?}"))
            })?;
            preds.push(format!("id >= ?{}", binds.len() + 1));
            binds.push(SqlValue::Text(storage::event_id_floor(ts)));
        }

        let where_sql = if preds.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", preds.join(" AND "))
        };
        // The limit is BOUND, not interpolated, and takes the index after every
        // predicate's — the one placeholder whose position is not fixed.
        let limit_ph = format!("?{}", binds.len() + 1);
        binds.push(SqlValue::Integer(limit));
        // `ORDER BY id DESC` is newest-first for every event this engine minted,
        // because `id` is UUIDv7 and time-ordered. That is a fact about the
        // WRITER, not a guarantee about the table: `store.import` replays an
        // event under the id its document carried, so an imported row can sort
        // anywhere at all, and one above `f` sorts above everything (D129, #422).
        //
        // Kept by id deliberately. This is a publishing surface — an audit trail
        // read newest-first, which survives a foreign row landing out of place —
        // and its `from` bound is an id RANGE, which D59 ruled after `ts` proved
        // uncomparable in this store. Reordering here means replacing that bound
        // too, and that is D59's ruling to reopen rather than this comment's.
        // `event.revert` makes the opposite trade for the opposite reason: it
        // MUTATES on the row it picks, so one wrong answer changes the store,
        // and it orders by `rowid`, the store's own append order — see
        // `engine/undo.rs`, whose header sets the two side by side.
        let order_by = if append { "rowid" } else { "id" };
        let sql = format!(
            "SELECT id, entity, entity_id, op, payload, ts, actor FROM events \
             {where_sql} ORDER BY {order_by} DESC LIMIT {limit_ph}"
        );
        let statuses = opt_bool(p, "statuses")?.unwrap_or(false);
        let mut stmt = self.conn.prepare(&sql)?;
        let mut out = Vec::new();
        let rows = stmt.query_map(rusqlite::params_from_iter(binds), event_row)?;
        for r in rows {
            let mut ev = r?;
            if statuses {
                add_statuses(&mut ev);
            }
            out.push(ev);
        }
        // Same move for the list itself: every event in the window, copied.
        let mut answer = json!({ "count": out.len() });
        answer["events"] = Value::Array(out);
        Ok(answer)
    }

    /// The `ref` or `entity` scope, when one is named.
    fn scope_predicate(
        &self,
        p: &Value,
        preds: &mut Vec<String>,
        binds: &mut Vec<SqlValue>,
    ) -> Result<(), ApiError> {
        if let Some(r) = p.get("ref") {
            let task = self.resolve_ref_value(r)?;
            preds.push(format!("entity_id = ?{}", binds.len() + 1));
            binds.push(SqlValue::Text(task.id));
        } else if let Some(entity) = opt_str(p, "entity")? {
            preds.push(format!("entity = ?{}", binds.len() + 1));
            binds.push(SqlValue::Text(known_entity(&entity)?.to_string()));
        }
        // D366: narrows whichever scope there is, down to one row or none.
        if let Some(id) = opt_str(p, "id")? {
            preds.push(format!("id = ?{}", binds.len() + 1));
            binds.push(SqlValue::Text(id));
        }
        Ok(())
    }
}

/// One row of the log, in the shape the export writes it too.
fn event_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let payload: Option<String> = r.get(4)?;
    let parsed = payload
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or(Value::Null);
    // Moved into the row rather than written into `json!`, which
    // serialises the parsed payload a second time (D275).
    let mut ev = json!({
        "id": r.get::<_, String>(0)?,
        "entity": r.get::<_, String>(1)?,
        "entity_id": r.get::<_, String>(2)?,
        "op": r.get::<_, String>(3)?,
        "ts": r.get::<_, String>(5)?,
        "actor": r.get::<_, Option<String>>(6)?,
    });
    ev["payload"] = parsed;
    Ok(ev)
}

/// `statuses` (D369): what a task's event found it as and left it as. Neither
/// is there on an event that changed no status, or on one of another entity.
fn add_statuses(ev: &mut Value) {
    let Some(op) = ev["op"].as_str().filter(|_| ev["entity"] == "task") else {
        return;
    };
    let before = replay::status_before(op, &ev["payload"]).map(Value::from);
    let after = replay::status_after(op, &ev["payload"]).map(Value::from);
    for (key, status) in [("status_before", before), ("status_after", after)] {
        if let Some(status) = status {
            ev[key] = status;
        }
    }
}

/// `entity` as the log spells it.
///
/// `entity` is a CLOSED, compile-time vocabulary — the writers can
/// only ever spell `Entity::ALL` — so a value outside it is a caller
/// error, not a query that legitimately found nothing. Passed raw
/// into `WHERE entity = ?1`, `entity: "tsak"` was `{count: 0}` at
/// `ok: true`, and an empty audit log reads as an answer.
///
/// `ref` stays a lookup rather than a vocabulary check because
/// a task id is an OPEN runtime set — and `resolve_ref_value` already
/// returns `not_found` for one that names nothing.
fn known_entity(entity: &str) -> Result<&'static str, ApiError> {
    Entity::parse(entity).map(Entity::as_str).ok_or_else(|| {
        ApiError::bad_request(format!(
            "unknown entity {entity:?} (expected one of: {})",
            Entity::accepted()
        ))
    })
}

/// `ops` (#170): only these operations, so a reader that wants closes and
/// reopens is not handed a page that tags and notes filled. An empty list
/// would match nothing, which is a mistake rather than a question.
fn ops_predicate(
    p: &Value,
    preds: &mut Vec<String>,
    binds: &mut Vec<SqlValue>,
) -> Result<(), ApiError> {
    if opt_array(p, "ops")?.is_none() {
        return Ok(());
    }
    let ops = opt_str_array(p, "ops")?;
    if ops.is_empty() {
        return Err(ApiError::bad_request(
            "`ops` is empty, so it would match no event; name at least one operation or omit it",
        ));
    }
    let first = binds.len() + 1;
    let marks: Vec<String> = (first..first + ops.len())
        .map(|i| format!("?{i}"))
        .collect();
    preds.push(format!("op IN ({})", marks.join(", ")));
    binds.extend(ops.into_iter().map(SqlValue::Text));
    Ok(())
}
