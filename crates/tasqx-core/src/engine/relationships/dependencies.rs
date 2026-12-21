//! `dependency.add` and `dependency.remove`: the edge that says one task is
//! blocked by another.

use super::*;

impl Engine {
    /// `dependency.add` — record that `ref` is blocked by `depends_on`. Both are
    /// refs (short_id or UUID). Self-dependency and any edge that would close a
    /// cycle are `conflict`.
    ///
    /// The acyclicity check runs INSIDE the write transaction, so no concurrent
    /// writer can slip the closing edge in between the check and the insert.
    pub fn dependency_add(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;
        let dep = p
            .get("depends_on")
            .ok_or_else(|| ApiError::bad_request("missing required field: depends_on"))?;
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;
        super::task::guard_rev(expected_rev, &task)?;
        let target = self.resolve_ref_value_on(&tx, dep)?;

        if task.id == target.id {
            return Err(ApiError::conflict("a task cannot depend on itself"));
        }

        let ts = now();
        // Cycle check runs inside the IMMEDIATE tx (write lock held) so the
        // acyclicity read and the INSERT observe one consistent snapshot: a
        // concurrent writer can't slip an edge in between the check and the
        // insert. Adding task -> target cycles iff `target` already
        // (transitively) depends on `task`.
        if reaches(&tx, &target.id, &task.id)? {
            return Err(ApiError::conflict(format!(
                "dependency would create a cycle: #{} already depends on #{}",
                target.short_id, task.short_id
            )));
        }
        // Finding #9 (audit-2026-09): `dep` on an already-existing edge
        // answered exactly the same line as `dep` on a new one, so a caller
        // re-running the command after losing scrollback could not tell
        // whether anything happened. `INSERT OR IGNORE`'s own row count is
        // free evidence of which happened — no second query needed.
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) VALUES (?1, ?2)",
            params![task.id, target.id],
        )? > 0;
        tx.execute(
            "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
            params![task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "dependency.add",
            &json!({ "depends_on": target.id }),
        )?;
        // Re-read the resulting state INSIDE the transaction (the `tag_add`
        // rule): the helpers run on this same connection, so before the
        // commit is what puts their statements in the transaction — after it,
        // a writer landing in the gap makes the response describe a store
        // this call did not produce.
        let depends_on = self.depends_on_short_ids(&task.id)?;
        let blocked = self.is_blocked(&task.id)?;
        tx.commit()?;

        Ok(json!({
            "short_id": task.short_id,
            "depends_on": depends_on,
            "blocked": blocked,
            // Finding #9 (audit-2026-09): false on an edge that already
            // existed, so the CLI can say "already depends on" instead of
            // "now depends on" for a request that changed nothing.
            "inserted": inserted,
        }))
    }

    /// `dependency.remove` — drop the `ref` → `depends_on` edge. Both refs must
    /// resolve; an edge that was not there is a no-op that bumps no `rev` and
    /// writes no event, since nothing changed.
    ///
    /// The response reports `depends_on` and `blocked` either way, so the caller
    /// reads the resulting state rather than inferring it from "removed".
    pub fn dependency_remove(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;
        let dep = p
            .get("depends_on")
            .ok_or_else(|| ApiError::bad_request("missing required field: depends_on"))?;
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;
        super::task::guard_rev(expected_rev, &task)?;
        let target = self.resolve_ref_value_on(&tx, dep)?;
        let ts = now();
        let removed = tx.execute(
            "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
            params![task.id, target.id],
        )?;
        if removed > 0 {
            tx.execute(
                "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
                params![task.rev + 1, ts, task.id],
            )?;
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "dependency.remove",
                &json!({ "depends_on": target.id }),
            )?;
        }
        // Inside the transaction, as in `dependency_add` — see the comment
        // there.
        let depends_on = self.depends_on_short_ids(&task.id)?;
        let blocked = self.is_blocked(&task.id)?;
        tx.commit()?;

        Ok(json!({
            "short_id": task.short_id,
            "depends_on": depends_on,
            "blocked": blocked,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `dependency.add` naming a DONE task as `ref` answered `blocked: true`
    /// — a flag nothing can ever act on, since `done` cannot be re-blocked and
    /// the task will never be re-evaluated by any lifecycle verb. Reproduces
    /// tasqx audit #158's second repro ("the flag can be set on an
    /// already-closed task after the fact").
    #[test]
    fn dependency_add_onto_a_done_task_never_reports_it_blocked() {
        let e = crate::Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "finished" })).unwrap();
        e.task_add(&json!({ "title": "future-blocker" })).unwrap();
        e.task_done(&json!({ "ref": 1 })).unwrap();

        let resp = e
            .dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
            .unwrap();
        assert_eq!(resp["blocked"], json!(false));
        assert_eq!(
            e.task_get(&json!({ "ref": 1 })).unwrap()["blocked"],
            json!(false)
        );
    }

    /// Finding #9 (audit-2026-09): `dep` on an edge that already existed
    /// answered exactly the same line as `dep` on a brand new one, so a
    /// caller re-running the command could not tell whether anything
    /// happened. `inserted` must say which.
    #[test]
    fn re_adding_an_existing_dependency_says_it_was_not_inserted() {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "dependent" })).unwrap();
        e.task_add(&json!({ "title": "blocker" })).unwrap();

        let first = e
            .dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
            .unwrap();
        assert_eq!(first["inserted"], json!(true));

        let second = e
            .dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
            .unwrap();
        assert_eq!(second["inserted"], json!(false));
        assert_eq!(second["depends_on"], first["depends_on"]);
    }

    /// Both dependency handlers answer with "the resulting state", so their
    /// response reads must run INSIDE the mutation's transaction — the rule
    /// `tag_add` states and keeps for the tag pair. Read after `commit()`, a
    /// writer landing in the gap makes the response describe a store this
    /// call did not produce. The helpers take `&self` on the engine's one
    /// connection, so ordering them before the commit is exactly what puts
    /// their statements inside the transaction. Structural, as with
    /// `store_export`'s twin guard: the interleaving point is inside SQLite.
    #[test]
    fn dependency_responses_are_read_inside_the_transaction() {
        let source = include_str!("dependencies.rs");
        for name in ["dependency_add", "dependency_remove"] {
            // Through the shared lexer, comments and test-only items skipped.
            let body = crate::rust_source::fn_body(source, name)
                .unwrap_or_else(|| panic!("{name} exists"));

            let commit = body
                .find(".commit()")
                .unwrap_or_else(|| panic!("{name} commits its transaction"));
            for read in ["depends_on_short_ids", "is_blocked"] {
                let at = body
                    .find(read)
                    .unwrap_or_else(|| panic!("{name} answers with {read}"));
                assert!(
                    at < commit,
                    "{name}: `{read}` runs after commit, outside the transaction \
                     whose result the response claims to report"
                );
            }
        }
    }
}
