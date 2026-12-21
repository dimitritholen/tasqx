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
    pub(super) fn import_token_measurements(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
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
        if let Some(measurements) = import_field("task", id, "tokens", opt_array(tv, "tokens"))? {
            for m in measurements {
                import_keys(&format!("task {id}, "), "tokens[]", m, IMPORT_TOKEN_KEYS)?;
                let mid = import_field("task", id, "tokens[].id", opt_str_nonempty(m, "id"))?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                let tool = import_field("task", id, "tokens[].tool", req_str(m, "tool"))?;
                let source = import_field("task", id, "tokens[].source", req_str(m, "source"))?;
                import_field(
                    "task",
                    id,
                    "tokens[].source",
                    crate::tokens::require_source(&source),
                )?;
                let confidence =
                    import_field("task", id, "tokens[].confidence", req_str(m, "confidence"))?;
                import_field(
                    "task",
                    id,
                    "tokens[].confidence",
                    crate::tokens::require_confidence(&confidence),
                )?;
                let model =
                    import_field("task", id, "tokens[].model", opt_str_nonempty(m, "model"))?;
                let count = |key: &str| -> Result<i64, ApiError> {
                    Ok(import_field(
                        "task",
                        id,
                        &format!("tokens[].{key}"),
                        super::tokens::opt_token_count(m, key),
                    )?
                    .unwrap_or(0))
                };
                let mcreated = import_field(
                    "task",
                    id,
                    "tokens[].created",
                    opt_str_nonempty(m, "created"),
                )?
                .unwrap_or_else(now);
                // Plain INSERT, unlike the annotations upsert above: this
                // task's rows were just deleted, so a surviving row with
                // the same id means the payload reuses one measurement id
                // across tasks (or steals it from a task outside the
                // payload). An upsert would silently move the row to the
                // last claimant and the earlier task's spend would vanish
                // — refuse and name the id instead. No FTS index hangs off
                // token_usage, so the annotations' trigger reasoning does
                // not apply here.
                //
                // D185: on a merge nothing was deleted, so a row this very
                // task already holds under that id is the SAME measurement
                // arriving a second time, not a stolen one — the idempotent
                // answer is to leave it alone, ONCE. A second copy inside the
                // same payload (task #802) is not a re-import: it is one
                // measurement id standing for two rows of spend, and taking
                // the first silently drops the second.
                let repeat = !seen.insert(mid.clone());
                let holder: Option<String> = tx
                    .query_row(
                        "SELECT task_id FROM token_usage WHERE id = ?1",
                        params![mid],
                        |r| r.get(0),
                    )
                    .optional()?;
                if merge && !repeat && holder.as_deref() == Some(id) {
                    continue;
                }
                import_field(
                    "task",
                    id,
                    "tokens[].id",
                    if repeat || holder.is_some() {
                        Err(ApiError::bad_request(format!(
                            "measurement id {mid:?} appears more than once in the \
                             import (or belongs to a task outside it) — every \
                             tokens[].id must be unique"
                        )))
                    } else {
                        Ok(())
                    },
                )?;
                tx.execute(
                    "INSERT INTO token_usage (id, task_id, tool, source, model, \
                     input_tokens, output_tokens, cache_read_tokens, \
                     cache_creation_tokens, confidence, created, total_tokens) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                    params![
                        mid,
                        id,
                        tool,
                        source,
                        model,
                        count("input_tokens")?,
                        count("output_tokens")?,
                        count("cache_read_tokens")?,
                        count("cache_creation_tokens")?,
                        confidence,
                        mcreated,
                        count("total_tokens")?
                    ],
                )?;
            }
        }
        Ok(())
    }
}
