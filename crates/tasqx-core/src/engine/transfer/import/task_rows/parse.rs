//! Reading and validating one `tasks` entry.

use super::*;

impl ImportState {
    pub(super) fn parse_task(
        &mut self,
        tx: &rusqlite::Transaction,
        tv: &Value,
        declared: Option<&[Value]>,
    ) -> Result<ImportedTask, ApiError> {
        let id = req_str(tv, "id").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — each imported task requires a string `id`",
                e.message
            ))
        })?;
        let id = id.as_str();
        // After `id`, so the error can name the task the caller must edit —
        // one bad field in a thousand-line export is useless without it.
        import_keys(&format!("task {id}, "), "task", tv, IMPORT_TASK_KEYS)?;
        // #180: a repeated primary `id` in one payload is the same fault
        // `preflight_tasks` refuses for a short_id, one field over — two entries
        // claim to be the same task, and the upsert's `ON CONFLICT(id) DO
        // UPDATE` would otherwise apply both and silently keep only the
        // LAST, while `imported` still counted every entry it read rather
        // than every row it actually wrote. Checked here, before any of
        // this task's other fields are parsed, so a document with this
        // fault is refused without the wasted work of validating an entry
        // that could never be written anyway. `written` is a set, not a
        // scan of `edges`, so a 10k-task import pays one hash insert per
        // task rather than 10k² comparisons for a check that almost never
        // fires.
        if !self.written.insert(id.to_string()) {
            return Err(ApiError::conflict(format!(
                "store.import: task {id} appears more than once in this document's `tasks` \
                 array — one id addresses exactly one task, so this document cannot be \
                 restored anywhere"
            )));
        }
        let short_id = import_field("task", id, "short_id", req_i64(tv, "short_id"))?;
        // D17's rule where the value ENTERS: `short_id` is untrusted i64 and
        // the mint floor is `short_id + 1`, which panicked in debug and
        // wrapped in release at `i64::MAX` — leaving a floor of `i64::MIN`, so
        // the next `add` re-minted a live short_id and broke D4. The counter
        // starts at 1 and only advances, so anything outside 1..i64::MAX is a
        // value no minter could have produced. The floor itself is raised
        // once, above the whole payload, before the loop (D177); this is the
        // range check that makes that addition safe, kept HERE because only
        // here can the error name the task the caller must edit.
        if short_id < 1 || short_id.checked_add(1).is_none() {
            return Err(ApiError::bad_request(format!(
                "store.import: task {id} has short_id {short_id} — expected an integer \
                 from 1 to {}",
                i64::MAX - 1
            )));
        }
        // D35 + D16: `task.add` refuses an empty title through `req_str`, so
        // import does too. `title: ""` used to store a titleless task that
        // `add` cannot create and every listing renders as a blank row.
        let title = import_field("task", id, "title", req_str(tv, "title"))?;
        // Validated, not carried verbatim: an unrecognized status used to be
        // written to the row as-is and then laundered back to `pending` by
        // `map_task_row`, so a `done` task with a mis-cased status resurfaced
        // as open work while still carrying `completed`. Reject like D12 does
        // for a bad reference, and store the canonical spelling so the reader
        // never has to guess.
        let raw_status = import_field("task", id, "status", opt_str_nonempty(tv, "status"))?
            .unwrap_or_else(|| "pending".to_string());
        let raw_status = raw_status.as_str();
        let status = Status::parse(raw_status)
            .ok_or_else(|| {
                ApiError::bad_request(format!(
                    "store.import: task {id} has status {raw_status:?} — expected one of {}",
                    Status::ALL.map(Status::as_str).join(", ")
                ))
            })?
            .as_str();
        let priority = match import_field("task", id, "priority", opt_str_nonempty(tv, "priority"))?
        {
            Some(raw) => Some(Priority::parse(&raw).map(Priority::as_str).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "store.import: task {id} has priority {raw:?} — expected one of {}",
                    Priority::ALL.map(Priority::as_str).join(", ")
                ))
            })?),
            None => None,
        };
        // D35: D18's rule on the import path — `project: ""` used to become
        // NULL, the ghost-bucket state D18 exists to prevent.
        let project = import_field("task", id, "project", opt_str_nonempty(tv, "project"))?;
        self.ensure_task_project(tx, id, &project, declared)?;
        // The same gate the CLI, the JSON API and MCP pass, called on the
        // import payload itself rather than restated here: these four fields
        // used to be read raw into the INSERT, so `due whenever` entered a
        // store no reader downstream can compare, sort or render. Prefixing
        // the validator's own message is all the import layer adds — one
        // failing task out of a thousand-line export is useless without its
        // id and column.
        let now_ts = crate::clock::now();
        let due = import_field("task", id, "due", opt_when(tv, "due", now_ts))?;
        let scheduled = import_field("task", id, "scheduled", opt_when(tv, "scheduled", now_ts))?;
        let wait = import_field("task", id, "wait", opt_when(tv, "wait", now_ts))?;
        // The EXTRACTION is wrapped as well as the parse. These three read
        // their value outside `import_field`, so `estimate:""` was refused
        // by a message that never said which of a thousand exported tasks
        // held it, while `estimate:"3 fortnights"` — the same field, one
        // error path over — named it. Both doors now go through the wrapper
        // that exists for exactly this reason.
        let estimate = match import_field("task", id, "estimate", opt_str_nonempty(tv, "estimate"))?
        {
            Some(s) => Some(import_field(
                "task",
                id,
                "estimate",
                datetime::parse_duration(&s),
            )?),
            None => None,
        };
        // The last two fields D28 skipped, now through the SAME two parsers
        // `task.add` and `task.modify` already call — parse-then-normalize,
        // not a second spelling of the rule. Carried verbatim, these let a
        // payload write `remind:"sometime"` that `add` rejects, and then
        // re-export it to every downstream store (D16); unparseable, neither
        // field ever schedules, so the user is simply never reminded and
        // nothing says why. "Re-normalizing perturbs the round trip" was a
        // code comment, never a decision: normalization runs the same
        // functions that WROTE the stored form, so it is idempotent on
        // anything an export produced (D12 stays byte-identical).
        let recurrence =
            match import_field("task", id, "recurrence", opt_str_nonempty(tv, "recurrence"))? {
                Some(s) => Some(
                    import_field("task", id, "recurrence", recur::parse_rule(&s))
                        .map(|r| recur::rule_to_string(&r))?,
                ),
                None => None,
            };
        // `parse_remind` validates the SHAPE without collapsing it: an
        // offset stays the symbolic `-1h` that re-anchors when `due` moves,
        // and only the absolute branch resolves — exactly as on `add`.
        // D139. Absent on a legacy export, which is NULL — no threshold,
        // which is the same thing the store said before the column existed.
        let budget_tokens =
            match import_field("task", id, "budget_tokens", opt_i64(tv, "budget_tokens"))? {
                Some(n) if n < 0 => {
                    return Err(ApiError::bad_request(format!(
                        "task {id}: budget_tokens must be a non-negative integer"
                    )))
                }
                other => other,
            };
        // D165. Absent is NULL: no pin, and the card falls back to the
        // newest note, exactly as on a task completed before the pin.
        let delivered_annotation_id = import_field(
            "task",
            id,
            "delivered_annotation_id",
            opt_str_nonempty(tv, "delivered_annotation_id"),
        )?;
        let spawned_from = import_field(
            "task",
            id,
            "spawned_from",
            opt_str_nonempty(tv, "spawned_from"),
        )?;
        // D236: a claim is a pair, so half of one is refused.
        let claimed_by =
            import_field("task", id, "claimed_by", opt_str_nonempty(tv, "claimed_by"))?;
        let claim_expires = import_field(
            "task",
            id,
            "claim_expires",
            opt_when(tv, "claim_expires", now_ts),
        )?;
        if claimed_by.is_some() != claim_expires.is_some() {
            return Err(ApiError::bad_request(format!(
                "store.import: task {id}, claimed_by and claim_expires: a claim is a pair; \
                 send both, or neither"
            )));
        }
        let remind = match import_field("task", id, "remind", opt_str_nonempty(tv, "remind"))? {
            Some(s) => Some(
                import_field("task", id, "remind", remind::parse_remind(&s, now_ts))
                    .map(|r| remind::spec_to_string(&r))?,
            ),
            None => None,
        };
        // Through the SAME gate as due/scheduled/wait above, not a second
        // spelling of it. B2 closed those four and left these three, so
        // `"created":"not-a-date"` still imported with rc=0 and came back out
        // of the next export verbatim — and `created` feeds `urgency::score`
        // three lines down, so the garbage silently flattened the ranking
        // every list is sorted by. The store writes all six as RFC3339, which
        // `parse_when` short-circuits on, so D12's byte-identical round trip
        // is untouched.
        let created = import_field("task", id, "created", opt_when(tv, "created", now_ts))?
            .unwrap_or_else(now);
        let modified = import_field("task", id, "modified", opt_when(tv, "modified", now_ts))?
            .unwrap_or_else(now);
        let completed = import_field("task", id, "completed", opt_when(tv, "completed", now_ts))?;
        let rev = import_field("task", id, "_rev", opt_i64(tv, "_rev"))?.unwrap_or(1);
        // Stays `Option` all the way to the bind: absent is not zero. A
        // negative total is refused rather than stored, because it would
        // make `report.summary`'s `tracked_total` subtract time.
        let tracked_seconds = import_field(
            "task",
            id,
            "tracked_seconds",
            opt_i64(tv, "tracked_seconds").and_then(|v| match v {
                Some(n) if n < 0 => Err(ApiError::bad_request(format!(
                    "tracked_seconds must not be negative, got {n}"
                ))),
                other => Ok(other),
            }),
        )?;
        // D166: signed, since a correction goes either way.
        let tracked_adjustment_seconds = import_field(
            "task",
            id,
            "tracked_adjustment_seconds",
            opt_i64(tv, "tracked_adjustment_seconds"),
        )?;
        // Through the same date gate as created/modified/completed, so a
        // malformed anchor is named rather than stored.
        let active_since = import_field(
            "task",
            id,
            "active_since",
            opt_when(tv, "active_since", now_ts),
        )?;
        let urgency = urgency::score_at(
            priority.and_then(Priority::parse),
            due.as_deref(),
            &created,
            now_ts,
        );
        Ok(ImportedTask {
            id: id.to_string(),
            short_id,
            title,
            status,
            priority,
            project,
            now_ts,
            due,
            scheduled,
            wait,
            estimate,
            recurrence,
            budget_tokens,
            delivered_annotation_id,
            spawned_from,
            claimed_by,
            claim_expires,
            remind,
            created,
            modified,
            completed,
            rev,
            tracked_seconds,
            tracked_adjustment_seconds,
            active_since,
            urgency,
        })
    }
}
