//! The bulk loaders of task snapshots.

use super::snapshot_parts::SnapshotParts;
use super::*;

impl Engine {
    /// Load the complete task relation in a fixed number of statements, reading
    /// every side table ([`SnapshotParts::EVERYTHING`]). Bulk readers need the
    /// same relationship data to evaluate filters; grouping it here prevents
    /// each reader from drifting back to point queries. `store_export` is the
    /// one production caller that needs every part — everything narrower goes
    /// through [`Engine::load_task_snapshots_for`] directly.
    pub(in crate::engine) fn load_task_snapshots_for(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
    ) -> Result<Vec<TaskSnapshot>, ApiError> {
        self.load_task_snapshots_skipping(parts, now, &[])
    }

    /// [`Engine::load_task_snapshots_for`], leaving unread every task whose
    /// STORED status is in `skip` (#13), and its tags and blocked flag with it.
    /// `task.list` passes the statuses its filter proves cannot match
    /// ([`unmatchable_stored_statuses`]); every other reader passes none.
    pub(super) fn load_task_snapshots_skipping(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
        skip: &[Status],
    ) -> Result<Vec<TaskSnapshot>, ApiError> {
        let (snapshots, statements) = self.load_task_snapshots_counted_for(parts, now, skip)?;
        // Per-variant, not the one global `SNAPSHOT_QUERY_COUNT`: a narrow
        // load legitimately runs fewer statements, so keeping the old constant
        // here would abort every debug-build `tasqx list` on this assert.
        debug_assert_eq!(statements, parts.statement_count());
        Ok(snapshots)
    }

    /// Count statements as they execute so the performance contract is
    /// directly regression-tested rather than inferred from the SQL text.
    /// Test-only since the widest variant now has no production caller that
    /// needs the count — `load_task_snapshots_for` asserts it internally.
    #[cfg(test)]
    pub(in crate::engine) fn load_task_snapshots_counted(
        &self,
    ) -> Result<(Vec<TaskSnapshot>, usize), ApiError> {
        self.load_task_snapshots_counted_for(SnapshotParts::EVERYTHING, crate::clock::now(), &[])
    }

    /// Counting variant of [`Engine::load_task_snapshots_for`].
    /// `now` is one instant for the WHOLE load: every row's wait/schedule
    /// release is classified against the same clock, so two rows straddling a
    /// boundary within one list cannot disagree about what time it is.
    pub(super) fn load_task_snapshots_counted_for(
        &self,
        parts: SnapshotParts,
        now: Timestamp,
        skip: &[Status],
    ) -> Result<(Vec<TaskSnapshot>, usize), ApiError> {
        let mut statements = 0usize;
        let (tasks, mut tags, blocked) =
            self.load_snapshot_base(now, skip, parts.tags, &mut statements)?;

        // The edge LIST is a different read from the blocked SET above: export
        // needs every edge (to trim the ones leaving the exported set), while
        // `task.list` only needs the yes/no. Gated separately for that reason.
        let mut dependencies: HashMap<String, Vec<String>> = HashMap::new();
        if parts.depends_on {
            statements += 1;
            let mut stmt = self.conn.prepare(
                "SELECT d.task_id, t.id FROM dependencies d \
                 JOIN tasks t ON t.id = d.depends_on_id ORDER BY d.task_id, t.id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (task_id, depends_on_id) = row?;
                dependencies.entry(task_id).or_default().push(depends_on_id);
            }
        }

        // Only `store.export` emits annotations. Building a `serde_json` object
        // per annotation for every task in the store — then dropping the lot
        // before rendering — was the bulk of what a `tasqx list` spent its time
        // on, and it grows with the log rather than with the requested page.
        let mut annotations: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.annotations {
            statements += 1;
            // Removed (D113) annotations are tombstones, not history a backup
            // should carry forward — the same reason a filtered export trims
            // dependency edges rather than exporting a dangling one.
            // By `id`, not `created`: creation order, since UUIDv7 (D142, and
            // the same reason `export_docs` orders that way).
            let mut stmt = self.conn.prepare(
                "SELECT task_id, id, body, created FROM annotations WHERE removed IS NULL \
                 ORDER BY task_id, id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    json!({
                        "id": row.get::<_, String>(1)?,
                        "body": row.get::<_, String>(2)?,
                        "created": row.get::<_, String>(3)?,
                    }),
                ))
            })?;
            for row in rows {
                let (task_id, annotation) = row?;
                annotations.entry(task_id).or_default().push(annotation);
            }
        }

        // D138, on the annotations gate and for the same reason: only
        // `store.export` emits the whole relation, and a task's criteria are
        // small but grow with the store rather than with the requested page.
        let mut checks: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.annotations {
            statements += 1;
            let mut stmt = self.conn.prepare(
                "SELECT task_id, id, body, state, evidence, position, created, modified \
                 FROM checks ORDER BY task_id, position",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    json!({
                        "id": row.get::<_, String>(1)?,
                        "body": row.get::<_, String>(2)?,
                        "state": row.get::<_, String>(3)?,
                        "evidence": row.get::<_, Option<String>>(4)?,
                        "position": row.get::<_, i64>(5)?,
                        "created": row.get::<_, String>(6)?,
                        "modified": row.get::<_, String>(7)?,
                    }),
                ))
            })?;
            for row in rows {
                let (task_id, check) = row?;
                checks.entry(task_id).or_default().push(check);
            }
        }

        // Same gate, same reason as annotations above: `token_usage` is written
        // once per attributed turn and never pruned, so an ungated read here
        // put the growth of the telemetry log on the critical path of every
        // `tasqx list` — the exact cost this whole type exists to keep off it.
        let mut token_rows: HashMap<String, Vec<Value>> = HashMap::new();
        if parts.tokens {
            statements += 1;
            let mut stmt = self.conn.prepare(&format!(
                // By `id` for the reason the annotations query above gives
                // (D142): `token_usage.id` is UUIDv7 too, so it is creation
                // order without the variable-length-fraction hazard.
                "SELECT task_id, {} FROM token_usage ORDER BY task_id, id",
                tokens::TOKEN_COLS
            ))?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    tokens::measurement_from_row(row, 1)?,
                ))
            })?;
            for row in rows {
                let (task_id, measurement) = row?;
                token_rows.entry(task_id).or_default().push(measurement);
            }
        }

        let snapshots = tasks
            .into_iter()
            .map(|(task, spawned_from, claim)| {
                let id = &task.id;
                TaskSnapshot {
                    spawned_from,
                    claim,
                    read_at: now,
                    tags: tags.remove(id).unwrap_or_default(),
                    blocked: blocked.contains(id),
                    depends_on: dependencies.remove(id).unwrap_or_default(),
                    annotations: annotations.remove(id).unwrap_or_default(),
                    checks: checks.remove(id).unwrap_or_default(),
                    tokens: token_rows.remove(id).unwrap_or_default(),
                    task,
                }
            })
            .collect();
        Ok((snapshots, statements))
    }
}
