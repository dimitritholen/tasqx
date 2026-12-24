//! One `token_usage` row: its columns, its checks, and the row in and out.

use rusqlite::Row;

use super::*;

/// An `opt_u64` whose value must also fit the INTEGER column it is stored in.
/// Without the bound, a count above `i64::MAX` would fail at the SQL binding
/// and surface as `internal` — a caller mistake reported as a tasqx bug.
pub(in crate::engine) fn opt_token_count(p: &Value, key: &str) -> Result<Option<i64>, ApiError> {
    match opt_u64(p, key)? {
        None => Ok(None),
        Some(n) => Ok(Some(i64::try_from(n).map_err(|_| {
            ApiError::bad_request(format!(
                "`{key}` must fit a 64-bit signed integer, but {n} was given — send at most {}",
                i64::MAX
            ))
        })?)),
    }
}

/// One validated measurement, ready to insert. The row id and `created`
/// instant are minted at write time, so two callers cannot disagree about
/// either.
pub(in crate::engine) struct NewTokenUsage {
    pub(in crate::engine) tool: String,
    pub(in crate::engine) source: String,
    pub(in crate::engine) model: Option<String>,
    pub(in crate::engine) input_tokens: i64,
    pub(in crate::engine) output_tokens: i64,
    pub(in crate::engine) cache_read_tokens: i64,
    pub(in crate::engine) cache_creation_tokens: i64,
    /// D167: one unsplit count from a reporter that cannot split it. A
    /// measurement carries either this or the four buckets, never both.
    pub(in crate::engine) total_tokens: i64,
    pub(in crate::engine) confidence: String,
    /// Opaque bookkeeping the caller's write door attaches — currently only
    /// `token_add`'s idempotency keys (#221, D375), JSON-encoded so the column
    /// stays free-form for whatever a future write door needs. `None` for
    /// every other writer. Deliberately not part of the canonical measurement
    /// object [`record_token_usage`] returns: the frozen shape (D56) is
    /// closed, and this is transport bookkeeping, not a fact about the spend.
    pub(in crate::engine) extra: Option<String>,
}

/// Insert one measurement row inside `tx` and answer the canonical
/// measurement object — the one shape `task.get`, `store.export`, the
/// snapshot loader and the event payloads all speak.
pub(in crate::engine) fn record_token_usage(
    tx: &Transaction,
    task_id: &str,
    usage: &NewTokenUsage,
) -> Result<Value, ApiError> {
    let id = crate::clock::uuid_v7().to_string();
    let created = now();
    insert_measurement(tx, task_id, (&id, &created), usage)
}

/// Write one row under an `(id, created)` the caller has: a new pair, or the
/// ones a measurement already had elsewhere (an import, an undone correction).
/// Answers the measurement object.
pub(in crate::engine) fn insert_measurement(
    tx: &Transaction,
    task_id: &str,
    (id, created): (&str, &str),
    usage: &NewTokenUsage,
) -> Result<Value, ApiError> {
    // Every write door enforces the closed vocabularies (storage/schema.rs
    // comment); internal callers pass the `crate::tokens` constants, so this
    // only fires on a genuinely out-of-vocabulary value.
    crate::tokens::require_source(&usage.source)?;
    crate::tokens::require_confidence(&usage.confidence)?;
    tx.execute(
        "INSERT INTO token_usage (id, task_id, tool, source, model, input_tokens, \
         output_tokens, cache_read_tokens, cache_creation_tokens, confidence, created, extra, \
         total_tokens) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            id,
            task_id,
            usage.tool,
            usage.source,
            usage.model,
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_tokens,
            usage.cache_creation_tokens,
            usage.confidence,
            created,
            usage.extra,
            usage.total_tokens,
        ],
    )?;
    Ok(json!({
        "id": id,
        "tool": usage.tool,
        "source": usage.source,
        "model": usage.model,
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "cache_read_tokens": usage.cache_read_tokens,
        "cache_creation_tokens": usage.cache_creation_tokens,
        "total_tokens": usage.total_tokens,
        "confidence": usage.confidence,
        "created": created,
    }))
}

/// Write back a measurement the log holds as the object it had, with its own
/// id and `created` (D375). A field that is missing or of the wrong type is a
/// `bad_request`, as the log can come from a document. `extra` is this store's
/// own, so the log does not have it.
pub(in crate::engine) fn restore_measurement(
    tx: &Transaction,
    task_id: &str,
    m: &Value,
    extra: Option<String>,
) -> Result<(), ApiError> {
    let count = |key: &str| Ok::<i64, ApiError>(opt_token_count(m, key)?.unwrap_or(0));
    let usage = NewTokenUsage {
        tool: req_str(m, "tool")?,
        source: req_str(m, "source")?,
        model: opt_str_nonempty(m, "model")?,
        input_tokens: count("input_tokens")?,
        output_tokens: count("output_tokens")?,
        cache_read_tokens: count("cache_read_tokens")?,
        cache_creation_tokens: count("cache_creation_tokens")?,
        total_tokens: count("total_tokens")?,
        confidence: req_str(m, "confidence")?,
        extra,
    };
    let (id, created) = (req_str(m, "id")?, req_str(m, "created")?);
    insert_measurement(tx, task_id, (&id, &created), &usage)?;
    Ok(())
}

/// Map a token_usage row into the canonical measurement object. `base` is the
/// column index the measurement starts at, so the grouped snapshot query
/// (which leads with `task_id`) and the per-task reader share one mapper.
pub(in crate::engine) fn measurement_from_row(row: &Row, base: usize) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(base)?,
        "tool": row.get::<_, String>(base + 1)?,
        "source": row.get::<_, String>(base + 2)?,
        "model": row.get::<_, Option<String>>(base + 3)?,
        "input_tokens": row.get::<_, i64>(base + 4)?,
        "output_tokens": row.get::<_, i64>(base + 5)?,
        "cache_read_tokens": row.get::<_, i64>(base + 6)?,
        "cache_creation_tokens": row.get::<_, i64>(base + 7)?,
        "confidence": row.get::<_, String>(base + 8)?,
        "created": row.get::<_, String>(base + 9)?,
        "total_tokens": row.get::<_, i64>(base + 10)?,
    }))
}

/// The measurement column list every token_usage SELECT shares, kept in step
/// with [`measurement_from_row`] the same way `TASK_COLS` pairs with
/// `map_task_row`.
pub(in crate::engine) const TOKEN_COLS: &str =
    "id, tool, source, model, input_tokens, output_tokens, \
     cache_read_tokens, cache_creation_tokens, confidence, created, total_tokens";

/// D167: a measurement is either one unsplit `total_tokens` or the four
/// buckets. Both at once would be two answers to one question, and nothing in
/// the store could say which a report should believe.
pub(in crate::engine) fn refuse_total_beside_split(
    total: Option<i64>,
    split: [Option<i64>; 4],
) -> Result<(), ApiError> {
    if total.is_some() && split.iter().any(Option::is_some) {
        return Err(ApiError::bad_request(
            "`total_tokens` is the unsplit count for a reporter that cannot split it — send \
             either `total_tokens` alone or the split counts (`input_tokens`, `output_tokens`, \
             `cache_read_tokens`, `cache_creation_tokens`), not both",
        ));
    }
    Ok(())
}

impl Engine {
    /// Measurements of a task as canonical objects, oldest first (the
    /// `annotations_of` shape, for `task.get`).
    ///
    /// Oldest first *by `id`*, which is UUIDv7 and therefore creation order.
    /// Not by `created`: that TEXT column carries a variable-length fractional
    /// second and sorts an older row above a newer one under BINARY collation
    /// (D142, and `storage::event_id_floor` for the whole story).
    pub(in crate::engine) fn tokens_of(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TOKEN_COLS} FROM token_usage WHERE task_id = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![task_id], |r| measurement_from_row(r, 0))?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }
}

#[cfg(test)]
mod tests {

    /// The bound is `i64::MAX`: the largest value passes, one more is a
    /// `bad_request` naming the key and the ceiling, not an `internal` SQL
    /// binding failure.
    #[test]
    fn opt_token_count_accepts_i64_max_and_refuses_one_over() {
        use super::opt_token_count;
        use serde_json::json;
        let at = json!({ "input_tokens": i64::MAX });
        assert_eq!(
            opt_token_count(&at, "input_tokens").unwrap(),
            Some(i64::MAX)
        );
        assert_eq!(opt_token_count(&json!({}), "input_tokens").unwrap(), None);

        let over = json!({ "input_tokens": i64::MAX as u64 + 1 });
        let err = opt_token_count(&over, "input_tokens").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::BadRequest);
        assert_eq!(
            err.message,
            "`input_tokens` must fit a 64-bit signed integer, but 9223372036854775808 was given \
             — send at most 9223372036854775807"
        );
    }
}
