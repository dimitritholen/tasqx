//! The rows that hang off one task: tags here, the larger tables below.

mod annotations;
mod checks;
mod measurements;

use super::*;

impl Engine {
    /// How many child rows one task holds across the four tables `merge`
    /// unions (D185).
    ///
    /// It exists because an `ON CONFLICT DO UPDATE` reports a row affected
    /// even when it rewrote the same bytes, so the statement's own count
    /// cannot answer "did this merge bring anything in" — and that question
    /// decides whether `rev` moves. Counting rows can only say "more than
    /// before", so the two changes it cannot see are reported separately: the
    /// scalars moving (`take_payload`), and a check both stores hold taking
    /// the payload's state on its own `modified` (`import_checks`' return).
    pub(super) fn child_row_count(tx: &rusqlite::Transaction, id: &str) -> Result<i64, ApiError> {
        Ok(tx.query_row(
            "SELECT (SELECT COUNT(*) FROM annotations WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM checks WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM task_tags WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM token_usage WHERE task_id = ?1)",
            params![id],
            |r| r.get(0),
        )?)
    }

    /// Replace tags — or union them, on a merge: a tag set is D3's
    /// "already commutes" case, so both sides' labels stand.
    fn import_tags(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merging: bool,
        removed: &dyn Fn(String) -> bool,
    ) -> Result<(), ApiError> {
        if !merging {
            tx.execute("DELETE FROM task_tags WHERE task_id = ?1", params![id])?;
        }
        for tg in import_field(
            "task",
            id,
            "tags",
            opt_str_array(tv, "tags").and_then(normalize_tags),
        )? {
            if !removed(merge_removals::tag_key(&tg)) {
                ensure_tag_link(tx, id, &tg)?;
            }
        }
        Ok(())
    }
}

impl ImportState {
    pub(super) fn import_task_children(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merging: bool,
        take_payload: bool,
        now_ts: Timestamp,
    ) -> Result<(bool, bool, bool), ApiError> {
        // D197: the child rows whose removal is the latest word on them
        // in the union of both logs — the events pass already wrote
        // the payload's half into this store's.
        let removals = match merging {
            true => Some(merge_removals::task_ledger(&Engine::stored_task_events(
                tx,
                id,
                &HashSet::new(),
            )?)),
            false => None,
        };
        let removed = |key: String| {
            removals
                .as_ref()
                .is_some_and(|l| l.removal(&[key]).is_some())
        };

        Engine::import_tags(tx, id, tv, merging, &removed)?;
        Engine::import_annotations(tx, id, tv, merging, take_payload, &removed)?;
        let checks_updated = Engine::import_checks(tx, id, tv, merging, now_ts, &removed)?;
        let refs_updated = super::git::import_refs(tx, id, tv, merging, now_ts)?;
        // D375: what the two logs say of the corrected counts, on a merge.
        let corrections = match merging {
            true => tokens::Corrections::read(tx, id)?,
            false => tokens::Corrections::default(),
        };
        Engine::import_token_measurements(tx, id, tv, merging, &corrections)?;
        let counts_corrected = corrections.apply(tx, id)?;

        // Edges are deferred to pass 2: a payload may list a target *after*
        // its dependent, and the FOREIGN KEY would reject it here. A merge
        // keeps the destination's own edges and lets the payload's join
        // them, the way its tags do — pass 2's `INSERT OR IGNORE` already
        // makes the union idempotent, and the cycle and self-dependency
        // guards there run on the union rather than on the payload alone.
        if !merging {
            tx.execute("DELETE FROM dependencies WHERE task_id = ?1", params![id])?;
        }
        let mut depends_on =
            import_field("task", id, "depends_on", opt_str_array(tv, "depends_on"))?;
        depends_on.retain(|d| !removed(merge_removals::dependency_key(d)));
        self.edges.push((id.to_string(), depends_on));
        let removals_applied = match &removals {
            Some(ledger) => {
                Engine::apply_task_removals(tx, id, ledger, &mut self.gone)?
                    | Engine::write_edited_notes(tx, id, ledger)?
            }
            None => false,
        };
        let removed_or_corrected = removals_applied || counts_corrected;
        Ok((checks_updated, refs_updated, removed_or_corrected))
    }
}
