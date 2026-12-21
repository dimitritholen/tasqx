//! A task's acceptance criteria (D138).

use super::super::ids::child_owner;
use super::*;

impl Engine {
    /// Replace one task's acceptance criteria, wholesale like annotations
    /// (D138): the payload's task object is authoritative about its own child
    /// rows.
    ///
    /// `merge` (D185) unions them instead, like annotations — and a check is
    /// the one child row that resolves a same-id conflict on a stamp of its
    /// OWN. A check carries STATE, so a criterion both stores hold has two
    /// answers, and the one to keep is the later write's: the payload's body,
    /// state, evidence and position land only when the payload check's
    /// `modified` is strictly past the stored one (task #802). A stored
    /// `passed` is not rolled back to `open` by a copy that never saw it pass,
    /// and a criterion edited here is not thrown away because the payload's
    /// TASK happened to be the later write. A check the store does not hold at
    /// all is inserted either way.
    ///
    /// Answers whether a merge updated a check the store already held — the
    /// caller's [`Self::child_row_count`] sees inserts and nothing else, and
    /// that update is a change `rev` has to move for.
    ///
    /// `state` passes the same closed-vocabulary gate `check.set` enforces,
    /// with `import_field` naming the task — carrying an unknown state
    /// verbatim would let one bad payload re-export the corruption to every
    /// downstream store (D16).
    ///
    /// `created`/`modified` pass the same date gate the task's own timestamps
    /// do (`opt_when`, #803): they used to be read raw with `opt_str_nonempty`,
    /// so a malformed `checks[].modified` parsed as `None` and the merge
    /// comparison below (`parse_ts(&modified) <= parse_ts(&held)`) read that as
    /// older than anything, silently skipping the payload's body, state,
    /// evidence and position rather than refusing the document by name.
    ///
    /// `removed` (D197): a check a merge's union log removed is not written.
    pub(super) fn import_checks(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
        now_ts: Timestamp,
        removed: &dyn Fn(String) -> bool,
    ) -> Result<bool, ApiError> {
        if !merge {
            tx.execute("DELETE FROM checks WHERE task_id = ?1", params![id])?;
        }
        let Some(rows) = import_field("task", id, "checks", opt_array(tv, "checks"))? else {
            return Ok(false);
        };
        let sql = "INSERT INTO checks (id, task_id, body, state, evidence, position, created, \
             modified) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET \
             task_id=excluded.task_id, body=excluded.body, state=excluded.state, \
             evidence=excluded.evidence, position=excluded.position, \
             created=excluded.created, modified=excluded.modified";
        let mut updated = false;
        for (n, c) in rows.iter().enumerate() {
            import_keys(&format!("task {id}, "), "checks[]", c, IMPORT_CHECK_KEYS)?;
            let cid = import_field("task", id, "checks[].id", opt_str_nonempty(c, "id"))?
                .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
            let body = import_field("task", id, "checks[].body", req_str(c, "body"))?;
            let state = import_field("task", id, "checks[].state", opt_str_nonempty(c, "state"))?
                .unwrap_or_else(|| CHECK_STATES[0].to_string());
            if !CHECK_STATES.contains(&state.as_str()) {
                return Err(ApiError::bad_request(format!(
                    "task {id}, checks[]: state must be {} (got {state:?})",
                    CHECK_STATES.join("|")
                )));
            }
            let evidence = import_field(
                "task",
                id,
                "checks[].evidence",
                opt_str_nonempty(c, "evidence"),
            )?;
            // Absent falls back to the array's own order, which is what an
            // export emits anyway — a payload hand-written without positions
            // still round-trips in the order it was written.
            let position = import_field("task", id, "checks[].position", opt_i64(c, "position"))?
                .unwrap_or(n as i64);
            let created = import_field(
                "task",
                id,
                "checks[].created",
                opt_when(c, "created", now_ts),
            )?
            .unwrap_or_else(now);
            let modified = import_field(
                "task",
                id,
                "checks[].modified",
                opt_when(c, "modified", now_ts),
            )?
            .unwrap_or_else(|| created.clone());
            // The same last-writer-wins the scalars follow, read off the row
            // itself: a check this task already holds stands unless the
            // payload's copy was written strictly later. A tie keeps the
            // store's, which is what makes merging one document twice a no-op.
            let owner = child_owner(tx, "checks", "checks[].id", "check", id, &cid)?;
            if removed(merge_removals::check_key(&cid)) {
                continue;
            }
            if merge && owner.is_some() {
                let held: String = tx.query_row(
                    "SELECT modified FROM checks WHERE id = ?1",
                    params![cid],
                    |r| r.get(0),
                )?;
                if parse_ts(&modified) <= parse_ts(&held) {
                    continue;
                }
                updated = true;
            }
            tx.execute(
                sql,
                params![cid, id, body, state, evidence, position, created, modified],
            )?;
        }
        Ok(updated)
    }
}
