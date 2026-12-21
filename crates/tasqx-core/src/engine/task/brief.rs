//! `task.brief`: a task with what its neighbours concluded.

use super::*;

impl Engine {
    /// `task.brief` — D136. Everything needed before starting one task, in one
    /// read. Params: `ref`, `memory_limit?` (default
    /// `BRIEF_MEMORY_LIMIT`, five — not
    /// `memory.search`'s ten, because this query is derived rather than asked
    /// (D154); an explicit value of any size is honoured), and
    /// `annotations_limit?`, `annotations_offset?`, `max_body_bytes?`, which
    /// page and cap the task half exactly as on `task.get` (D220).
    ///
    /// Three parts and no new data: the task exactly as [`Engine::task_get`]
    /// returns it, the dependency neighbourhood with each prerequisite's
    /// newest annotation, and memory hits under a query DERIVED FROM THE TASK
    /// rather than supplied by the caller.
    ///
    /// The derived query is the part that cannot be composed client-side. The
    /// other two reads can — that is the four-round-trip status quo D136
    /// removes — but a client composing the query is a client guessing, which
    /// is what `.claude/skills/tasqx-workflow/SKILL.md` step 1 asks an agent to
    /// do today ("search memory on the task's key terms") and what fails
    /// silently when the guess is wrong: an empty result is byte-identical to
    /// a store that holds nothing.
    pub fn task_brief(&self, p: &Value) -> Result<Value, ApiError> {
        // One snapshot over all three parts, for `task_get`'s own reason: this
        // answer is assembled from more separate reads than that one, and a
        // write landing between any two of them ships a brief that never
        // existed. DEFERRED and bound to a name, exactly as there.
        //
        // D196 (#838): the vector index is brought up to date BEFORE the
        // snapshot opens — inside it nothing could be stored, and the copy
        // would be recomputed for every brief. The memory half then answers
        // from the warm copy when its generation is the one the snapshot sees.
        self.reconcile_vectors();
        let snapshot = self.conn.unchecked_transaction()?;
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;

        // The task half is `task.get`'s own result, not a reshaping of it: a
        // caller that can read one can read the other, and D49's renderer can
        // be pointed straight at it. So it takes `task.get`'s page and body
        // cap (D148, D220), each absent meaning what it means there — the
        // whole history, every body whole. The page is what gives the
        // transport's budget a lever on a long history; before it, the memory
        // page was the only one and an oversized brief went out whole.
        // Threaded by hand because this params object is built here rather
        // than being the caller's — a brief's `ref` may be a UUID and is
        // resolved to a short_id above.
        // Spelled out per key rather than looped: D33's drift guard reads the
        // literal `opt_u64(p, "...")` calls to know what this method accepts.
        let mut detail_params = json!({ "ref": task.short_id });
        if let Some(n) = opt_u64(p, "annotations_limit")? {
            detail_params["annotations_limit"] = json!(n);
        }
        if let Some(n) = opt_u64(p, "annotations_offset")? {
            detail_params["annotations_offset"] = json!(n);
        }
        if let Some(cap) = opt_u64(p, "max_body_bytes")? {
            detail_params["max_body_bytes"] = json!(cap);
        }
        let detail = self.task_detail_within_snapshot(&detail_params)?;

        let neighbourhood = json!({
            "depends_on": self.prerequisites_with_outcome(&task.id)?,
            "blocks": self.dependents_brief(&task.id)?,
        });

        let memory = self.derived_memory(&task, &tags, opt_u64(p, "memory_limit")?)?;

        let mut out = json!({
            "task": detail,
            "neighbourhood": neighbourhood,
            "memory": memory,
        });
        // D170: on a recurrence spawn, what the previous occurrence delivered.
        // Present only on a spawn, like `task.done`'s `spawned`.
        if let Some(last) = self.last_time(&task.id)? {
            out["last_time"] = last;
        }
        // D248: the D246 rulings section for this task, on request; the
        // project is read off `workdir`, the caller's directory, as the MCP
        // handshake reads it off its own.
        if opt_bool(p, "rulings")? == Some(true) {
            let params = json!({
                "workdir": opt_str_nonempty(p, "workdir")?,
                "ref": task.short_id,
            });
            let mut rulings = crate::dispatch::dispatch(self, "memory.rulings", &params)?;
            out["rulings_section"] = rulings["section"].take();
        }
        // D227: the read is over, so the record is written outside the
        // snapshot (a deferred read cannot upgrade without risking
        // SQLITE_BUSY_SNAPSHOT).
        drop(snapshot);
        self.record_brief(&task.id);
        Ok(out)
    }

    /// `task.brief`'s "Last time" (D170): the predecessor, and the first
    /// paragraph of its delivery note — D165's `delivered_annotation` rule,
    /// in SQL: the pinned note (null if it was since removed), else on a
    /// closed task the newest live note, else nothing.
    fn last_time(&self, task_id: &str) -> Result<Option<Value>, ApiError> {
        let row = self
            .conn
            .query_row(
                "SELECT p.short_id, p.title, p.completed, \
                        CASE WHEN p.delivered_annotation_id IS NOT NULL THEN \
                            (SELECT a.body FROM annotations a \
                             WHERE a.id = p.delivered_annotation_id AND a.removed IS NULL) \
                        WHEN p.status IN ('done', 'cancelled') THEN \
                            (SELECT a.body FROM annotations a \
                             WHERE a.task_id = p.id AND a.removed IS NULL \
                             ORDER BY a.id DESC LIMIT 1) \
                        END \
                 FROM tasks t JOIN tasks p ON p.id = t.spawned_from WHERE t.id = ?1",
                params![task_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(short_id, title, completed, body)| {
            let delivered = body.map(|b| {
                b.lines()
                    .skip_while(|l| l.trim().is_empty())
                    .take_while(|l| !l.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            json!({
                "short_id": short_id,
                "title": title,
                "completed": completed,
                "delivered": delivered,
            })
        }))
    }

    /// Each task this one depends on, with its newest annotation.
    ///
    /// Of everything the neighbourhood could carry, the prerequisite's last
    /// note earns its bytes on evidence: the task that unblocked this one was
    /// finished by somebody who wrote down what they did (the skill's step 4,
    /// and the whole mechanism of `docs/guides/self-improving-agent.md`), and
    /// reading it cost a second `task.get` that the agent usually did not make.
    ///
    /// One statement, not one per dependency: a point query per row here is
    /// the N+1 `SnapshotParts` exists to forbid. The correlated subquery picks
    /// the newest note by `id`, the same key `annotations_page` orders by
    /// (D142), so "newest" means one thing in the store.
    fn prerequisites_with_outcome(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let now = crate::clock::now();
        // `TASK_COLS` and `map_task_row_at`, not a hand-picked `t.status`:
        // status is a read surface and goes through the one derivation every
        // other reader uses (D28, D29). Read raw, a task parked behind a future
        // `wait` reports `pending` here while `list` and `show` call the same
        // row `backlog`, and a row whose stored status is not one of the five
        // prints the placeholder rather than its own text.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, \
                    (SELECT a.body FROM annotations a WHERE a.task_id = t.id \
                     ORDER BY a.id DESC LIMIT 1), \
                    (SELECT a.created FROM annotations a WHERE a.task_id = t.id \
                     ORDER BY a.id DESC LIMIT 1) \
             FROM dependencies d JOIN tasks t ON t.id = d.depends_on_id \
             WHERE d.task_id = ?1 ORDER BY t.short_id",
            TASK_COLS
                .split(", ")
                .map(|c| format!("t.{}", c.trim()))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
        let ncols = TASK_COLS.split(',').count();
        let rows = stmt.query_map(params![task_id], |r| {
            let task = map_task_row_at(r, now)?;
            let body: Option<String> = r.get(ncols)?;
            let created: Option<String> = r.get(ncols + 1)?;
            Ok(json!({
                "short_id": task.short_id,
                "title": task.title,
                "status": task.status_text(),
                // Null rather than omitted: a prerequisite nobody wrote on is
                // still a prerequisite, and a reader must be able to tell
                // "nothing was written" from "this row is shaped differently".
                "annotation": match (body, created) {
                    (Some(body), Some(created)) => json!({ "body": body, "created": created }),
                    _ => Value::Null,
                },
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Each task this one blocks — title and status, and deliberately no
    /// annotation.
    ///
    /// An agent starting work needs what was decided upstream, not the context
    /// of what it is about to release; `task.done`'s `unblocked` already
    /// reports the forward direction at the moment that direction matters.
    fn dependents_brief(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let now = crate::clock::now();
        // Through the same derivation as the prerequisites above, and for the
        // same reason (D28, D29): status is a read surface.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {} FROM dependencies d JOIN tasks t ON t.id = d.task_id \
             WHERE d.depends_on_id = ?1 ORDER BY t.short_id",
            TASK_COLS
                .split(", ")
                .map(|c| format!("t.{}", c.trim()))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
        let rows = stmt.query_map(params![task_id], |r| {
            let task = map_task_row_at(r, now)?;
            Ok(json!({
                "short_id": task.short_id,
                "title": task.title,
                "status": task.status_text(),
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
