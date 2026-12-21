//! What a recompute owes one task, decided without a write.

use super::stored::StoredLogParse;
use super::write::clamp_u64;
use super::*;
use crate::attribution::recompute_measurement;
use crate::tokens::{CONFIDENCE_HIGH, CONFIDENCE_LOW, SOURCE_LOG_PARSE};

/// The recompute's verdict for one task: the decision, separated from its
/// side effects. `token_recompute` used to express this as ~140 lines of
/// nested if/else with tuple-assignments, interleaving the classification
/// with the claim extension and the writes — the hardest code in the module
/// to verify by reading. The caller applies the write `action` names and
/// extends the in-pass claim set with `claim_ids`; nothing here touches the
/// store.
pub(super) struct Classified {
    pub(super) action: RecomputeAction,
    /// The sample ids this task keeps consumed for the rest of the pass:
    /// re-earned ids on the recompute arm, the banked claims on the
    /// conflict/downgrade arms (a dissolved source must not silently release
    /// the samples it consumed) — exactly what the old inline arms extended
    /// the claim set with.
    pub(super) claim_ids: Vec<String>,
    pub(super) before: Value,
    pub(super) before_total: i64,
    pub(super) after: Value,
    pub(super) after_total: i64,
}

/// Which write `token_recompute` owes one task — the four actions its report
/// names, as data instead of control flow.
pub(super) enum RecomputeAction {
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
    pub(super) fn as_str(&self) -> &'static str {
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
pub(super) fn classify_task(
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
