//! `tokens.recompute`: every banked task measured again, in the order it banked.

mod classify;
mod stored;
#[cfg(test)]
mod tests;
mod write;

use super::*;
use crate::attribution::{consumed_sample_ids_by_task, WindowScan};
use classify::classify_task;

impl Engine {
    // ---- tokens.recompute (D50 Decision 3: one-shot history repair) ----------

    /// Re-run log-parse attribution over the stored windows under the D50
    /// refusal rule, repairing history the pre-refusal ticks double-counted.
    ///
    /// Scope: EVERY task holding at least one `source=log-parse` measurement
    /// row — not only overlap-contested ones — processed in the order live
    /// ticks BANKED measurements: ascending rowid of the earliest
    /// `tokens.attributed` marker that RECORDED A MEASUREMENT for the task
    /// (empty found=false markers do not count — a task's first marker can be
    /// an empty one from before a reopen, and ordering on it would replay a
    /// reopened thief before the task that actually banked first), REBUILDING
    /// the identity-claim set as it goes. The full ordered pass is
    /// load-bearing: markers banked before sample ids were persisted carry no
    /// claims, so a moved-stamp theft against a pre-upgrade bank is precisely
    /// NOT window-contested — replaying history in bank order closes that
    /// upgrade window, and backfills `sample_ids` on surviving measurements'
    /// (new) markers as a side effect. A task with only empty markers keeps
    /// its earliest marker of any kind as the fallback; a row that never had
    /// a marker at all (hand-recorded via `token.add`) sorts last, by task
    /// id, so it can never displace a banked claim.
    ///
    /// Scope, amended by D188 (#817, widened #819): a done task with NO
    /// measurement other than (at most) a self-report is *also* in scope, for
    /// exactly one action — `"locate"` — which `classify_task`'s
    /// `stored`-keyed loop below never reaches (it only iterates tasks it has
    /// a LOG-PARSE row for). Self-reported or not: a task the daemon marked
    /// terminal with nothing above it (a pre-D188 binary, or a tick that
    /// found nothing) is exactly as stranded as a self-reported one, and
    /// #817's original scope only ever needed `self_reported` as a cheap way
    /// to say "done". NEVER a task already carrying an OTLP measurement,
    /// though: `rollup_measurements` only ever supersedes a *self-report*, so
    /// appending a fresh log-parse HIGH row beside a stored `otel` row would
    /// double the roll-up forever, `--apply` being append-only (#819 review).
    /// These candidates are folded into the SAME bank-ordered pass so their
    /// identity claims resolve the same way the daemon would.
    ///
    /// Per task, one of five actions, reported as
    /// `{ "task": short_id, "action", "before": {four buckets},
    ///    "after": {four buckets}|null, "reason"? }`:
    /// - `"recomputed"` — the transcript is readable and the re-derived
    ///   measurement differs FOR A CONTEST REASON (or only its shape differs:
    ///   duplicate-row collapse, sample-id backfill, confidence re-earn): the
    ///   task's log-parse rows are deleted and the recomputed row inserted
    ///   (none when the recomputed total is 0, which is how a fully-contested
    ///   window ends with `after` all zeros). ONLY CONTEST OR A TASK'S OWN
    ///   REPEATED CLAIM REMOVES TOKENS: a shrink or deletion happens on this
    ///   arm exclusively, and only when at least one of the task's samples
    ///   was contested away by ANOTHER task, or the task itself holds more
    ///   than one stored row (#81 — reopen + re-complete banked the same
    ///   window's spend twice on this one task; `WindowScan` folds every
    ///   `start`/`done` cycle into a single union window, so the recomputed
    ///   row is already the correctly-deduped total and always replaces the
    ///   duplicates, never leaves a second copy standing).
    /// - `"channel_conflict"` — the task ALSO carries a self-report row
    ///   (pre-TOCTOU-fix history; Decision 1 says one task never mixes
    ///   channels): its log-parse rows are removed outright and `after` is
    ///   `null` — the task's real spend is the self-report, which this verb
    ///   never restates.
    /// - `"downgraded"` — the transcript is missing or unreadable, OR it is
    ///   readable but re-reads to different uncontested totals (evidence
    ///   drift: a moved stamp, a truncated file, a re-emission past the
    ///   window edge — mixed drift included, so a row never silently
    ///   shrinks): the counts are kept (`after` == `before`) with
    ///   `confidence` stripped to `low`, never deleted blind.
    /// - `"unchanged"` — readable, identical, already claimed: no writes. Any
    ///   HIGH row with no explicit `transcript_path` also lands here on every
    ///   later pass, self-reported or not — that shape can only be a
    ///   D188-located row (pre-D188, HIGH required an explicit path with a
    ///   verified session), so it has no path to re-verify and is left
    ///   exactly as `locate` (or the live daemon) left it, rather than
    ///   downgraded or treated as a conflict with a self-report (D188
    ///   parity).
    /// - `"locate"` (#817, D188) — no measurement other than a self-report
    ///   existed at all: a transcript located by the task's own start/done
    ///   call carried real, uncontested spend, banked as a fresh
    ///   `source=log-parse`, `confidence=high` row (append-only — there is no
    ///   prior row to replace). Nothing located, or nothing survived the D50
    ///   refusal, is `"skipped"` instead (below), not `"locate"` with an
    ///   empty `after`.
    /// - `"skipped"` (#817) — a `locate` candidate with nothing to write:
    ///   `after` is `null` and `"reason"` names why (no correlated window, no
    ///   parser for the client, not Claude Code, no transcript located, or
    ///   the located transcript's window was empty or fully contested).
    ///
    /// Writes go per task in ONE IMMEDIATE transaction through the doors in
    /// `recompute/write.rs` (`Engine::recompute_replace` / `Engine::recompute_locate` / a
    /// confidence UPDATE) —
    /// deliberately NOT [`Engine::token_attribute`], whose
    /// `has_attributed_event` guard no-ops on every already-attributed task,
    /// which is every task this migration exists to repair. Old markers stay
    /// in the append-only log as provenance.
    ///
    /// `dry_run` (default **true** — the safe direction for the one verb in
    /// the API built to delete measurement rows) computes the identical report
    /// and writes nothing. The result also carries
    /// `{ "totals": { "before": n, "after": n } }`, the blended grand total of
    /// the scoped log-parse spend — a migration delta, not a report surface.
    pub fn token_recompute(&self, p: &Value) -> Result<Value, ApiError> {
        let dry_run = match p.get("dry_run") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(other) => {
                return Err(ApiError::bad_request(format!(
                    "`dry_run` must be a boolean, but {other} was given — omit it for the safe \
                     default (report the delta, write nothing) or send false to apply"
                )))
            }
        };

        // ONE snapshot for the whole read phase (the `store_export` rule):
        // every statement below — including the reads inside
        // `WindowScan::build` and `consumed_sample_ids_by_task`, which run on
        // this same connection — otherwise takes its own, and the apply phase
        // deletes ALL of a task's log-parse rows, so a row committed between
        // two reads could be deleted without ever having been scanned.
        // DEFERRED, never IMMEDIATE: this is a read, and it must not hold the
        // write lock for the length of a full transcript scan.
        //
        // The window this closes is the torn READ. A row that lands after
        // `read_tx.commit()` and before this run's per-task write is still
        // deleted unscanned — the price of per-task IMMEDIATE transactions,
        // which rule out holding one snapshot across the writes. The daemon
        // serializes its own attribution ticks against dispatched calls, so
        // the residue is a direct-store writer racing a recompute on purpose.
        let read_tx = self.conn.unchecked_transaction()?;

        // Every task's stored log-parse rows, oldest first per task — by `id`,
        // the UUIDv7 that is creation order, never by the `created` text (D142).
        let stored = self.stored_log_parse_rows()?;

        // The order live ticks banked these measurements in: the earliest
        // marker that RECORDED A MEASUREMENT per task, so the claim rebuild
        // replays history instead of inventing a new one. NOT the earliest
        // marker of any kind — an empty (found=false) marker from before a
        // reopen predates the bank without being one, and ordering on it
        // would replay a reopened thief before the live owner. Tasks with
        // only empty markers fall back to their earliest marker, then task
        // id. Decided in Rust, not by a payload LIKE: a substring guard over
        // JSON is unsound.
        let (first_bank, first_marker) = self.first_marker_rowids()?;
        let bank_order = |task: &String| {
            (
                first_bank
                    .get(task)
                    .or_else(|| first_marker.get(task))
                    .copied()
                    .unwrap_or(i64::MAX),
                task.clone(),
            )
        };
        // Tasks that also self-reported: Decision 1's channel-conflict set.
        let self_reported =
            self.task_ids_by_source("SELECT DISTINCT task_id FROM token_usage WHERE source = ?1")?;

        let scan = WindowScan::build(self)?;

        // D188 backfill (#817, widened #819): done tasks that hold NO
        // measurement other than (at most) a self-report — `classify_task`'s
        // `stored`-keyed loop below never sees these, since it only iterates
        // tasks it has a LOG-PARSE row for. `locate_backfill` tries the one
        // thing D50/D188 never got to for them: locating a transcript by the
        // task's own start/done call. NOT scoped to `self_reported` — a
        // task the daemon left stranded with nothing measured at all (a
        // pre-D188 binary's terminal marker, or a tick that found no
        // evidence) is exactly as much a `locate` candidate as one holding a
        // self-report, and #817's original self-report scoping never
        // actually needed the self-report itself, only "done". A task
        // already carrying an OTLP measurement is EXCLUDED even though
        // `stored` (log-parse only) never sees it either: `rollup_measurements`
        // only ever supersedes a self-report, never an `otel` row, so
        // appending a fresh log-parse HIGH row beside one would double the
        // roll-up on every later read — forever, since `--apply` never
        // deletes (#819 review, CodeRabbit finding on PR #152). Pre-filtered
        // here to a task `locate_backfill` can actually act on — correlated
        // at all, and a client mapping to the Claude Code parser — so an
        // ordinary completion with no correlation info (a human's `tasqx
        // done`, or a client this build has no parser for) never appears in
        // the report as a permanently-unactionable `skipped` row.
        let has_other_measurement =
            self.task_ids_by_source("SELECT DISTINCT task_id FROM token_usage WHERE source != ?1")?;
        let locate_candidates: HashSet<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM tasks WHERE status = 'done'")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for r in rows {
                ids.push(r?);
            }
            ids
        }
        .into_iter()
        .filter(|id| !has_other_measurement.contains(id))
        .filter(|id| !scan.falls_back_to_sessions(id))
        .filter(|id| {
            scan.client_for(id).and_then(crate::attribution::parser_for)
                == Some(crate::attribution::Parser::ClaudeCode)
        })
        .collect();

        let mut order: Vec<String> = stored
            .keys()
            .cloned()
            .chain(locate_candidates.iter().cloned())
            .collect();
        order.sort_by_key(bank_order);

        let mut short_ids: HashMap<String, i64> = HashMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT id, short_id FROM tasks")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for r in rows {
                let (id, short_id) = r?;
                if stored.contains_key(&id) || locate_candidates.contains(&id) {
                    short_ids.insert(id, short_id);
                }
            }
        }

        let banked = consumed_sample_ids_by_task(self)?;
        // The rebuilt claim set starts from every task OUTSIDE the recompute
        // scope (their banks are not re-derived here, so their claims stand);
        // in-scope tasks re-earn theirs in bank order below.
        let mut claims: HashSet<String> = banked
            .iter()
            .filter(|(task_id, _)| !stored.contains_key(*task_id))
            .flat_map(|(_, ids)| ids.iter().cloned())
            .collect();

        // The read phase is over; the per-task writes below open their own
        // IMMEDIATE transactions on this connection, so the snapshot must be
        // gone first (a commit of zero writes, i.e. a clean release).
        read_tx.commit()?;

        let mut report = Vec::new();
        let (mut total_before, mut total_after) = (0i64, 0i64);
        for task_id in &order {
            // A scoped row without a task row is impossible (FK), but a
            // migration must tolerate a strange store rather than die halfway.
            let Some(short_id) = short_ids.get(task_id).copied() else {
                continue;
            };

            let Some(rows) = stored.get(task_id) else {
                // D188 backfill (#817): no log-parse row at all — a `locate`
                // candidate, handled entirely separately from `classify_task`.
                let (entry, after_total) =
                    self.recompute_locate_one(&scan, task_id, short_id, &mut claims, dry_run)?;
                total_after = total_after.saturating_add(after_total);
                report.push(entry);
                continue;
            };

            let c = classify_task(&scan, task_id, &claims, &banked, &self_reported, rows);
            let action = c.action.as_str();
            // The ids this task holds onto contest every later task in this
            // pass, exactly as its live-tick bank would have; WHICH ids those
            // are is the classification's answer (re-earned sample ids, or the
            // banked claims a conflict/downgrade keeps consumed).
            claims.extend(c.claim_ids);
            if !dry_run {
                self.apply_recompute(task_id, c.action, rows)?;
            }

            total_before = total_before.saturating_add(c.before_total);
            total_after = total_after.saturating_add(c.after_total);
            report.push(json!({
                "task": short_id,
                "action": action,
                "before": c.before,
                "after": c.after,
            }));
        }

        Ok(json!({
            "dry_run": dry_run,
            "tasks": report,
            "totals": { "before": total_before, "after": total_after },
        }))
    }
}
