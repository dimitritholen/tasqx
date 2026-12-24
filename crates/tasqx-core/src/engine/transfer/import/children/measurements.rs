//! A task's token measurements.

use super::*;

impl Engine {
    /// Replace one task's token measurements, wholesale like tags and
    /// annotations: the payload's task object is authoritative about its own
    /// child rows. Each row passes the same closed-vocabulary gates
    /// `token.add` enforces, with `import_field` naming the task — carrying
    /// an unknown source/confidence verbatim would let one bad payload
    /// re-export the corruption to every downstream store (D16).
    ///
    /// `merge` (D185) unions the ledger rather than replacing it, for the
    /// reason annotations and checks are unioned: a measurement recorded on
    /// the destination since the export is spend that really happened, and a
    /// wholesale replace would subtract it from every budget reading.
    ///
    /// A count that the logs say was corrected or removed is not taken over
    /// (D375); `corrections` is empty on a restore.
    pub(super) fn import_token_measurements(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
        corrections: &tokens::Corrections,
    ) -> Result<(), ApiError> {
        if !merge {
            tx.execute("DELETE FROM token_usage WHERE task_id = ?1", params![id])?;
        }
        // Measurement ids this task's own payload has already carried (task
        // #802). A merge skips an id the task already holds, and the skip
        // cannot tell a re-import from a payload that lists one id TWICE —
        // the store's row is there either way — so the payload's own repeats
        // are counted here instead of read off the table.
        let mut seen: HashSet<String> = HashSet::new();
        let listed = import_field("task", id, "tokens", opt_array(tv, "tokens"))?;
        for m in listed.into_iter().flatten() {
            let (mid, created, usage) = parse_measurement(id, m)?;
            let repeat = !seen.insert(mid.clone());
            if !repeat && corrections.took(&mid, id) {
                continue;
            }
            if is_new_measurement(tx, id, &mid, merge, repeat)? {
                tokens::insert_measurement(tx, id, (&mid, &created), &usage)?;
            }
        }
        Ok(())
    }
}

/// One `tokens[]` row of task `id`: its id, its `created` and its counts.
fn parse_measurement(
    id: &str,
    m: &Value,
) -> Result<(String, String, tokens::NewTokenUsage), ApiError> {
    import_keys(&format!("task {id}, "), "tokens[]", m, IMPORT_TOKEN_KEYS)?;
    let mid = import_field("task", id, "tokens[].id", opt_str_nonempty(m, "id"))?
        .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
    let tool = import_field("task", id, "tokens[].tool", req_str(m, "tool"))?;
    let source = import_field("task", id, "tokens[].source", req_str(m, "source"))?;
    let known = crate::tokens::require_source(&source);
    import_field("task", id, "tokens[].source", known)?;
    let confidence = import_field("task", id, "tokens[].confidence", req_str(m, "confidence"))?;
    let known = crate::tokens::require_confidence(&confidence);
    import_field("task", id, "tokens[].confidence", known)?;
    let model = import_field("task", id, "tokens[].model", opt_str_nonempty(m, "model"))?;
    let count = |key: &str| -> Result<i64, ApiError> {
        let field = format!("tokens[].{key}");
        let n = import_field("task", id, &field, tokens::opt_token_count(m, key))?;
        Ok(n.unwrap_or(0))
    };
    let created = opt_str_nonempty(m, "created");
    let created = import_field("task", id, "tokens[].created", created)?.unwrap_or_else(now);
    let usage = tokens::NewTokenUsage {
        tool,
        source,
        model,
        input_tokens: count("input_tokens")?,
        output_tokens: count("output_tokens")?,
        cache_read_tokens: count("cache_read_tokens")?,
        cache_creation_tokens: count("cache_creation_tokens")?,
        total_tokens: count("total_tokens")?,
        confidence,
        extra: None,
    };
    Ok((mid, created, usage))
}

/// Whether measurement `mid` still has to be written on task `id`; an id that
/// stands for two measurements is refused.
///
/// The insert is a plain one, unlike the annotations upsert: this
/// task's rows were just deleted, so a surviving row with
/// the same id means the payload reuses one measurement id
/// across tasks (or steals it from a task outside the
/// payload). An upsert would silently move the row to the
/// last claimant and the earlier task's spend would vanish
/// — refuse and name the id instead. No FTS index hangs off
/// token_usage, so the annotations' trigger reasoning does
/// not apply here.
///
/// D185: on a merge nothing was deleted, so a row this very
/// task already holds under that id is the SAME measurement
/// arriving a second time, not a stolen one — the idempotent
/// answer is to leave it alone, ONCE. A second copy inside the
/// same payload (task #802) is not a re-import: it is one
/// measurement id standing for two rows of spend, and taking
/// the first silently drops the second.
fn is_new_measurement(
    tx: &rusqlite::Transaction,
    id: &str,
    mid: &str,
    merge: bool,
    repeat: bool,
) -> Result<bool, ApiError> {
    let holder: Option<String> = tx
        .query_row(
            "SELECT task_id FROM token_usage WHERE id = ?1",
            params![mid],
            |r| r.get(0),
        )
        .optional()?;
    if merge && !repeat && holder.as_deref() == Some(id) {
        return Ok(false);
    }
    if !repeat && holder.is_none() {
        return Ok(true);
    }
    let twice = Err(ApiError::bad_request(format!(
        "measurement id {mid:?} appears more than once in the \
         import (or belongs to a task outside it) — every \
         tokens[].id must be unique"
    )));
    import_field("task", id, "tokens[].id", twice)
}
