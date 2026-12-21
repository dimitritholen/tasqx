//! The dependency edges of a task and the blockers among them.

use super::*;

/// One dependency still keeping a task blocked, as D150's refusal names it.
///
/// A struct rather than the `Value` row [`Engine::unmet_blockers`] yields,
/// because this one is read THREE ways off a single query — into the refusal
/// message, into the done event as bare short_ids, and into the response as
/// `{short_id, title}` — and a tuple would leave each of those three sites
/// spelling `.0`/`.1`/`.2` for itself.
pub(super) struct OpenBlocker {
    pub(super) short_id: i64,
    pub(super) title: String,
    /// The blocker's status as every other read resolves it, so "how far off
    /// is it" is part of the answer: `#623 (pending)` and `#623 (active)` mean
    /// very different things to somebody deciding whether to override.
    pub(super) status: String,
}

#[derive(Clone, Copy)]
enum DepDirection {
    DependsOn,
    Blocks,
}

impl Engine {
    /// The one place the "still blocked" rule is spelled (D145): the
    /// FROM/JOIN/WHERE that every blocked reader appends its own SELECT — and
    /// its own `d.task_id = ?1` and ORDER BY, where it wants one task — to.
    /// Three hand-written copies of this clause is what let one of them drift,
    /// so there is now one; a rule that exists in a single place cannot
    /// disagree with itself.
    ///
    /// BOTH sides gate on `status NOT IN (terminal)`. The blocker's side is
    /// D11 (resolved means `done` **or** `cancelled`). The dependent's own
    /// side is D145: a closed task has no unmet blockers regardless of what it
    /// once depended on, so a blocker still being open no longer counts for
    /// it. Missing the `self` gate is the defect itself — a task completed
    /// while its blocker was open kept reporting `blocked: true` forever, and
    /// a fresh `dependency.add` could set the flag on a closed task after the
    /// fact. `self` is the dependent; `t` is the blocker, joined the way it
    /// already was.
    ///
    /// Enum-derived, never caller text — see `Status::sql_in_list`.
    pub(in crate::engine) fn unmet_blocker_source() -> String {
        let terminal = Status::sql_in_list(Status::is_terminal);
        format!(
            "FROM dependencies d \
             JOIN tasks t ON t.id = d.depends_on_id \
             JOIN tasks self ON self.id = d.task_id \
             WHERE t.status NOT IN ({terminal}) AND self.status NOT IN ({terminal})"
        )
    }

    /// Whether `task_id` is still blocked — the same predicate
    /// [`Self::unmet_blockers`] lists ([`Self::unmet_blocker_source`]),
    /// answered as a bool for the callers that only need the flag:
    /// `dependency.add` and `dependency.remove`, which ask inside their write
    /// transaction. `EXISTS` stops at the first matching edge instead of
    /// building a JSON object per blocker to answer a yes/no.
    ///
    /// `task.get` does NOT call this: it takes the flag from the single
    /// `unmet_blockers` call it already makes, so its two fields cannot
    /// disagree and the read costs one statement rather than two (D145).
    pub(in crate::engine) fn is_blocked(&self, task_id: &str) -> Result<bool, ApiError> {
        let sql = format!(
            "SELECT EXISTS(SELECT 1 {} AND d.task_id = ?1)",
            Self::unmet_blocker_source()
        );
        Ok(self
            .conn
            .query_row(&sql, params![task_id], |r| r.get::<_, bool>(0))?)
    }

    /// The dependencies still keeping `task_id` blocked — short_id and title,
    /// sorted — or an empty vec when there are none. THE answer to "what still
    /// blocks this task": [`Self::is_blocked`] is the bool form of the same
    /// predicate, and `task.get` reads `blocked` and `unmet_blockers` off this
    /// one call so the two can never disagree (finding #8, audit-2026-09;
    /// D145).
    pub(in crate::engine) fn unmet_blockers(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.short_id, t.title {} AND d.task_id = ?1 ORDER BY t.short_id",
            Self::unmet_blocker_source()
        ))?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({ "short_id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)? }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The same unmet blockers [`Self::unmet_blockers`] lists, with each one's
    /// STATUS beside it — what D150's refusal message needs and the JSON row
    /// shape deliberately does not carry.
    ///
    /// A third caller of [`Self::unmet_blocker_source`] rather than a second
    /// hand-written join, for that helper's own reason: three copies of this
    /// clause is what let one of them drift.
    ///
    /// The status is the EFFECTIVE one, not the `status` column. That column is
    /// a cache for backlog rows — a task whose `wait`/`scheduled` has passed
    /// still reads `backlog` in SQL until some verb rewrites the row, and
    /// [`effective_status`] is where every other read resolves it (see
    /// `storage::map_task_row`). A refusal naming `#623 (backlog)` for a
    /// blocker that is ready to be picked up would be a message the store's own
    /// `task.get` contradicts. The predicate above is unaffected either way:
    /// backlog and pending are both open, so no terminal set can hold one and
    /// not the other.
    ///
    /// An unparseable status is printed as STORED (D28's rule, the one
    /// `status_text` applies): a row an older writer left behind is named as it
    /// is, never as the `pending` placeholder the loader substitutes.
    ///
    /// Not folded into `unmet_blockers`: that row shape is frozen on
    /// `task.get` (§4), and widening it there would put a third spelling of
    /// status onto a read surface that already answers `status` for the task
    /// itself.
    pub(super) fn open_blockers(&self, task_id: &str) -> Result<Vec<OpenBlocker>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.short_id, t.title, t.status, t.wait, t.scheduled {} \
             AND d.task_id = ?1 ORDER BY t.short_id",
            Self::unmet_blocker_source()
        ))?;
        let now_ts = crate::clock::now();
        let rows = stmt.query_map(params![task_id], |r| {
            let stored: String = r.get(2)?;
            let wait: Option<String> = r.get(3)?;
            let scheduled: Option<String> = r.get(4)?;
            let status = match Status::parse(&stored) {
                Some(s) => effective_status(s, wait.as_deref(), scheduled.as_deref(), now_ts)
                    .as_str()
                    .to_string(),
                None => stored,
            };
            Ok(OpenBlocker {
                short_id: r.get(0)?,
                title: r.get(1)?,
                status,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn dep_column<T: rusqlite::types::FromSql>(
        &self,
        task_id: &str,
        dir: DepDirection,
        col: &str,
    ) -> Result<Vec<T>, ApiError> {
        let (join_col, where_col) = match dir {
            DepDirection::DependsOn => ("depends_on_id", "task_id"),
            DepDirection::Blocks => ("task_id", "depends_on_id"),
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT t.{col} FROM dependencies d \
             JOIN tasks t ON t.id = d.{join_col} \
             WHERE d.{where_col} = ?1 ORDER BY t.{col}"
        ))?;
        let rows = stmt.query_map(params![task_id], |r| r.get::<_, T>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// short_ids of a task's dependencies, sorted (for get/dependency output).
    pub(in crate::engine) fn depends_on_short_ids(
        &self,
        task_id: &str,
    ) -> Result<Vec<i64>, ApiError> {
        self.dep_column(task_id, DepDirection::DependsOn, "short_id")
    }

    /// short_ids of the tasks THIS task blocks — the reverse of
    /// `depends_on_short_ids`. Mirrors it exactly (same join, columns
    /// swapped, no status filter): `depends_on` names every edge regardless
    /// of the blocker's status, and the caller who can already see "what
    /// blocks me" is entitled to the same answer for "what do I block",
    /// without the entry disappearing the moment either side closes.
    ///
    /// Exists because nothing on any surface answered "if I finish this,
    /// what starts moving?" before the task actually finished — the only
    /// place the fact appeared was `task.done`'s `unblocked`, after the fact
    /// (tasqx audit #159).
    pub(super) fn blocks_short_ids(&self, task_id: &str) -> Result<Vec<i64>, ApiError> {
        self.dep_column(task_id, DepDirection::Blocks, "short_id")
    }

    /// UUIDs of a task's dependencies, sorted (for the canonical export shape).
    ///
    /// Joins `tasks` for the same reason `is_blocked` and `depends_on_short_ids`
    /// do: an edge to a row that isn't there is not a dependency anyone can see
    /// or remove, so the export must not see it either. Without the join this
    /// reader disagreed with every other one and re-emitted edges the user could
    /// not observe. The FOREIGN KEY (§2 schema) makes that state unreachable
    /// now; the join keeps the two readers honest regardless.
    #[cfg(test)]
    pub(in crate::engine) fn depends_on_ids(&self, task_id: &str) -> Result<Vec<String>, ApiError> {
        self.dep_column(task_id, DepDirection::DependsOn, "id")
    }
}
