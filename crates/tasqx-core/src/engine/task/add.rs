//! `task.add`: create a task, in one transaction.

use super::add_answer::{add_answer, Added};
use super::add_children::add_children;
use super::add_params::{parse_add_params, AddParams};
use super::field_rules::with_title_warning;
use super::*;

impl Engine {
    /// `task.add` — create a task. Params: `title` (required), `project`,
    /// `priority`, `due`, `scheduled`, `wait`, `estimate`, `tags`, `recurrence`,
    /// `remind`, `checks` (acceptance criteria, D138) and `depends_on` (refs,
    /// D213). The last two land in the SAME transaction as the task: a
    /// dependency that does not resolve, or a blank check, refuses the whole
    /// add and nothing — not even a short_id — is consumed.
    ///
    /// Every free-form spec (`estimate`, `recurrence`, `remind`, the three
    /// dates) is parsed and NORMALIZED before the insert, so a bad spec fails
    /// the add cleanly rather than landing in the store to be discovered later
    /// by whatever reads it. A future `wait`/`scheduled` starts the task in
    /// `backlog`; [`effective_status`] releases it without any further command.
    pub fn task_add(&self, p: &Value) -> Result<Value, ApiError> {
        self.task_add_within(p, None)
    }

    /// `task.add`, written in `outer` when the caller already holds the
    /// write transaction — D241's `note.promote`, whose task, annotation and
    /// note change commit together or not at all — and in one of its own
    /// otherwise. Only the transaction differs: every refusal is the same.
    pub(in crate::engine) fn task_add_within(
        &self,
        p: &Value,
        outer: Option<&Transaction>,
    ) -> Result<Value, ApiError> {
        let now_ts = crate::clock::now();
        let AddParams {
            title,
            explicit_project,
            priority,
            due,
            scheduled,
            wait,
            estimate,
            tags,
            checks,
            dep_refs,
            recurrence,
            remind,
            budget_tokens,
            triage,
            discovered_from,
            client,
            annotation,
        } = parse_add_params(p, now_ts)?;

        // add -> pending, or backlog if wait/scheduled is in the future. Asking
        // the shared rule what a *backlog* task would be right now answers both
        // halves, and keeps this in step with the spawn path and every read.
        // A proposal is not read against the clock (`effective_status` leaves
        // `Triage` alone), so its dates decide nothing until it is accepted.
        let status = if triage {
            Status::Triage
        } else {
            effective_status(
                Status::Backlog,
                wait.as_deref(),
                scheduled.as_deref(),
                now_ts,
            )
        };
        let status_text = status.as_str();

        let id = crate::clock::uuid_v7().to_string();
        // The instant the dates above resolved against, as the stored string —
        // `util::now` is `Timestamp::now().to_string()`, so this is the same
        // bytes minus the second clock read the pair used to be.
        let ts = now_ts.to_string();
        let urg = urgency::score_at(priority, due.as_deref(), &ts, now_ts);

        let read = self.add_precheck(
            explicit_project.as_deref(),
            dep_refs,
            &title,
            outer.is_some(),
        )?;

        // D277: the comparison embeds and scores beside the write, which
        // waits on the disk; what it compares was read above, before the lock.
        let (written, (similar, skipped)) = self.similar_tasks_during(read, || {
            let own = match outer {
                Some(_) => None,
                None => Some(self.begin_mutation()?),
            };
            #[cfg(test)]
            self.rendezvous_write();
            let tx: &Transaction = outer
                .or(own.as_deref())
                .expect("a write transaction: the caller's, or one opened here");
            // Resolve both explicit and inherited routing inside the IMMEDIATE
            // transaction. Otherwise an archive can clear/retire the default after
            // this command reads it but before this write obtains its lock.
            let project = match &explicit_project {
                Some(name) => Some(name.clone()),
                None => get_config(tx, DEFAULT_PROJECT_KEY)?,
            };
            if let Some(name) = &project {
                require_live_project(tx, name)?;
            }
            // D213: resolved before anything is written, so a missing prerequisite
            // refuses the add without consuming a short_id. A new task has no
            // dependents, so these edges cannot close a cycle; a repeated ref is
            // one edge.
            let mut targets: Vec<Task> = Vec::new();
            for r in dep_refs {
                let t = self.resolve_ref_value_on(tx, r)?;
                if !targets.iter().any(|x| x.id == t.id) {
                    targets.push(t);
                }
            }
            let origin = match discovered_from {
                Some(r) => Some(self.resolve_ref_value_on(tx, r)?),
                None => None,
            };
            let short_id = alloc_short_id(tx)?;
            tx.execute(
                &format!(
                    "INSERT INTO tasks ({TASK_COLS}) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)"
                ),
                params![
                    id,
                    short_id,
                    title,
                    status_text,
                    priority.map(|x| x.as_str()),
                    project,
                    due,
                    scheduled,
                    wait,
                    estimate,
                    recurrence,
                    urg,
                    Option::<String>::None, // active_since
                    0i64,                   // tracked_seconds
                    1i64,                   // rev starts at 1 (this add is event #1)
                    ts,
                    ts,
                    Option::<String>::None, // completed
                    remind,
                    budget_tokens,
                    Option::<String>::None, // delivered_annotation_id
                    0i64,                   // tracked_adjustment_seconds
                ],
            )?;
            for tag in &tags {
                ensure_tag_link(tx, &id, tag)?;
            }
            let mut add_payload = json!({
                "title": title,
                "status": status_text,
                "project": project,
                "priority": priority.map(|x| x.as_str()),
                "tags": tags,
                "recurrence": recurrence.clone(),
            });
            // D238: who proposed it, for `tasqx triage`; absent when nobody said.
            if let Some(c) = &client {
                add_payload["client"] = json!(c);
            }
            insert_event(tx, Entity::Task, &id, "add", &add_payload)?;
            let added_checks = add_children(tx, &id, &ts, &checks, &targets)?;
            let noted = self.first_note(tx, short_id, annotation.as_deref(), &ts)?;
            let blocked = if targets.is_empty() {
                false
            } else {
                self.is_blocked(&id)?
            };
            // D238: the task this one was found while working on.
            if let Some(o) = &origin {
                super::graph::link_tasks(tx, &id, &o.id, "derived_from", &ts)?;
            }
            if let Some(own) = own {
                own.commit()?;
            }
            Ok::<_, ApiError>((
                short_id,
                project,
                added_checks,
                targets,
                blocked,
                origin,
                noted,
            ))
        });
        let (short_id, project, added_checks, targets, blocked, origin, noted) = written?;
        let added = Added {
            id: &id,
            short_id,
            status: status_text,
            project,
            urgency: urg,
            recurrence,
            title: &title,
            due,
            tags,
            scheduled,
        };
        let mut out = add_answer(added);
        // Additive per D56, and present only when asked for: the ids a caller
        // needs for `check.set`, and the edges that now hold the task back.
        if !added_checks.is_empty() {
            out["checks"] = json!(added_checks);
        }
        if !targets.is_empty() {
            out["depends_on"] = json!(targets.iter().map(|t| t.short_id).collect::<Vec<_>>());
            out["blocked"] = json!(blocked);
        }
        if let Some(o) = &origin {
            out["discovered_from"] = json!(o.short_id);
        }
        // D291: additive per D56, present only when a note was written.
        if let Some(n) = noted {
            out["annotation"] = n;
        }
        with_title_warning(&mut out, &title);
        out["similar"] = similar;
        out["similar_skipped"] = json!(skipped);
        Ok(out)
    }

    /// `task.add`'s refusals and similar-task read before the write lock:
    /// the landing project and every prerequisite must resolve, and the
    /// comparison (D237) is skipped inside a caller's transaction.
    fn add_precheck(
        &self,
        explicit_project: Option<&str>,
        dep_refs: &[Value],
        title: &str,
        in_outer: bool,
    ) -> Result<super::similar::SimilarRead, ApiError> {
        // D237: read before the write lock is taken, in the project the
        // transaction below resolves; a race between the two moves only the
        // warning.
        let landing = match explicit_project {
            Some(name) => Some(name.to_string()),
            None => get_config(&self.conn, DEFAULT_PROJECT_KEY)?,
        };
        // The cheap refusals first, so a doomed add pays for no comparison;
        // the transaction checks both again under its lock.
        if let Some(name) = &landing {
            require_live_project(&self.conn, name)?;
        }
        for r in dep_refs {
            self.resolve_ref_value_on(&self.conn, r)?;
        }
        // Inside a caller's transaction the write lock is already held, and
        // the comparison would run under it; `note.promote` drops the warning
        // from its answer anyway, so it is not computed there at all.
        Ok(if in_outer {
            super::similar::SimilarRead::Answered((json!([]), false))
        } else {
            self.similar_tasks_read(title, landing.as_deref(), super::similar::TASK_THRESHOLD)
        })
    }
}
