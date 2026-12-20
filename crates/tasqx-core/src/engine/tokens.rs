//! Token-accounting domain methods for Engine
//! (DESIGN.md §10, backlog #11).
//!
//! `token_usage` rows are per-task child records like annotations, with one
//! deliberate difference: recording a measurement does NOT bump the task's
//! `rev`/`modified`. See [`Engine::token_add`].

use std::collections::{HashMap, HashSet};

use rusqlite::Row;

use super::*;
use crate::attribution::{
    consumed_sample_ids_by_task, locate_backfill, recompute_measurement, WindowScan,
};
use crate::otlp::OtlpSample;
use crate::tokens::{
    require_confidence, require_source, CONFIDENCE_HIGH, CONFIDENCE_LOW, SOURCE_LOG_PARSE,
    SOURCE_OTEL, SOURCE_SELF_REPORT,
};

/// How long a buffered OTLP sample is kept before opportunistic pruning (#18).
/// The buffer is a short-lived staging area between telemetry arriving and a task
/// completing; a task is normally attributed within seconds of `task.done`, so
/// 30 days is generous headroom that still bounds the table for a daemon that
/// runs for months. Pruning runs inside every ingest, so no separate sweeper
/// thread is needed.
const OTLP_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;

/// Upper bound on the `sample_ids` array [`Engine::token_attribute`] accepts.
/// The array lands verbatim in the `tokens.attributed` event payload and is
/// re-parsed on every pending-set build, so an unbounded one becomes a
/// permanent per-tick tax on the daemon. No real transcript window approaches
/// this (the store's biggest banked window held 41 samples); anything past it
/// is a caller error, not data.
const MAX_SAMPLE_IDS: usize = 4096;

/// An `opt_u64` whose value must also fit the INTEGER column it is stored in.
/// Without the bound, a count above `i64::MAX` would fail at the SQL binding
/// and surface as `internal` — a caller mistake reported as a tasqx bug.
pub(super) fn opt_token_count(p: &Value, key: &str) -> Result<Option<i64>, ApiError> {
    match opt_u64(p, key)? {
        None => Ok(None),
        Some(n) => Ok(Some(i64::try_from(n).map_err(|_| {
            ApiError::bad_request(format!(
                "`{key}` must fit a 64-bit signed integer, but {n} was given — send at most {}",
                i64::MAX
            ))
        })?)),
    }
}

/// One validated measurement, ready to insert. The row id and `created`
/// instant are minted at write time, so two callers cannot disagree about
/// either.
pub(super) struct NewTokenUsage {
    pub(super) tool: String,
    pub(super) source: String,
    pub(super) model: Option<String>,
    pub(super) input_tokens: i64,
    pub(super) output_tokens: i64,
    pub(super) cache_read_tokens: i64,
    pub(super) cache_creation_tokens: i64,
    /// D167: one unsplit count from a reporter that cannot split it. A
    /// measurement carries either this or the four buckets, never both.
    pub(super) total_tokens: i64,
    pub(super) confidence: String,
    /// Opaque bookkeeping the caller's write door attaches — currently only
    /// `token_add`'s `idempotency_key` (#221), JSON-encoded so the column
    /// stays free-form for whatever a future write door needs. `None` for
    /// every other writer. Deliberately not part of the canonical measurement
    /// object [`record_token_usage`] returns: the frozen shape (D56) is
    /// closed, and this is transport bookkeeping, not a fact about the spend.
    pub(super) extra: Option<String>,
}

/// Insert one measurement row inside `tx` and answer the canonical
/// measurement object — the one shape `task.get`, `store.export`, the
/// snapshot loader and the event payloads all speak.
pub(super) fn record_token_usage(
    tx: &Transaction,
    task_id: &str,
    usage: &NewTokenUsage,
) -> Result<Value, ApiError> {
    // Every write door enforces the closed vocabularies (storage.rs schema
    // comment); internal callers pass the `crate::tokens` constants, so this
    // only fires on a genuinely out-of-vocabulary value.
    crate::tokens::require_source(&usage.source)?;
    crate::tokens::require_confidence(&usage.confidence)?;
    let id = crate::clock::uuid_v7().to_string();
    let created = now();
    tx.execute(
        "INSERT INTO token_usage (id, task_id, tool, source, model, input_tokens, \
         output_tokens, cache_read_tokens, cache_creation_tokens, confidence, created, extra, \
         total_tokens) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            id,
            task_id,
            usage.tool,
            usage.source,
            usage.model,
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_tokens,
            usage.cache_creation_tokens,
            usage.confidence,
            created,
            usage.extra,
            usage.total_tokens,
        ],
    )?;
    Ok(json!({
        "id": id,
        "tool": usage.tool,
        "source": usage.source,
        "model": usage.model,
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "cache_read_tokens": usage.cache_read_tokens,
        "cache_creation_tokens": usage.cache_creation_tokens,
        "total_tokens": usage.total_tokens,
        "confidence": usage.confidence,
        "created": created,
    }))
}

/// True when this task's latest completion has already been attributed — the
/// async attribution dedupe record (the `already_reminded` precedent). A task is
/// attributed only when a `tokens.attributed` event exists *after* its most
/// recent `done` (rowid strictly greater), so a reopen + re-complete (which
/// appends a fresh `done` past the old marker, the log being append-only) is
/// re-attributed instead of being suppressed by the stale marker. Takes a
/// `&Connection` so it runs on the open `Transaction` (which derefs to
/// `Connection`), letting [`Engine::token_attribute`] re-check inside its own
/// write lock.
pub(super) fn has_attributed_event(conn: &Connection, task_id: &str) -> Result<bool, ApiError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM events \
         WHERE entity_id = ?1 AND op = 'tokens.attributed' AND rowid > COALESCE( \
             (SELECT MAX(rowid) FROM events WHERE entity_id = ?1 AND op = 'done'), 0)",
        params![task_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Map a token_usage row into the canonical measurement object. `base` is the
/// column index the measurement starts at, so the grouped snapshot query
/// (which leads with `task_id`) and the per-task reader share one mapper.
pub(super) fn measurement_from_row(row: &Row, base: usize) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(base)?,
        "tool": row.get::<_, String>(base + 1)?,
        "source": row.get::<_, String>(base + 2)?,
        "model": row.get::<_, Option<String>>(base + 3)?,
        "input_tokens": row.get::<_, i64>(base + 4)?,
        "output_tokens": row.get::<_, i64>(base + 5)?,
        "cache_read_tokens": row.get::<_, i64>(base + 6)?,
        "cache_creation_tokens": row.get::<_, i64>(base + 7)?,
        "confidence": row.get::<_, String>(base + 8)?,
        "created": row.get::<_, String>(base + 9)?,
        "total_tokens": row.get::<_, i64>(base + 10)?,
    }))
}

/// The measurement column list every token_usage SELECT shares, kept in step
/// with [`measurement_from_row`] the same way `TASK_COLS` pairs with
/// `map_task_row`.
pub(super) const TOKEN_COLS: &str = "id, tool, source, model, input_tokens, output_tokens, \
     cache_read_tokens, cache_creation_tokens, confidence, created, total_tokens";

/// The `otlp_samples` column list the INSERT in `otlp_ingest` and the SELECT
/// in `otlp_samples_for_session` share, kept in step with
/// [`usage_sample_from_row`] the way [`TOKEN_COLS`] pairs with
/// [`measurement_from_row`].
const OTLP_COLS: &str = "id, session_id, tool, ts, model, input_tokens, output_tokens, \
     cache_read_tokens, cache_creation_tokens, created";

/// Map an [`OTLP_COLS`] row into the emitting tool and its usage sample.
fn usage_sample_from_row(row: &Row) -> rusqlite::Result<(String, crate::tokens::UsageSample)> {
    Ok((
        row.get::<_, String>(2)?,
        crate::tokens::UsageSample {
            id: None,
            ts: row.get::<_, String>(3)?,
            model: row.get::<_, Option<String>>(4)?,
            input_tokens: row.get::<_, i64>(5)?.max(0) as u64,
            output_tokens: row.get::<_, i64>(6)?.max(0) as u64,
            cache_read_tokens: row.get::<_, i64>(7)?.max(0) as u64,
            cache_creation_tokens: row.get::<_, i64>(8)?.max(0) as u64,
        },
    ))
}

/// One stored log-parse measurement row, as [`Engine::token_recompute`] reads
/// it back for the before/after report and the unchanged check. Carries its
/// own `id` (#220) so the `channel_conflict` and `downgraded` write arms —
/// neither of which mints a fresh measurement row — can still name exactly
/// which row they touched in the audit event, the way the `recomputed` arm's
/// freshly-inserted row always could.
struct StoredLogParse {
    id: String,
    tool: String,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_creation: i64,
    confidence: String,
}

impl StoredLogParse {
    /// Map a [`TOKEN_COLS`] row starting at column `base`, the way
    /// [`measurement_from_row`] does.
    fn from_row(row: &Row, base: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(base)?,
            tool: row.get(base + 1)?,
            input: row.get(base + 4)?,
            output: row.get(base + 5)?,
            cache_read: row.get(base + 6)?,
            cache_creation: row.get(base + 7)?,
            confidence: row.get(base + 8)?,
        })
    }
}

/// The previous state of every row a `channel_conflict` or `downgraded` write
/// is about to touch — the id, the confidence it carried, and its counts —
/// so the `tokens.attributed` marker that write appends is not the one place
/// in the store that forgets what it changed (#220). The `recomputed` arm
/// needs none of this: it already records the fresh row's own id and totals.
fn removed_measurements(rows: &[StoredLogParse]) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            json!({
                "id": r.id,
                "tool": r.tool,
                "confidence": r.confidence,
                "input_tokens": r.input,
                "output_tokens": r.output,
                "cache_read_tokens": r.cache_read,
                "cache_creation_tokens": r.cache_creation,
            })
        })
        .collect()
}

/// Whether one `tokens.attributed` marker payload recorded a MEASUREMENT —
/// the bank instant [`Engine::token_recompute`]'s replay orders on — as
/// opposed to an empty (found=false) `{"samples": 0}` marker or a recompute
/// downgrade note. Every current banking shape carries the measurement row id
/// in `measurement`; older shapes at least carried non-zero `totals`, so both
/// spellings count.
fn marker_banked_measurement(payload: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(payload) else {
        return false;
    };
    if v.get("measurement").is_some_and(|m| !m.is_null()) {
        return true;
    }
    v.get("totals").is_some_and(|t| {
        [
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
        ]
        .iter()
        .any(|k| t.get(k).and_then(Value::as_i64).unwrap_or(0) > 0)
    })
}

/// The `token_usage.extra` value one `token_add` idempotency key encodes to
/// (#221). JSON-wrapped, not the bare key, so the free-form `extra` column
/// stays extensible for whatever a later write door needs beside this one
/// without the two ever colliding on a bare string.
fn idempotency_extra(key: &str) -> String {
    json!({ "idempotency_key": key }).to_string()
}

/// A `TokenTotals` bucket (`u64`) clamped into the `i64` column it is stored
/// in — the same saturating cast `classify_task`'s own `clamp` closure
/// applies to a `RecomputedMeasurement`'s totals, factored out so the D188
/// backfill path (`token_recompute`'s `locate` arm) does not repeat it.
fn clamp_u64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// The four-bucket object the recompute report speaks — the same four keys as
/// a measurement row, never a blended total (D48).
pub(super) fn buckets(input: i64, output: i64, cache_read: i64, cache_creation: i64) -> Value {
    json!({
        "input_tokens": input,
        "output_tokens": output,
        "cache_read_tokens": cache_read,
        "cache_creation_tokens": cache_creation,
    })
}

/// Sum one task's raw measurements (the shape [`measurement_from_row`]
/// returns) into a [`crate::tokens::TokenTotals`] — the roll-up `task.list`'s
/// `tokens` field and `-tokens` sort key both need (#215), and the same shape
/// `report.summary` already sums across many tasks. Saturating, like every
/// other roll-up here.
pub(super) fn measurement_totals(measurements: &[Value]) -> crate::tokens::TokenTotals {
    let mut totals = crate::tokens::TokenTotals::default();
    for m in rollup_measurements(measurements) {
        let get = |k: &str| m.get(k).and_then(Value::as_i64).unwrap_or(0) as u64;
        totals.input = totals.input.saturating_add(get("input_tokens"));
        totals.output = totals.output.saturating_add(get("output_tokens"));
        totals.cache_read = totals.cache_read.saturating_add(get("cache_read_tokens"));
        totals.cache_creation = totals
            .cache_creation
            .saturating_add(get("cache_creation_tokens"));
        totals.unsplit = totals.unsplit.saturating_add(get("total_tokens"));
    }
    totals
}

/// D188: a task can carry more than one measurement now that a located or
/// session-verified transcript supersedes a self-report rather than replacing
/// it — rows are never rewritten, so the superseded one stays for audit
/// (`task.get`'s `tokens` list, unfiltered, still shows both). Every ROLL-UP
/// must not sum them together, or a task with both a self-report and its
/// superseding transcript would count its own spend twice. This is the one
/// place that rule lives: `measurement_totals` (the `task.list`/`-tokens` and
/// `task.get` budget-hint totals), `report.summary`, `report.outcomes`
/// (D139's gauge and its cost buckets) all filter through this before
/// summing.
///
/// The rule: when the task (`measurements` is one task's rows) carries any
/// HIGH-confidence row whose source is not a self-report, its self-report
/// rows are dropped; everything else sums. Only a self-report is ever
/// superseded — two self-reports, or a reopened task's HIGH located cycle
/// beside a LOW discovery cycle, are separate spend and all count.
pub(super) fn rollup_measurements(measurements: &[Value]) -> Vec<&Value> {
    // D32: a variable key, not a literal `.get("confidence")` chain — the
    // engine-wide lint bans the literal shape because it cannot tell "absent"
    // from "wrong type"; see `report_summary`'s `str_field` for the same
    // pattern over the same field.
    fn str_field<'a>(m: &'a Value, key: &str) -> Option<&'a str> {
        m.get(key).and_then(Value::as_str)
    }
    let is_self_report = |m: &Value| str_field(m, "source") == Some(SOURCE_SELF_REPORT);
    let superseded = measurements
        .iter()
        .any(|m| !is_self_report(m) && str_field(m, "confidence") == Some(CONFIDENCE_HIGH));
    measurements
        .iter()
        .filter(|m| !(superseded && is_self_report(m)))
        .collect()
}

/// Render a rolled-up [`crate::tokens::TokenTotals`] as the same four-bucket
/// object [`buckets`] renders for the recompute report — never a blended
/// total (D48). This is `task.list`'s `tokens` projection field, and it
/// carries the D167 unsplit count beside the four as `total_tokens`, the same
/// key a measurement row uses.
pub(super) fn bucket_json(totals: &crate::tokens::TokenTotals) -> Value {
    let mut v = buckets(
        totals.input as i64,
        totals.output as i64,
        totals.cache_read as i64,
        totals.cache_creation as i64,
    );
    v["total_tokens"] = json!(totals.unsplit as i64);
    v
}

/// D167: a measurement is either one unsplit `total_tokens` or the four
/// buckets. Both at once would be two answers to one question, and nothing in
/// the store could say which a report should believe.
pub(super) fn refuse_total_beside_split(
    total: Option<i64>,
    split: [Option<i64>; 4],
) -> Result<(), ApiError> {
    if total.is_some() && split.iter().any(Option::is_some) {
        return Err(ApiError::bad_request(
            "`total_tokens` is the unsplit count for a reporter that cannot split it — send \
             either `total_tokens` alone or the split counts (`input_tokens`, `output_tokens`, \
             `cache_read_tokens`, `cache_creation_tokens`), not both (D167)",
        ));
    }
    Ok(())
}

/// A task id mapped to one `events` rowid.
type RowidByTask = HashMap<String, i64>;

impl Engine {
    // ---- token.add -----------------------------------------------------------

    /// Record one AI token measurement against a task.
    ///
    /// Deliberately does NOT bump the task's `rev` or `modified` — the
    /// `reminder_fire` precedent. A measurement is a fact about tokens already
    /// spent, not an edit to the task, and the writers of the later phases run
    /// *asynchronously after* completion (daemon attribution, OTLP receiver):
    /// a rev bump from one of those would spuriously break a client's
    /// `expected_rev` on a task the client never touched.
    pub fn token_add(&self, p: &Value) -> Result<Value, ApiError> {
        // D167: every missing required field in one refusal, `ref` first so
        // the list reads in the order every other task verb names them. One
        // per round trip taught a caller building the envelope by hand its
        // four required fields in four failed calls.
        require_all(p, &["ref", "tool", "source", "confidence"])?;
        let _ = ref_param(p)?;
        let source = req_str(p, "source")?;
        require_source(&source)?;
        let confidence = req_str(p, "confidence")?;
        require_confidence(&confidence)?;
        // #216 / D50: confidence describes verifiability, not preference — an
        // unverified claim does not become more checkable by being preferred,
        // and the trust hierarchy lives in `source`. The done-time self-report
        // path (`task.done`) never exposes `confidence` at all and forces
        // `medium` unconditionally; a self-report through this door must not
        // reach a trust tier that path can never claim. `medium` and `low`
        // stay open — a caller marking its own estimate as LESS trustworthy
        // than the default is not the inversion this refuses.
        if source == SOURCE_SELF_REPORT && confidence == CONFIDENCE_HIGH {
            return Err(ApiError::bad_request(
                "a self-report cannot claim confidence \"high\" — confidence describes \
                 verifiability, not preference, and an unverified claim is not made more \
                 checkable by being preferred (D50); send \"medium\" or \"low\""
                    .to_string(),
            ));
        }
        // #221: an optional caller-supplied idempotency key. Any MCP or HTTP
        // timeout the client retries otherwise doubles the ticket's recorded
        // cost, silently and with no way to remove either row — the
        // self-report twin of the OTLP replay this same finding named on the
        // telemetry side.
        let idempotency_key = opt_str_nonempty(p, "idempotency_key")?;
        let extra = idempotency_key.as_deref().map(idempotency_extra);
        let total_tokens = opt_token_count(p, "total_tokens")?;
        refuse_total_beside_split(
            total_tokens,
            [
                opt_token_count(p, "input_tokens")?,
                opt_token_count(p, "output_tokens")?,
                opt_token_count(p, "cache_read_tokens")?,
                opt_token_count(p, "cache_creation_tokens")?,
            ],
        )?;
        let usage = NewTokenUsage {
            tool: req_str(p, "tool")?,
            source,
            model: opt_str_nonempty(p, "model")?,
            input_tokens: opt_token_count(p, "input_tokens")?.unwrap_or(0),
            output_tokens: opt_token_count(p, "output_tokens")?.unwrap_or(0),
            cache_read_tokens: opt_token_count(p, "cache_read_tokens")?.unwrap_or(0),
            cache_creation_tokens: opt_token_count(p, "cache_creation_tokens")?.unwrap_or(0),
            total_tokens: total_tokens.unwrap_or(0),
            confidence,
            extra,
        };

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // #221: a replay of the SAME idempotency key on the SAME task returns
        // the measurement that key already banked, unchanged — ahead of the
        // #208 check below, deliberately: the write this call would have made
        // already happened, so nothing about the store's current state (an
        // attribution that ran since, say) changes what a repeat of a past
        // success should answer.
        if let Some(marker) = &usage.extra {
            if let Some(existing) = tx
                .query_row(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM token_usage WHERE task_id = ?1 AND extra = ?2 \
                         LIMIT 1"
                    ),
                    params![task.id, marker],
                    |r| measurement_from_row(r, 0),
                )
                .optional()?
            {
                return Ok(json!({ "short_id": task.short_id, "measurement": existing }));
            }
        }

        // #208 / D50, amended by D188: "one task never mixes channels" no
        // longer means "never two rows" — it means every roll-up drops a
        // self-report a HIGH row superseded (`rollup_measurements`). A HIGH existing
        // measurement (a located or session-verified transcript, or OTLP) is
        // never outranked by a self-report, so the self-report landing beside
        // it cannot double the ledger and is allowed through, kept for audit.
        // A non-HIGH existing measurement — a low-confidence discovery guess —
        // is still refused: THAT one really would have nothing above it and
        // would be silently doubled. Gated on `has_attributed_event` (not
        // merely "does a non-self-report row exist"): an empty
        // `tokens.attributed` marker — unknown client, or a window that
        // turned out to hold nothing — records no row, so there is nothing
        // for a self-report to conflict with.
        if usage.source == SOURCE_SELF_REPORT && has_attributed_event(&tx, &task.id)? {
            if let Some(existing) = tx
                .query_row(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM token_usage \
                         WHERE task_id = ?1 AND source != ?2 ORDER BY id LIMIT 1"
                    ),
                    params![task.id, SOURCE_SELF_REPORT],
                    |r| measurement_from_row(r, 0),
                )
                .optional()?
            {
                let existing_source = existing["source"].as_str().unwrap_or_default();
                let (input, output) = (&existing["input_tokens"], &existing["output_tokens"]);
                let (cache_read, cache_creation) = (
                    &existing["cache_read_tokens"],
                    &existing["cache_creation_tokens"],
                );
                if existing["confidence"] != CONFIDENCE_HIGH {
                    return Err(ApiError::conflict(format!(
                        "task already carries a {existing_source} measurement from the \
                         automated attribution pipeline ({input} in / {output} out / \
                         {cache_read} cacheR / {cache_creation} cacheW tokens) — a self-report \
                         here would double the ledger; use `tokens.recompute` or remove the \
                         existing measurement first"
                    )));
                }
            }
        }

        let measurement = record_token_usage(&tx, &task.id, &usage)?;
        insert_event(&tx, Entity::Task, &task.id, "token.add", &measurement)?;
        tx.commit()?;

        Ok(json!({ "short_id": task.short_id, "measurement": measurement }))
    }

    // ---- token.remove (#210: the correction path token.add never had) --------

    /// Delete one measurement by id, echoing what is gone.
    ///
    /// The corrective half of `token.add`, absent until now: a self-report has
    /// no negative-count offset (`input_tokens`/`output_tokens`/… all refuse a
    /// value below zero), `tokens.recompute` explicitly never touches a
    /// self-report or OTLP row (D50) — only `source=log-parse` — and `token.add`
    /// only ever appends. So a mis-scaled count, a retry, or a double-report
    /// was permanent in every roll-up on every surface, forever.
    ///
    /// Bare `measurement_id`, no `ref`: a measurement id is already globally
    /// unique, the same shape `memory.remove` takes over `docs` instead of
    /// `token_usage`. Refuses `not_found` (exit 4) naming the id when it does
    /// not resolve, like every other by-id lookup this engine answers.
    ///
    /// The event carries the FULL removed measurement, not just its id —
    /// compare `memory.remove`, whose event holds neither and so can never be
    /// undone (`engine/undo.rs`'s own `memory.remove` entry). Even so,
    /// `token.remove` is not in `undo::UNDOABLE_OPS`: replaying this payload
    /// back in would mint a NEW row with a NEW id and a NEW `created` stamp —
    /// a fresh `token.add` in every way that matters, not the exact inverse
    /// undo promises everywhere else in that closed set. An operator who
    /// removed the wrong measurement re-adds the right one with `token.add`;
    /// this event's payload is what tells them what that was.
    pub fn token_remove(&self, p: &Value) -> Result<Value, ApiError> {
        let measurement_id = req_str(p, "measurement_id")?;

        let tx = self.begin_mutation()?;
        let found: Option<(Value, String)> = tx
            .query_row(
                // `task_id` leads, as in the snapshot query, so the column
                // list can grow without moving it.
                &format!("SELECT task_id, {TOKEN_COLS} FROM token_usage WHERE id = ?1"),
                params![measurement_id],
                |r| {
                    let measurement = measurement_from_row(r, 1)?;
                    let task_id: String = r.get(0)?;
                    Ok((measurement, task_id))
                },
            )
            .optional()?;
        let Some((measurement, task_id)) = found else {
            return Err(ApiError::not_found(
                format!("no token measurement with id {measurement_id}"),
                None,
            ));
        };
        tx.execute(
            "DELETE FROM token_usage WHERE id = ?1",
            params![measurement_id],
        )?;
        let short_id: i64 = tx.query_row(
            "SELECT short_id FROM tasks WHERE id = ?1",
            params![task_id],
            |r| r.get(0),
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task_id,
            "token.remove",
            &json!({ "removed": measurement }),
        )?;
        tx.commit()?;

        Ok(json!({ "short_id": short_id, "removed": measurement }))
    }

    // ---- token.attribute (async attribution engine, #17) --------------------

    /// Idempotently record the tokens the async attribution engine reconstructed
    /// for one completed task, and mark the task attributed.
    ///
    /// Shaped like `scheduler::fire_one` and the reminder precedent: the dedupe
    /// record is an event (`tokens.attributed`), re-checked INSIDE this IMMEDIATE
    /// transaction so a restart, a racing tick, or a redelivery all converge on
    /// exactly one attribution per task. Like `reminder_fire` / `token_add` it
    /// does NOT bump the task's `rev`/`modified` — attribution runs
    /// asynchronously after completion and must never break a client's
    /// `expected_rev` on a task the client never touched.
    ///
    /// Exactly one event is written per call (the one-event-per-mutation
    /// invariant). A `token_usage` measurement row is inserted ONLY when real
    /// spend was found (total > 0); an unknown-client or empty-window task still
    /// gets the marker so it terminates and never re-enters the pending set. The
    /// heavy transcript parse happens in `crate::attribution`, off this lock and
    /// before this call.
    ///
    /// Returns `true` when this call performed the attribution, `false` when it
    /// was already attributed (the idempotent no-op path).
    pub fn token_attribute(&self, p: &Value) -> Result<bool, ApiError> {
        // `ref` first, so an empty call is refused over the same field every
        // other task verb names first.
        let _ = ref_param(p)?;
        let source = req_str(p, "source")?;
        require_source(&source)?;
        let confidence = req_str(p, "confidence")?;
        require_confidence(&confidence)?;
        let tool = req_str(p, "tool")?;
        // #213: the model every sample this measurement consumed agreed on,
        // when [`crate::attribution::attribute_one`] found one — the only
        // field that can ever turn four counts into money, and previously
        // discarded at this exact write site regardless of what the caller
        // computed.
        let model = opt_str_nonempty(p, "model")?;
        let samples = opt_u64(p, "samples")?.unwrap_or(0);
        // The identities of the samples this measurement consumed, when the
        // parser had any (Claude Code message ids). Persisted in the marker
        // payload so later ticks can refuse a consumed sample by id even after
        // a streamed re-emission moves its re-parsed timestamp across a window
        // edge (banked decisions are final; stamps are not).
        //
        // Read through the typed layer (D32), not `p.get(…).and_then(as_array)`.
        // The raw accessor maps a present-but-wrong-typed value onto the same
        // `None` as an absent one, so `sample_ids: "msg-1"` — or an array with a
        // number in it, which the old `filter_map(as_str)` dropped silently —
        // banked the measurement with no ids at all and answered ok. The whole
        // point of persisting them is refusing a re-emitted sample later; ids
        // that vanish on the way in take that refusal with them, and nothing
        // downstream can tell the difference between "the parser had none" and
        // "the caller sent them wrong".
        let sample_ids = opt_str_array(p, "sample_ids")?;
        if sample_ids.len() > MAX_SAMPLE_IDS {
            return Err(ApiError::bad_request(format!(
                "`sample_ids` holds {} entries — send at most {MAX_SAMPLE_IDS} \
                 (no real transcript window approaches that many samples)",
                sample_ids.len()
            )));
        }
        let input = opt_token_count(p, "input_tokens")?.unwrap_or(0);
        let output = opt_token_count(p, "output_tokens")?.unwrap_or(0);
        let cache_read = opt_token_count(p, "cache_read_tokens")?.unwrap_or(0);
        let cache_creation = opt_token_count(p, "cache_creation_tokens")?.unwrap_or(0);
        let total = input
            .saturating_add(output)
            .saturating_add(cache_read)
            .saturating_add(cache_creation);

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // Idempotency: a prior tick may already have attributed this task
        // (catch-up scans re-see everything). Re-check inside the write lock so
        // two racing daemons cannot both write a marker.
        if has_attributed_event(&tx, &task.id)? {
            return Ok(false);
        }

        // TOCTOU guard for "one task never mixes channels" (D50), narrowed by
        // D188: the pending set captured `self_reported` under an earlier
        // lock, and the tick then parsed the transcript UNLOCKED — a
        // self-report landing via `token.add` in that gap would otherwise be
        // joined by a log-parse row for the identical spend. A HIGH-confidence
        // measurement is exempt: it is a transcript located by, or verified
        // against, this task's own call, so it supersedes the self-report
        // rather than duplicating it, and every roll-up counts only the
        // higher tier. Anything less than HIGH still suppresses the insert —
        // the self-report stays authoritative, and the terminating marker is
        // written either way: the task IS measured, by one of the two.
        let self_reported_meanwhile =
            source == SOURCE_LOG_PARSE && confidence != CONFIDENCE_HIGH && {
                let n: i64 = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM token_usage \
                     WHERE task_id = ?1 AND source = ?2 LIMIT 1)",
                    params![task.id, SOURCE_SELF_REPORT],
                    |r| r.get(0),
                )?;
                n > 0
            };

        // A measurement row only when there is real spend to record; otherwise
        // just the marker. Either way, exactly one event.
        let payload = if total > 0 && !self_reported_meanwhile {
            let usage = NewTokenUsage {
                tool: tool.clone(),
                source: source.clone(),
                model: model.clone(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_creation_tokens: cache_creation,
                total_tokens: 0,
                confidence: confidence.clone(),
                extra: None,
            };
            let measurement = record_token_usage(&tx, &task.id, &usage)?;
            let mut payload = json!({
                "source": source,
                "tool": tool,
                "confidence": confidence,
                "samples": samples,
                "totals": {
                    "input_tokens": input,
                    "output_tokens": output,
                    "cache_read_tokens": cache_read,
                    "cache_creation_tokens": cache_creation,
                },
                "measurement": measurement.get("id").cloned().unwrap_or(Value::Null),
            });
            // Only when banking a measurement, and only when there are ids to
            // record: an empty array would say "consumed nothing" as loudly as
            // omission, and every payload byte lives in the event log forever.
            if !sample_ids.is_empty() {
                payload["sample_ids"] = json!(sample_ids);
            }
            payload
        } else {
            json!({ "samples": 0 })
        };
        insert_event(&tx, Entity::Task, &task.id, "tokens.attributed", &payload)?;
        tx.commit()?;

        Ok(true)
    }

    // ---- otlp buffer (local OTLP receiver, #18) ------------------------------

    /// Buffer raw per-request OTLP samples received over the opt-in telemetry
    /// channel (#18). These are NOT attributed to any task yet — they are matched
    /// to a task later by `session_id` + time window — so unlike every other
    /// mutation here there is deliberately **no** task event and **no** `rev`
    /// bump: nothing about a task changed, only the staging buffer grew. The
    /// IMMEDIATE transaction is still taken to serialize the write and to fold the
    /// opportunistic retention prune into the same commit; there is no entity to
    /// read-back because a raw append correlates to no task.
    ///
    /// Returns the number of rows actually inserted — which, since #221, can
    /// be fewer than `samples.len()` when the batch replays a record already
    /// buffered.
    pub(crate) fn otlp_ingest(&self, samples: &[OtlpSample]) -> Result<usize, ApiError> {
        if samples.is_empty() {
            return Ok(0);
        }
        let created = now();
        let tx = self.begin_mutation()?;
        let mut inserted = 0usize;
        for s in samples {
            // Client-supplied counts can exceed i64 in theory; clamp rather than
            // fail the whole export on one absurd row (the export is best-effort).
            let clamp = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
            let input = clamp(s.sample.input_tokens);
            let output = clamp(s.sample.output_tokens);
            let cache_read = clamp(s.sample.cache_read_tokens);
            let cache_creation = clamp(s.sample.cache_creation_tokens);
            // #221: the row's id is derived from the record's own natural
            // identity (timestamp + session + tool + the four counts) rather
            // than minted fresh, so a replayed export — which the module's
            // own header notes is a KNOWN condition ("/v1/metrics answers 200
            // so an exporter configured for both does not retry-storm") —
            // computes the SAME id and `INSERT OR IGNORE` makes the replay
            // free instead of a second row. Two samples that genuinely differ
            // in even one count are different spends and get different ids;
            // model is deliberately excluded from the key, matching the
            // suggested natural key, since it never varies for one physical
            // request the way a retried export's counts do not either.
            let natural_key = format!(
                "{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}",
                s.session_id.as_deref().unwrap_or(""),
                s.tool,
                s.sample.ts,
                input,
                output,
                cache_read,
                cache_creation,
            );
            let id = Uuid::new_v5(&Uuid::NAMESPACE_URL, natural_key.as_bytes()).to_string();
            let rows = tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO otlp_samples ({OTLP_COLS}) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
                ),
                params![
                    id,
                    s.session_id,
                    s.tool,
                    s.sample.ts,
                    s.sample.model,
                    input,
                    output,
                    cache_read,
                    cache_creation,
                    created,
                ],
            )?;
            inserted += rows;
        }
        // Opportunistic retention prune, in the same transaction. An unresolvable
        // cutoff (clock underflow) yields "" and deletes nothing — never a panic.
        let cutoff = crate::clock::now()
            .checked_sub(jiff::SignedDuration::from_secs(OTLP_RETENTION_SECS))
            .map(|t| t.to_string())
            .unwrap_or_default();
        tx.execute(
            "DELETE FROM otlp_samples WHERE created < ?1",
            params![cutoff],
        )?;
        tx.commit()?;
        Ok(inserted)
    }

    /// Buffered OTLP samples for one session, oldest first, with the tool that
    /// emitted the first of them. Read during the attribution pending-set build
    /// (a cheap indexed query, safe under the short engine lock) so the compute
    /// step can prefer telemetry over log-parsing without any file I/O. An empty
    /// or missing session id never matches, so it returns nothing.
    pub(crate) fn otlp_samples_for_session(
        &self,
        session_id: &str,
    ) -> Result<(Vec<crate::tokens::UsageSample>, Option<String>), ApiError> {
        if session_id.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {OTLP_COLS} FROM otlp_samples WHERE session_id = ?1 ORDER BY ts, id"
        ))?;
        let rows = stmt.query_map(params![session_id], usage_sample_from_row)?;
        let mut samples = Vec::new();
        let mut tool = None;
        for r in rows {
            let (t, s) = r?;
            if tool.is_none() {
                tool = Some(t);
            }
            samples.push(s);
        }
        Ok((samples, tool))
    }

    /// `otlp.status` (#222): the only surface that answers "is telemetry
    /// reaching tasqx" — before this, the answer required opening the SQLite
    /// file directly. `received` is every buffered row still inside the
    /// `OTLP_RETENTION_SECS` window; `attributed` is how many of those turned
    /// into a `source=otel` measurement; `orphaned` is the rest — rows nothing
    /// will ever attribute (no session id, a contested window, or a task that
    /// never completed) and that the retention prune is the only thing that
    /// will eventually clear. `last_seen` is the newest sample's timestamp, or
    /// `None` on an empty buffer, so a misconfigured exporter that stopped
    /// sending is visible as a stale clock rather than silence indistinguishable
    /// from "never configured".
    ///
    /// `orphaned` is `received.saturating_sub(attributed)` rather than a second
    /// query some other way to reconcile the two counts: `otlp_samples` and
    /// `token_usage` are never joined (a sample carries no `task_id`, see the
    /// schema comment in storage.rs), so there is no query that could count
    /// "this specific sample was attributed" — only how many of each exist.
    pub fn otlp_status(&self) -> Result<Value, ApiError> {
        let received: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM otlp_samples", [], |r| r.get(0))?;
        let attributed: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM token_usage WHERE source = ?1",
            params![SOURCE_OTEL],
            |r| r.get(0),
        )?;
        let last_seen: Option<String> =
            self.conn
                .query_row("SELECT MAX(ts) FROM otlp_samples", [], |r| r.get(0))?;
        Ok(json!({
            "received": received,
            "attributed": attributed,
            "orphaned": received.saturating_sub(attributed),
            "last_seen": last_seen,
        }))
    }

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
    /// Writes go per task in ONE IMMEDIATE transaction through this module's
    /// own doors (`Engine::recompute_replace` / `Engine::recompute_locate` / a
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

    /// Every task's stored log-parse rows, oldest first per task — by `id`,
    /// the UUIDv7 that is creation order, never by the `created` text (D142).
    fn stored_log_parse_rows(&self) -> Result<HashMap<String, Vec<StoredLogParse>>, ApiError> {
        let mut stored: HashMap<String, Vec<StoredLogParse>> = HashMap::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT task_id, {TOKEN_COLS} FROM token_usage \
                 WHERE source = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![SOURCE_LOG_PARSE], |r| {
            Ok((r.get::<_, String>(0)?, StoredLogParse::from_row(r, 1)?))
        })?;
        for r in rows {
            let (task_id, row) = r?;
            stored.entry(task_id).or_default().push(row);
        }
        Ok(stored)
    }

    /// Per task, the rowid of the earliest `tokens.attributed` marker that
    /// banked a measurement, and of the earliest marker of any kind.
    fn first_marker_rowids(&self) -> Result<(RowidByTask, RowidByTask), ApiError> {
        let mut first_bank: HashMap<String, i64> = HashMap::new();
        let mut first_marker: HashMap<String, i64> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT entity_id, rowid, payload FROM events \
             WHERE op = 'tokens.attributed' ORDER BY rowid",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for r in rows {
            let (task_id, rowid, payload) = r?;
            first_marker.entry(task_id.clone()).or_insert(rowid);
            if payload.as_deref().is_some_and(marker_banked_measurement) {
                first_bank.entry(task_id).or_insert(rowid);
            }
        }
        Ok((first_bank, first_marker))
    }

    /// The distinct `task_id`s `sql` selects with the self-report source as
    /// its `?1`.
    fn task_ids_by_source(&self, sql: &str) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![SOURCE_SELF_REPORT], |r| r.get::<_, String>(0))?;
        let mut ids = HashSet::new();
        for r in rows {
            ids.insert(r?);
        }
        Ok(ids)
    }

    /// One D188 `locate` candidate of [`Self::token_recompute`]: its report
    /// entry and the spend it adds to the `after` total. A located window's
    /// sample ids join `claims`, and are written unless `dry_run`.
    fn recompute_locate_one(
        &self,
        scan: &WindowScan,
        task_id: &str,
        short_id: i64,
        claims: &mut HashSet<String>,
        dry_run: bool,
    ) -> Result<(Value, i64), ApiError> {
        match locate_backfill(scan, task_id, &short_id.to_string(), claims) {
            Ok(rc) => {
                let usage = NewTokenUsage {
                    tool: rc.tool.clone().unwrap_or_default(),
                    source: SOURCE_LOG_PARSE.to_string(),
                    model: None,
                    input_tokens: clamp_u64(rc.totals.input),
                    output_tokens: clamp_u64(rc.totals.output),
                    cache_read_tokens: clamp_u64(rc.totals.cache_read),
                    cache_creation_tokens: clamp_u64(rc.totals.cache_creation),
                    total_tokens: 0,
                    confidence: CONFIDENCE_HIGH.to_string(),
                    extra: None,
                };
                let after = buckets(
                    usage.input_tokens,
                    usage.output_tokens,
                    usage.cache_read_tokens,
                    usage.cache_creation_tokens,
                );
                let after_total = usage
                    .input_tokens
                    .saturating_add(usage.output_tokens)
                    .saturating_add(usage.cache_read_tokens)
                    .saturating_add(usage.cache_creation_tokens);
                // Re-earned ids contest every later task in this pass,
                // exactly like a `classify_task` recompute's.
                claims.extend(rc.sample_ids.iter().cloned());
                if !dry_run {
                    self.recompute_locate(task_id, &usage, rc.samples, &rc.sample_ids)?;
                }
                let entry = json!({
                    "task": short_id,
                    "action": "locate",
                    "before": buckets(0, 0, 0, 0),
                    "after": after,
                });
                Ok((entry, after_total))
            }
            Err(reason) => {
                let entry = json!({
                    "task": short_id,
                    "action": "skipped",
                    "before": buckets(0, 0, 0, 0),
                    "after": Value::Null,
                    "reason": reason,
                });
                Ok((entry, 0))
            }
        }
    }

    /// Write one classified task's recompute through this module's own doors.
    fn apply_recompute(
        &self,
        task_id: &str,
        action: RecomputeAction,
        rows: &[StoredLogParse],
    ) -> Result<(), ApiError> {
        match action {
            RecomputeAction::ChannelConflict => {
                self.recompute_replace(
                    task_id,
                    "channel_conflict",
                    None,
                    0,
                    &[],
                    &removed_measurements(rows),
                )?;
            }
            RecomputeAction::Recomputed {
                usage,
                samples,
                sample_ids,
            } => {
                self.recompute_replace(task_id, "recomputed", usage, samples, &sample_ids, &[])?;
            }
            RecomputeAction::Unchanged => {}
            RecomputeAction::Downgraded => {
                self.recompute_downgrade(task_id, &removed_measurements(rows))?;
            }
        }
        Ok(())
    }

    /// The recompute's row-replacing write door: inside ONE IMMEDIATE
    /// transaction, delete the task's log-parse rows, insert the recomputed
    /// survivor (when there is one), and append the recompute's
    /// `tokens.attributed` marker — the mutation's one event, carrying the
    /// recomputed `sample_ids` so pre-upgrade claims are backfilled. The old
    /// marker stays in the append-only log as provenance. Deliberately NOT
    /// [`Engine::token_attribute`]: that door's idempotency guard no-ops on
    /// every already-attributed task, and its one-event shape belongs to the
    /// live tick.
    ///
    /// `removed` (#220) is the pre-image of the rows this call is about to
    /// delete with no replacement — the `channel_conflict` arm's own case,
    /// since a fresh `usage` already answers the same question on the
    /// `recomputed` arm. Empty there, so its payload is unchanged.
    fn recompute_replace(
        &self,
        task_id: &str,
        action: &str,
        usage: Option<NewTokenUsage>,
        samples: usize,
        sample_ids: &[String],
        removed: &[Value],
    ) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        tx.execute(
            "DELETE FROM token_usage WHERE task_id = ?1 AND source = ?2",
            params![task_id, SOURCE_LOG_PARSE],
        )?;
        let mut payload = json!({ "recompute": true, "action": action, "samples": samples });
        if let Some(usage) = &usage {
            let measurement = record_token_usage(&tx, task_id, usage)?;
            payload["source"] = json!(usage.source);
            payload["tool"] = json!(usage.tool);
            payload["confidence"] = json!(usage.confidence);
            payload["totals"] = json!({
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cache_read_tokens": usage.cache_read_tokens,
                "cache_creation_tokens": usage.cache_creation_tokens,
            });
            payload["measurement"] = measurement.get("id").cloned().unwrap_or(Value::Null);
        }
        if !sample_ids.is_empty() {
            payload["sample_ids"] = json!(sample_ids);
        }
        if !removed.is_empty() {
            payload["measurements"] = json!(removed);
        }
        insert_event(&tx, Entity::Task, task_id, "tokens.attributed", &payload)?;
        tx.commit()
    }

    /// The D188 backfill's write door (#817): insert the located `HIGH`
    /// measurement and append its own `tokens.attributed` marker, in one
    /// IMMEDIATE transaction. Unlike [`Engine::recompute_replace`] this never
    /// deletes: a `locate` candidate carries no log-parse row of its own by
    /// construction (`token_recompute` only calls this for a task absent from
    /// `stored`), so there is nothing to replace — only append. The task's
    /// self-report row is untouched, kept for audit exactly as D188 already
    /// keeps a superseded self-report on the live path.
    fn recompute_locate(
        &self,
        task_id: &str,
        usage: &NewTokenUsage,
        samples: usize,
        sample_ids: &[String],
    ) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        let measurement = record_token_usage(&tx, task_id, usage)?;
        let mut payload = json!({
            "recompute": true,
            "action": "locate",
            "samples": samples,
            "source": usage.source,
            "tool": usage.tool,
            "confidence": usage.confidence,
            "totals": {
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cache_read_tokens": usage.cache_read_tokens,
                "cache_creation_tokens": usage.cache_creation_tokens,
            },
            "measurement": measurement.get("id").cloned().unwrap_or(Value::Null),
        });
        if !sample_ids.is_empty() {
            payload["sample_ids"] = json!(sample_ids);
        }
        insert_event(&tx, Entity::Task, task_id, "tokens.attributed", &payload)?;
        tx.commit()
    }

    /// The recompute's keep-but-distrust write door: strip the task's
    /// log-parse rows to `confidence=low` (counts untouched) and append the
    /// downgrade marker, in one transaction. No `sample_ids` here — an
    /// unreadable transcript is exactly the case where they cannot be
    /// re-derived; the task's OLD markers keep whatever claims they held.
    ///
    /// `measurements` (#220) is [`removed_measurements`] over the rows this
    /// call strips — the id and the confidence EACH ONE carried before this
    /// write, so the event names what changed instead of just that something
    /// did. Nothing is deleted here (the rows survive, only their confidence
    /// moves), but `--apply` is still a one-way door: `undo` refuses
    /// `tokens.attributed`, so an operator who disagrees with a downgrade
    /// needs this payload's ids to act on it at all — with them in hand,
    /// `token.remove` retracts the row outright, or a fresh `token.add`
    /// re-banks it at the confidence they believe is right.
    fn recompute_downgrade(&self, task_id: &str, measurements: &[Value]) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        tx.execute(
            "UPDATE token_usage SET confidence = ?1 WHERE task_id = ?2 AND source = ?3",
            params![CONFIDENCE_LOW, task_id, SOURCE_LOG_PARSE],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            task_id,
            "tokens.attributed",
            &json!({
                "recompute": true,
                "action": "downgraded",
                "confidence": CONFIDENCE_LOW,
                "measurements": measurements,
            }),
        )?;
        tx.commit()
    }

    /// Measurements of a task as canonical objects, oldest first (the
    /// `annotations_of` shape, for `task.get`).
    ///
    /// Oldest first *by `id`*, which is UUIDv7 and therefore creation order.
    /// Not by `created`: that TEXT column carries a variable-length fractional
    /// second and sorts an older row above a newer one under BINARY collation
    /// (D142, and `storage::event_id_floor` for the whole story).
    pub(super) fn tokens_of(&self, task_id: &str) -> Result<Vec<Value>, ApiError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TOKEN_COLS} FROM token_usage WHERE task_id = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![task_id], |r| measurement_from_row(r, 0))?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        Ok(v)
    }
}

/// The recompute's verdict for one task: the decision, separated from its
/// side effects. `token_recompute` used to express this as ~140 lines of
/// nested if/else with tuple-assignments, interleaving the classification
/// with the claim extension and the writes — the hardest code in the module
/// to verify by reading. The caller applies the write `action` names and
/// extends the in-pass claim set with `claim_ids`; nothing here touches the
/// store.
struct Classified {
    action: RecomputeAction,
    /// The sample ids this task keeps consumed for the rest of the pass:
    /// re-earned ids on the recompute arm, the banked claims on the
    /// conflict/downgrade arms (a dissolved source must not silently release
    /// the samples it consumed) — exactly what the old inline arms extended
    /// the claim set with.
    claim_ids: Vec<String>,
    before: Value,
    before_total: i64,
    after: Value,
    after_total: i64,
}

/// Which write `token_recompute` owes one task — the four actions its report
/// names, as data instead of control flow.
enum RecomputeAction {
    /// Decision 1: the task also self-reported; its log-parse rows move aside.
    ChannelConflict,
    /// Honestly re-derived — a contest, or a clean per-row match: replace the
    /// rows with `usage` (None when the recomputed total is 0).
    Recomputed {
        usage: Option<NewTokenUsage>,
        samples: usize,
        sample_ids: Vec<String>,
    },
    /// Readable, identical, already claimed (or already all-low): no writes.
    Unchanged,
    /// Evidence missing or drifted uncontested: keep the counts, strip the
    /// confidence to low, never delete blind.
    Downgraded,
}

impl RecomputeAction {
    fn as_str(&self) -> &'static str {
        match self {
            RecomputeAction::ChannelConflict => "channel_conflict",
            RecomputeAction::Recomputed { .. } => "recomputed",
            RecomputeAction::Unchanged => "unchanged",
            RecomputeAction::Downgraded => "downgraded",
        }
    }
}

/// The four-way decision for one task, pure over its inputs. `usage` is built
/// on the recompute arm whether or not this is a dry run, which is what makes
/// the dry-run report and the applying run's report identical by construction
/// rather than by parallel arms agreeing.
fn classify_task(
    scan: &WindowScan,
    task_id: &str,
    claims: &HashSet<String>,
    banked: &HashMap<String, Vec<String>>,
    self_reported: &HashSet<String>,
    rows: &[StoredLogParse],
) -> Classified {
    let sums = rows.iter().fold((0i64, 0i64, 0i64, 0i64), |acc, row| {
        (
            acc.0.saturating_add(row.input),
            acc.1.saturating_add(row.output),
            acc.2.saturating_add(row.cache_read),
            acc.3.saturating_add(row.cache_creation),
        )
    });
    let before = buckets(sums.0, sums.1, sums.2, sums.3);
    let before_total = sums
        .0
        .saturating_add(sums.1)
        .saturating_add(sums.2)
        .saturating_add(sums.3);

    let clamp = clamp_u64;
    let banked_ids = || banked.get(task_id).cloned().unwrap_or_default();

    // D188 parity (#817, review finding): a HIGH row with NO explicit
    // `transcript_path` can ONLY be a D188-located row — pre-D188, HIGH
    // required an explicit path with a verified session, so a HIGH row
    // without one has no other origin, self-reported task or not. Applies
    // whether or not `self_reported` holds this task: the live daemon's own
    // location path (`compute_attribution`'s `pa.self_reported` branch, and
    // — going forward, as agents stop self-reporting at all — its plain
    // no-self-report branch, both via `attribute_one`) writes exactly this
    // shape, and `recompute_measurement` below has nothing to re-verify
    // EITHER against (no explicit path to re-read), so the generic "missing
    // evidence" fallback further down would otherwise strip every located
    // measurement to `low` on the very first `--apply` — not only the
    // narrower self-reported case this guard first shipped for.
    // `token_attribute`'s `self_reported_meanwhile` guard and `token_add`'s
    // self-report-after-attribution refusal exempt the self-reported half of
    // this same shape on the live path (D188); this is its one-shot-repair
    // counterpart, widened to the row's shape rather than the task's
    // self-report status. A HIGH row that DOES carry an explicit path is a
    // different, pre-existing case this guard leaves untouched — an explicit
    // transcript that later vanished must still downgrade, exactly as it
    // always has.
    if rows.iter().any(|row| row.confidence == CONFIDENCE_HIGH)
        && !scan.has_explicit_transcript_path(task_id)
    {
        return Classified {
            action: RecomputeAction::Unchanged,
            claim_ids: banked_ids(),
            after: before.clone(),
            after_total: before_total,
            before,
            before_total,
        };
    }

    if self_reported.contains(task_id) {
        // The rows move aside for the self-report, but the samples the bank
        // CONSUMED stay consumed — the banked ids enter the in-pass claim set
        // exactly like the downgrade arm's, so a later task cannot re-earn
        // the same spend and reopen the double-count across channels.
        // Conservative on purpose: cross-channel claims still contest.
        return Classified {
            action: RecomputeAction::ChannelConflict,
            claim_ids: banked_ids(),
            before,
            before_total,
            after: Value::Null,
            after_total: 0,
        };
    }

    // The sample ids this task's OWN markers banked (empty for a pre-upgrade
    // bank): they scope the out-of-window contest check inside
    // `recompute_measurement` to the task's actual evidence.
    let own_claims: HashSet<String> = banked_ids().into_iter().collect();
    if let Some(rc) = recompute_measurement(scan, task_id, claims, &own_claims).filter(|rc| {
        // ONLY CONTEST REMOVES TOKENS (D50 Decision 3 as amended): with
        // nothing contested, a re-read that no longer matches the banked
        // evidence is drift — a moved stamp, a truncated file, a re-emission
        // past the window edge — and falls through to the keep-and-downgrade
        // arm below, exactly like an unreadable transcript. Matching is per
        // stored row, so a reopen duplicate whose every row equals the full
        // re-derived measurement still collapses, and the equal-totals
        // sample-id backfill still rewrites.
        //
        // (#81) `rows.len() > 1` also always passes the filter: a second
        // stored row can only exist because reopen + re-complete produced a
        // second claim event for this SAME task, and `WindowScan` folds every
        // cycle's `start`/`done` into one union window, so `rc` is already
        // the correctly-deduped single measurement — each sample id counted
        // once, however many times this task individually banked it. Per-row
        // equality cannot express that (the union total generally differs
        // from any one row, e.g. the first cycle's row holds only its own
        // slice), so it would misfile the collapse as "drift" and downgrade
        // instead of fixing it — leaving the double-bank exactly as filed.
        // This is not a second CONTEST exception: no other task's claim is
        // being overridden, only this task's own repeated claims are being
        // folded into the one they always should have been.
        rc.contested > 0
            || rows.len() > 1
            || rows.iter().all(|row| {
                row.input == clamp(rc.totals.input)
                    && row.output == clamp(rc.totals.output)
                    && row.cache_read == clamp(rc.totals.cache_read)
                    && row.cache_creation == clamp(rc.totals.cache_creation)
            })
    }) {
        let found = rc.totals.total() > 0;
        let tool = rc.tool.clone().unwrap_or_else(|| rows[0].tool.clone());
        let unchanged = found
            && rows.len() == 1
            && rows[0].input == clamp(rc.totals.input)
            && rows[0].output == clamp(rc.totals.output)
            && rows[0].cache_read == clamp(rc.totals.cache_read)
            && rows[0].cache_creation == clamp(rc.totals.cache_creation)
            && rows[0].confidence == rc.confidence
            && rows[0].tool == tool
            && rc
                .sample_ids
                .iter()
                .all(|id| banked.get(task_id).is_some_and(|ids| ids.contains(id)));
        let after = buckets(
            clamp(rc.totals.input),
            clamp(rc.totals.output),
            clamp(rc.totals.cache_read),
            clamp(rc.totals.cache_creation),
        );
        let after_total = clamp(rc.totals.total());
        let action = if unchanged {
            RecomputeAction::Unchanged
        } else {
            let usage = found.then(|| NewTokenUsage {
                tool,
                source: SOURCE_LOG_PARSE.to_string(),
                model: None,
                input_tokens: clamp(rc.totals.input),
                output_tokens: clamp(rc.totals.output),
                cache_read_tokens: clamp(rc.totals.cache_read),
                cache_creation_tokens: clamp(rc.totals.cache_creation),
                total_tokens: 0,
                confidence: rc.confidence.to_string(),
                extra: None,
            });
            RecomputeAction::Recomputed {
                usage,
                samples: rc.samples,
                sample_ids: rc.sample_ids.clone(),
            }
        };
        return Classified {
            action,
            claim_ids: rc.sample_ids,
            before,
            before_total,
            after,
            after_total,
        };
    }

    // Missing/unreadable transcript (or no explicit one), or uncontested
    // evidence drift: the banked counts cannot be honestly re-derived, so
    // they are kept — and so are the task's banked claims, which is what
    // keeps a dissolved source from silently releasing the samples it
    // consumed.
    let action = if rows.iter().all(|row| row.confidence == CONFIDENCE_LOW) {
        RecomputeAction::Unchanged
    } else {
        RecomputeAction::Downgraded
    };
    Classified {
        action,
        claim_ids: banked_ids(),
        after: before.clone(),
        after_total: before_total,
        before,
        before_total,
    }
}

#[cfg(test)]
mod tests {
    /// The bound is `i64::MAX`: the largest value passes, one more is a
    /// `bad_request` naming the key and the ceiling, not an `internal` SQL
    /// binding failure.
    #[test]
    fn opt_token_count_accepts_i64_max_and_refuses_one_over() {
        use super::opt_token_count;
        use serde_json::json;
        let at = json!({ "input_tokens": i64::MAX });
        assert_eq!(
            opt_token_count(&at, "input_tokens").unwrap(),
            Some(i64::MAX)
        );
        assert_eq!(opt_token_count(&json!({}), "input_tokens").unwrap(), None);

        let over = json!({ "input_tokens": i64::MAX as u64 + 1 });
        let err = opt_token_count(&over, "input_tokens").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::BadRequest);
        assert_eq!(
            err.message,
            "`input_tokens` must fit a 64-bit signed integer, but 9223372036854775808 was given \
             — send at most 9223372036854775807"
        );
    }

    /// `token_recompute` must take all of its database reads from ONE
    /// snapshot. Each statement otherwise reads its own (WAL), and the apply
    /// phase's `recompute_replace` deletes ALL of a task's log-parse rows —
    /// so a row committed between two of the scan's reads (a daemon
    /// attribution tick, a `token.add`) could be deleted without ever having
    /// been scanned. Structural, for the same reason as `store_export`'s twin
    /// guard in transfer.rs: the interleaving point is inside SQLite, and
    /// rusqlite's `hooks` feature — the only way to drive a write from
    /// between two of our reads — is not compiled in.
    ///
    /// The snapshot must also CLOSE before the write loop: the per-task
    /// writes open their own IMMEDIATE transactions on the same connection,
    /// and a still-open read transaction there is a nested-transaction error
    /// at the first task.
    #[test]
    fn token_recompute_snapshots_its_read_phase() {
        let source = include_str!("tokens.rs");
        // Assembled, never written out literally: `dispatch`'s accepted-key
        // guard splits this same source at every `fn NAME(`, so a marker
        // spelled in full would register HERE as a second definition of the
        // handler and overwrite the real one.
        let marker = format!("pub fn {}(", "token_recompute");
        let marker = marker.as_str();
        let start = source.find(marker).expect("token_recompute exists");
        let rest = &source[start..];
        let end = rest[marker.len()..]
            .find("\n    fn ")
            .map(|offset| marker.len() + offset)
            .unwrap_or(rest.len());
        // Comments out: prose in the body may name the constructs this test
        // scans for without being them.
        let body: String = rest[..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = body.as_str();

        let guard = body
            .find("unchecked_transaction()")
            .expect("token_recompute must open a snapshot for its read phase");
        let first_read = body
            .find("self.conn.prepare")
            .expect("token_recompute reads the stored rows");
        assert!(
            guard < first_read,
            "the snapshot pins at the first read, so the transaction must be opened before it"
        );
        assert!(
            !body.contains("let _ = self.conn.unchecked_transaction"),
            "a `_` binding drops the transaction on the spot, making the guard a no-op"
        );
        let closed = body
            .find(".commit()")
            .expect("the read snapshot must close before the apply phase");
        let write_loop = body
            .find("for task_id in &order")
            .expect("the apply phase iterates the banked order");
        assert!(
            closed < write_loop,
            "the per-task IMMEDIATE writes need the read transaction gone first"
        );
    }

    // ---- otlp.status (#222) ---------------------------------------------

    #[test]
    fn otlp_status_reports_received_attributed_orphaned_and_last_seen() {
        use crate::engine::Engine;
        use crate::otlp::OtlpSample;
        use crate::tokens::{UsageSample, SOURCE_OTEL};
        use serde_json::json;

        let e = Engine::open_in_memory().unwrap();

        // Two buffered OTLP samples, one attributable, one destined to be an
        // orphan (its session never completes a task).
        e.otlp_ingest(&[
            OtlpSample {
                tool: "claude-code".to_string(),
                session_id: Some("sess-a".to_string()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T10:00:00Z".to_string(),
                    model: Some("claude-opus-4-8".to_string()),
                    input_tokens: 100,
                    output_tokens: 50,
                    cache_read_tokens: 0,
                    cache_creation_tokens: 0,
                },
            },
            OtlpSample {
                tool: "claude-code".to_string(),
                session_id: Some("sess-orphan".to_string()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T11:00:00Z".to_string(),
                    model: None,
                    input_tokens: 20,
                    output_tokens: 5,
                    cache_read_tokens: 0,
                    cache_creation_tokens: 0,
                },
            },
        ])
        .expect("ingest");

        // Empty buffer answers zeroes and a null clock, not an error.
        let empty = Engine::open_in_memory().unwrap().otlp_status().unwrap();
        assert_eq!(empty["received"], 0);
        assert_eq!(empty["attributed"], 0);
        assert_eq!(empty["orphaned"], 0);
        assert!(empty["last_seen"].is_null());

        let before = e.otlp_status().expect("otlp.status");
        assert_eq!(before["received"], 2);
        assert_eq!(before["attributed"], 0);
        assert_eq!(before["orphaned"], 2);
        assert_eq!(before["last_seen"], "2026-07-24T11:00:00Z");

        // Recording one `source=otel` measurement (what attribution does when
        // it banks a claim) moves exactly one sample from orphaned to
        // attributed, without changing how many were received.
        e.token_add(&json!({
            "ref": e.task_add(&json!({"title": "t"})).unwrap()["short_id"],
            "tool": "claude-code",
            "source": SOURCE_OTEL,
            "input_tokens": 100,
            "output_tokens": 50,
            "confidence": "high",
        }))
        .expect("token.add");

        let after = e.otlp_status().expect("otlp.status");
        assert_eq!(after["received"], 2);
        assert_eq!(after["attributed"], 1);
        assert_eq!(after["orphaned"], 1);
    }

    /// `usage_sample_from_row` reads `OTLP_COLS` by position; every field gets
    /// a distinct value so any two columns swapped fail here, not only the
    /// cache pair the end-to-end test pins.
    #[test]
    fn otlp_samples_for_session_maps_every_column_to_its_own_field() {
        use crate::otlp::OtlpSample;
        use crate::tokens::UsageSample;
        let e = crate::Engine::open_in_memory().unwrap();
        e.otlp_ingest(&[OtlpSample {
            tool: "tool-x".into(),
            session_id: Some("sess-cols".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: Some("model-y".into()),
                input_tokens: 5,
                output_tokens: 9,
                cache_read_tokens: 7,
                cache_creation_tokens: 11,
            },
        }])
        .unwrap();
        let (samples, tool) = e.otlp_samples_for_session("sess-cols").unwrap();
        assert_eq!(tool.as_deref(), Some("tool-x"));
        let [s] = samples.as_slice() else {
            panic!("one sample expected, got {samples:?}")
        };
        assert_eq!(s.ts, "2026-07-25T10:15:00Z");
        assert_eq!(s.model.as_deref(), Some("model-y"));
        assert_eq!(
            (
                s.input_tokens,
                s.output_tokens,
                s.cache_read_tokens,
                s.cache_creation_tokens
            ),
            (5, 9, 7, 11)
        );
    }
}
