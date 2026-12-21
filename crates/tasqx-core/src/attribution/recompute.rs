//! A banked task measured again, for `tokens.recompute` (D50 Decision 3, D188).

use std::collections::HashSet;
use std::path::Path;

use jiff::Timestamp;

use super::locate::{foreign_windows_with_located, locate_transcripts_by_task_call};
use super::result::confidence_for;
use super::window::{parse_window, totals_in_window_refusing};
use super::{parser_for, Parser, WindowScan};
use crate::tokens::{TokenTotals, CONFIDENCE_HIGH};

#[cfg(test)]
mod tests;

/// One task's log-parse measurement, re-derived from today's transcript under
/// the refusal rule — the compute half of the D50 Decision 3 recompute.
pub(crate) struct RecomputedMeasurement {
    /// The four buckets summed over the surviving (in-window, uncontested,
    /// unclaimed) samples.
    pub(crate) totals: TokenTotals,
    /// How many samples survived into `totals`.
    pub(crate) samples: usize,
    /// The completing `client` from the done event, when it carried one; the
    /// caller falls back to the stored row's tool label.
    pub(crate) tool: Option<String>,
    /// Re-earned per the confidence rule in `attribution.rs` (explicit path parsed;
    /// session verified or not).
    pub(crate) confidence: &'static str,
    /// The ids of the samples summed, for the samples that carried one — the
    /// claims this measurement re-establishes.
    pub(crate) sample_ids: Vec<String>,
    /// How many of the transcript's samples were CONTESTED away from this
    /// task: in-window samples refused by claim or foreign-window overlap,
    /// plus samples whose current stamp left this task's window but landed
    /// inside another task's window (or under another task's claim) — taken,
    /// not lost. The caller's keep-vs-rewrite policy hangs off this count
    /// (D50 Decision 3 as amended: only contest removes tokens).
    pub(crate) contested: usize,
}

/// Re-evaluate one banked task against its transcript as it reads today.
/// Mirrors `compute_attribution_sessions`'s explicit-path branch — same parser
/// selection, same session verification, same refusal via
/// [`totals_in_window_refusing`] — minus the transient retry machinery: the
/// recompute is a one-shot pass over history, so `None` (no correlated
/// window, no parser, no explicit path, or an unreadable file) is the
/// caller's terminal *downgrade* signal, never a retry. Discovery-sourced
/// measurements also land on `None` deliberately: a root scan is not
/// re-runnable deterministically, so their counts are kept, not re-derived.
/// `own_claims` is the set of sample ids the task's own banked markers
/// recorded (empty for a pre-upgrade bank): it scopes the out-of-window
/// contest check below to the samples that were actually this task's
/// evidence, when that is knowable.
pub(crate) fn recompute_measurement(
    scan: &WindowScan,
    task_id: &str,
    claims: &HashSet<String>,
    own_claims: &HashSet<String>,
) -> Option<RecomputedMeasurement> {
    let info = scan.correlated.get(task_id)?;
    let (window_start, window_end) = scan.window_for(task_id)?;
    let parser = info.client.as_deref().and_then(parser_for)?;
    let path = info.transcript_path.as_deref().filter(|s| !s.is_empty())?;
    let file = Path::new(path);
    let samples = parser.samples_from_file(file).ok()?;
    let correlated = info
        .session_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .is_some_and(|sid| parser.session_matches(file, sid));
    let foreign = scan.foreign_windows_for(task_id);
    // The model agreement (#213) is not carried here: `tokens.recompute` only
    // ever re-derives log-parse rows, whose write path
    // (`Engine::recompute_replace`) predates this field and is out of this
    // fix's scope — the live attribution path (`attribute_one`) is where the
    // audited defect was observed.
    let (totals, counted, mut contested, sample_ids, _model) =
        totals_in_window_refusing(&samples, window_start, window_end, &foreign, claims);
    // The other half of the contest count: a sample whose CURRENT stamp sits
    // outside this task's window is invisible to the window sum above, but
    // when that stamp lands inside another task's window — or its id is under
    // another task's claim — the spend was TAKEN by that task, not lost to
    // drift, and the caller must be allowed to remove it here (single-count).
    // A stamp that drifted outside every window and every claim stays out of
    // this count: that is evidence drift, which never deletes (D50 Decision 3
    // as amended). When the task's own bank recorded which samples it
    // consumed, only those samples can testify to a taking; a bank with no
    // recorded identity (pre-upgrade marker) gets the broad reading — closing
    // exactly the upgrade window the full replay exists for.
    if let Some((lo, hi)) = parse_window(window_start, window_end) {
        let foreign: Vec<(Timestamp, Timestamp)> = foreign
            .iter()
            .filter_map(|(s, e)| parse_window(s, e))
            .collect();
        for s in &samples {
            let Ok(ts) = s.ts.parse::<Timestamp>() else {
                continue;
            };
            if ts >= lo && ts <= hi {
                continue; // already settled by the window sum above
            }
            if !own_claims.is_empty() && !s.id.as_deref().is_some_and(|id| own_claims.contains(id))
            {
                continue; // provably never this task's evidence
            }
            let claimed_elsewhere = s.id.as_deref().is_some_and(|id| claims.contains(id));
            if claimed_elsewhere || foreign.iter().any(|&(flo, fhi)| ts >= flo && ts <= fhi) {
                contested += 1;
            }
        }
    }
    Some(RecomputedMeasurement {
        totals,
        samples: counted,
        tool: info.client.clone(),
        confidence: confidence_for(true, correlated),
        sample_ids,
        contested,
    })
}

/// D188 backfill (task #817): every `token_usage` row banked before this
/// feature landed is a self-report with nothing above it, because
/// `compute_attribution`'s old early return never looked at a transcript for
/// one. This is [`recompute_measurement`]'s sibling for that gap — same
/// window (`WindowScan::window_for`), same D50 refusal
/// (`totals_in_window_refusing`) against the SAME running claim set the rest
/// of the recompute pass builds — except there is no explicit
/// `transcript_path` to re-read: the only evidence is the task's own
/// start/done call, located exactly as `compute_attribution_sessions`'s
/// self-reported branch locates it (`locate_transcripts_by_task_call`).
/// `Engine::token_recompute` calls this only for a task with no log-parse row
/// of its own; a task that already has one goes through [`classify_task`]
/// instead.
///
/// `Err` names why nothing was written — no correlated window, a client this
/// build has no parser for, a client not implemented for location (today,
/// anything but Claude Code), no transcript located, or a transcript located
/// but empty/fully contested for the window. `Ok` carries the located
/// measurement at `CONFIDENCE_HIGH`, matching `compute_attribution`'s own
/// grade for this evidence (D188: the call itself is the correlation).
pub(crate) fn locate_backfill(
    scan: &WindowScan,
    task_id: &str,
    short_id: &str,
    claims: &HashSet<String>,
) -> Result<RecomputedMeasurement, &'static str> {
    let info = scan
        .correlated
        .get(task_id)
        .ok_or("no correlated done event")?;
    let (window_start, window_end) = scan.window_for(task_id).ok_or("no correlated done event")?;
    let parser = info
        .client
        .as_deref()
        .and_then(parser_for)
        .ok_or("client has no matching parser")?;
    if parser != Parser::ClaudeCode {
        return Err("locate is only implemented for Claude Code");
    }
    let located =
        locate_transcripts_by_task_call(parser, short_id, task_id, window_start, window_end);
    if located.is_empty() {
        return Err("no transcript located for this task's own start/done call");
    }
    let mut samples = Vec::new();
    for f in &located {
        if let Ok(mut s) = parser.samples_from_file(f) {
            samples.append(&mut s);
        }
    }
    // The live tick's own located-neighbour contest (D188, #816 review): two
    // tasks located to the SAME session file with overlapping windows share
    // no `transcript_path`/`session_id` in their done payloads, so
    // `foreign_windows_for` alone would let both bank the overlap. Reused
    // exactly, not re-implemented — see `foreign_windows_with_located`'s doc.
    let located_neighbours = scan.located_neighbours_for(task_id);
    let foreign = foreign_windows_with_located(
        &scan.foreign_windows_for(task_id),
        &located_neighbours,
        &located,
    );
    let (totals, counted, contested, sample_ids, _model) =
        totals_in_window_refusing(&samples, window_start, window_end, &foreign, claims);
    if totals.total() == 0 {
        return Err(if contested > 0 {
            "every sample in the window was already claimed by another task"
        } else {
            "no usage in the located transcript's window"
        });
    }
    Ok(RecomputedMeasurement {
        totals,
        samples: counted,
        tool: info.client.clone(),
        confidence: CONFIDENCE_HIGH,
        sample_ids,
        contested,
    })
}
