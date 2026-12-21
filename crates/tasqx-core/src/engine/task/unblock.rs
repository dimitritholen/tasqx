//! Which tasks a close releases, and which a reopen holds again.

use super::*;

impl Engine {
    /// Return short_ids of tasks that depend on `done_id` and now have *all*
    /// their dependencies resolved (i.e. closing this one cleared their last
    /// blocker). Both `task.done` and `task.cancel` call this — under D11 a
    /// cancelled blocker counts as resolved — so `done_id` is whichever task
    /// just closed, not necessarily a completed one. An empty result is a real
    /// answer, not a degenerate one: this list is what the CLI prints as "now
    /// actionable" and what an agent reads to decide what to pick up next.
    pub(super) fn compute_unblocked(
        tx: &rusqlite::Transaction,
        done_id: &str,
    ) -> Result<Vec<i64>, ApiError> {
        // Only *open* dependents can "become actionable" — a dependent that is
        // itself already done/cancelled must never be reported as unblocked.
        let dependents: Vec<String> = {
            // Enum-derived, never caller text — see `Status::sql_in_list`.
            let open = Status::sql_in_list(Status::is_open);
            let mut stmt = tx.prepare(&format!(
                "SELECT d.task_id FROM dependencies d \
                 JOIN tasks t ON t.id = d.task_id \
                 WHERE d.depends_on_id = ?1 \
                 AND t.status IN ({open})",
            ))?;
            let rows = stmt.query_map(params![done_id], |r| r.get::<_, String>(0))?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };

        let mut out = Vec::new();
        for dep_task in dependents {
            // Count this dependent's still-unresolved blockers. A dependency is
            // resolved when it is `done` OR `cancelled` (DESIGN §3, D11), so a
            // cancelled blocker no longer keeps the dependent blocked.
            // Enum-derived, never caller text — see `Status::sql_in_list`.
            let terminal = Status::sql_in_list(Status::is_terminal);
            let remaining: i64 = tx.query_row(
                &format!(
                    "SELECT COUNT(*) FROM dependencies d \
                     JOIN tasks t ON t.id = d.depends_on_id \
                     WHERE d.task_id = ?1 AND t.status NOT IN ({terminal})"
                ),
                params![dep_task],
                |r| r.get(0),
            )?;
            if remaining == 0 {
                // `.optional()?`, not `.ok()`: the row provably exists (its id
                // came from the JOIN above, in this same transaction), so the
                // only thing a swallowed error could ever hide is a genuine
                // storage fault — shipped as a wrong list at `ok: true`.
                let sid = tx
                    .query_row(
                        "SELECT short_id FROM tasks WHERE id = ?1",
                        params![dep_task],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?;
                if let Some(sid) = sid {
                    out.push(sid);
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// short_ids of the open dependents this reopen just put back into
    /// `blocked` — the inverse of [`Engine::compute_unblocked`].
    ///
    /// Run inside the reopening transaction and AFTER the status write, so a
    /// dependent flipped by this call is exactly one whose count of
    /// still-unresolved blockers is now **one**: the reopened task is back
    /// among them, and if it were not the only one the dependent was already
    /// blocked and nothing changed for it.
    ///
    /// It exists because `task.done` has always answered `unblocked` and its
    /// inverse answered nothing (D69). Reopening is what an agent does the
    /// moment it finds it closed a task too early, and it was removing work
    /// from its own actionable set with no signal: the next `@working` list
    /// came back shorter and no response said why.
    pub(super) fn compute_reblocked(
        tx: &rusqlite::Transaction,
        reopened_id: &str,
    ) -> Result<Vec<i64>, ApiError> {
        // Enum-derived, never caller text — see `Status::sql_in_list`.
        let open = Status::sql_in_list(Status::is_open);
        let terminal = Status::sql_in_list(Status::is_terminal);
        let mut stmt = tx.prepare(&format!(
            "SELECT t.short_id FROM dependencies d              JOIN tasks t ON t.id = d.task_id              WHERE d.depends_on_id = ?1 AND t.status IN ({open})              AND ( SELECT COUNT(*) FROM dependencies d2                    JOIN tasks b ON b.id = d2.depends_on_id                    WHERE d2.task_id = t.id AND b.status NOT IN ({terminal}) ) = 1              ORDER BY t.short_id",
        ))?;
        let rows = stmt.query_map(params![reopened_id], |r| r.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
