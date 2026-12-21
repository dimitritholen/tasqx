//! `task.get`: one task in full.

use super::lease::lease_is_live;
use super::*;

impl Engine {
    /// `task.get` — one task in full. Params: `ref` (short_id or UUID),
    /// `annotations_limit?`, `annotations_offset?`. Adds the five fields the row
    /// itself does not carry — `depends_on`, `blocks`, `annotations`, `tokens`,
    /// `blocked` — and recomputes `urgency` for the same reason `task.list`
    /// does.
    ///
    /// # The history is pageable, and an elided one says so
    ///
    /// A task's annotations are unbounded and the tasks worth reading are the
    /// ones that have most of them, so the richest history was the one a caller
    /// with a payload limit could not fetch — and there was no smaller answer to
    /// ask for. `annotations_limit` takes the newest N; `annotations_offset`
    /// walks back from there.
    ///
    /// Both defaults keep the frozen v1 answer intact: absent `annotations_limit`
    /// is every annotation, exactly what clients have read since the API was
    /// declared stable. The bound belongs to the transport that has a payload
    /// limit, and the MCP server supplies it there.
    ///
    /// `annotations_total` is present on every response, elided or not, because
    /// a count only a truncated caller sees is a count nobody compares against.
    /// `annotations_next_offset` is the offset that fetches the page behind this
    /// one, and `null` once there is none — a next page that keeps being
    /// advertised at the end of the history is a loop, not a hint.
    pub fn task_get(&self, p: &Value) -> Result<Value, ApiError> {
        // One point in time for the whole detail. This response is assembled
        // from six separate reads — the task row, its tags, its dependencies,
        // its annotations, the count of those annotations, and its
        // measurements — and without a snapshot a write landing between any two
        // of them ships an answer that never existed. The pagination made that
        // visible rather than theoretical: `annotations_total` and the page
        // itself are two statements, so a concurrent `annotation.add` produced a
        // total the rows disagreed with and an `annotations_next_offset`
        // computed from both.
        //
        // DEFERRED, exactly as `store_export` does it and for the same reason
        // (§2: concurrent readers never block) — the snapshot pins at the first
        // read and holds without taking the write lock. Bound to a NAME: `let _`
        // drops the guard on the spot and turns the whole thing into a no-op.
        let _snapshot = self.conn.unchecked_transaction()?;
        self.task_detail_within_snapshot(p)
    }

    /// [`Engine::task_get`]'s body, with the caller owning the snapshot.
    ///
    /// Split out for `task.brief` (D136), which assembles this answer plus two
    /// more sets of reads and so has to hold ONE snapshot across all of them —
    /// `unchecked_transaction` is not reentrant, and the alternative was a
    /// second copy of this shape, which is precisely the drift the one-API rule
    /// exists to stop.
    pub(super) fn task_detail_within_snapshot(&self, p: &Value) -> Result<Value, ApiError> {
        let task = self.resolve_ref(p)?;
        let tags = task_tags(&self.conn, &task.id)?;
        // One instant for the whole detail: the live tracked total and the
        // claim's liveness are decided against the same clock (D236).
        let now_ts = crate::clock::now();
        let mut obj = task_to_json(&task, &tags, now_ts);
        // Recompute urgency for a live read (list does the same).
        obj["urgency"] = json!(urgency::score(
            task.priority,
            task.due.as_deref(),
            &task.created
        ));
        obj["depends_on"] = json!(self.depends_on_short_ids(&task.id)?);
        // The reverse edge (D-159): additive per D56/D85, so a v1 client
        // reading this shape unchanged never notices it arrived.
        obj["blocks"] = json!(self.blocks_short_ids(&task.id)?);
        // D170: the predecessor a recurrence spawned this task from, by
        // short_id like `depends_on`. Null on a task nothing spawned — and on a
        // spawn whose predecessor is not in this store (a filtered import).
        let (spawned_from, claim) = self.spawn_and_claim(&task.id)?;
        obj["spawned_from"] = json!(spawned_from);
        // D236: the live claim, null on none and on an expired one — liveness
        // is decided here, on read, not by a sweep.
        let claim = claim.filter(|(_, until)| lease_is_live(until, now_ts));
        obj["claimed_by"] = json!(claim.as_ref().map(|(by, _)| by));
        obj["claim_expires"] = json!(claim.as_ref().map(|(_, until)| until));

        let limit = opt_u64(p, "annotations_limit")?;
        let offset = opt_u64(p, "annotations_offset")?.unwrap_or(0);
        // D148. `None` is no cap: a caller that named none reads the bodies
        // whole, the same way one that names no `annotations_limit` reads the
        // whole history.
        let max_body = opt_u64(p, "max_body_bytes")?;
        let (annotations, total) = self.annotations_page(&task.id, limit, offset, max_body)?;
        let returned = annotations.len() as u64;
        obj["annotations"] = json!(annotations);
        obj["annotations_total"] = json!(total);
        // Echoed, not merely accepted. A page carries no evidence of where it
        // sits: the rendered view assumed every page started at the newest
        // annotation, so on the second page of ten it announced "newest first"
        // and called all six missing rows older, while four of them were newer
        // than anything on the page. A reader — human or model — cannot
        // reconstruct the offset from the rows, and neither could the renderer.
        obj["annotations_offset"] = json!(offset);
        // An empty page never advertises a successor: past the end of the
        // history `offset` would otherwise be handed straight back and the
        // caller would page in place forever.
        obj["annotations_next_offset"] = if returned > 0 && offset + returned < total {
            json!(offset + returned)
        } else {
            Value::Null
        };
        // D148/D113: what was removed, beside the page rather than in it. A
        // scrubbed note leaves only a hole in the count otherwise, so a reader
        // comparing two reads of the same task watches an annotation vanish
        // with nothing saying it went on purpose. Always present, empty array
        // included — the rule every other always-present key here follows.
        obj["annotations_removed"] = json!(self.removed_annotations(&task.id)?);
        // D165: the two notes the card quotes, read apart from the page so a
        // caller's `annotations_limit` cannot drop them. `first_annotation` is
        // the oldest live note (the Description); `delivered_annotation` is
        // what the completion pinned, or on a closed task with no pin (one
        // completed before the pin existed, or cancelled) the newest live
        // note. A pin whose note was since removed answers null: the delivery
        // note was retracted, and promoting another note would misreport it.
        obj["delivered_annotation_id"] = json!(task.delivered_annotation_id);
        obj["first_annotation"] =
            json!(self.one_annotation(&task.id, None, "ORDER BY id ASC", max_body)?);
        obj["delivered_annotation"] = match (&task.delivered_annotation_id, task.status) {
            (Some(pin), _) => json!(self.one_annotation(&task.id, Some(pin), "", max_body)?),
            (None, Status::Done | Status::Cancelled) => {
                json!(self.one_annotation(&task.id, None, "ORDER BY id DESC", max_body)?)
            }
            (None, _) => Value::Null,
        };
        // D138: the criteria, in the order they were written. Always present,
        // empty array included — a caller that has to tell "no criteria" from
        // "this shape does not carry them" cannot, and the difference matters
        // to anything deciding whether a completion was proven.
        obj["checks"] = json!(self.checks_of(&task.id)?);
        // D239: the branch, PR and merge commit `git.event` recorded. Always
        // present, like `checks`.
        obj["git_refs"] = json!(super::git::refs_of(&self.conn, &task.id)?);
        obj["tokens"] = json!(self.tokens_of(&task.id)?);
        // D139: the gauge, beside the four buckets rather than instead of
        // them. `fresh_tokens` is always reported — it is a fact about the
        // task whether or not anybody set a threshold to read it against —
        // and `over` is null without one, because there is no verdict to give.
        let fresh = self.fresh_tokens(&task.id)?;
        obj["fresh_tokens"] = json!(fresh);
        obj["over"] = match task.budget_tokens {
            Some(budget) => json!(fresh > budget),
            None => Value::Null,
        };
        // Finding #8 (audit-2026-09): `blocked` said THAT the task cannot be
        // worked, never WHY — `why` computed the urgency arithmetic and never
        // mentioned the one fact that decides whether the number is
        // actionable. `depends_on` already carries every dependency; this
        // narrows to the ones still open, with the title `why` needs to name.
        //
        // One query feeding both fields (D145): `blocked` is exactly "this
        // list is non-empty", so asking a second time would be a second
        // statement and a second chance for the two to answer differently.
        let unmet = self.unmet_blockers(&task.id)?;
        obj["blocked"] = json!(!unmet.is_empty());
        obj["unmet_blockers"] = json!(unmet);

        // #150 / D1: `tasqx why` renders the urgency breakdown, but `--json`
        // was a bare `task.get` result and `task.get` never carried the terms
        // that sum to `urgency` — only the total. `explain` is additive and
        // opt-in (D56: the key is absent unless asked for, so the default
        // `task.get` shape every existing caller reads is unchanged) rather
        // than a standing `task.why` method, since this IS `task.get` plus
        // the D1 formula, not a second read path to the same row.
        if opt_bool(p, "explain")?.unwrap_or(false) {
            let parts = urgency::breakdown(task.priority, task.due.as_deref(), &task.created);
            let total: f64 = parts.iter().map(|(_, v)| v).sum();
            let total = (total * 10.0).round() / 10.0;
            let mut breakdown = Map::new();
            for (name, value) in &parts {
                breakdown.insert((*name).to_string(), json!(value));
            }
            breakdown.insert("total".to_string(), json!(total));
            obj["urgency_breakdown"] = Value::Object(breakdown);
        }
        Ok(obj)
    }

    /// A task's acceptance criteria, in `position` order (D138).
    fn checks_of(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, body, state, evidence, position, created, modified \
             FROM checks WHERE task_id = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "body": r.get::<_, String>(1)?,
                "state": r.get::<_, String>(2)?,
                "evidence": r.get::<_, Option<String>>(3)?,
                "position": r.get::<_, i64>(4)?,
                "created": r.get::<_, String>(5)?,
                "modified": r.get::<_, String>(6)?,
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// A task's spend as D139's gauge counts it: `input + output +
    /// cache_creation`, with cache reads excluded — plus any D167 unsplit
    /// `total_tokens` in full, since nothing can say how much of one number
    /// was cache reads and counting none of it would let an unsplit report
    /// hide an overrun.
    ///
    /// Not a blend in the sense D48/D50 forbid. Those rulings govern a COST
    /// report, where one number destroys the split a reader needs because a
    /// cache read costs a fraction of a fresh token. This is a SIZE gauge, and
    /// the same fact decides the definition: a budget dominated by cache reads
    /// measures how often the agent re-read its own context, not how much work
    /// the task was. D103 is the precedent for the boundary — an internal sum
    /// may exist to compare, and what gets reported as cost stays split.
    ///
    /// Saturating, for `report_summary`'s reason: one measurement is bounded,
    /// a sum over arbitrarily many rows is not, and a clamped total is
    /// wrong-but-visible where a wrapped one is negative nonsense.
    ///
    /// D188: reads through `tokens::rollup_measurements` rather than
    /// a raw SQL `SUM`, so a task carrying both a self-report and the
    /// transcript that superseded it is not measured twice.
    pub(super) fn fresh_tokens(&self, task_id: &str) -> Result<i64, ApiError> {
        let measurements = self.tokens_of(task_id)?;
        let sum = tokens::rollup_measurements(&measurements)
            .into_iter()
            .fold(0i64, |sum, m| {
                let bucket = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or(0);
                sum.saturating_add(bucket("input_tokens"))
                    .saturating_add(bucket("output_tokens"))
                    .saturating_add(bucket("cache_creation_tokens"))
                    .saturating_add(bucket("total_tokens"))
            });
        Ok(sum)
    }

    /// The short_id of the task a recurrence spawned `task_id` from (D170).
    /// The predecessor's short id (D170) and the stored claim (D236), live or
    /// not, in one read of the task's row.
    #[allow(clippy::type_complexity)]
    fn spawn_and_claim(
        &self,
        task_id: &str,
    ) -> Result<(Option<i64>, Option<(String, String)>), ApiError> {
        let row: Option<(Option<i64>, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT p.short_id, t.claimed_by, t.claim_expires FROM tasks t \
                 LEFT JOIN tasks p ON p.id = t.spawned_from WHERE t.id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            Some((spawn, by, until)) => (spawn, by.zip(until)),
            None => (None, None),
        })
    }
}
