//! The samples that fall in a task's window, and the refusal of a contested one
//! (D50).

use std::collections::HashSet;

use jiff::Timestamp;

use crate::tokens::{TokenTotals, UsageSample};

#[cfg(test)]
mod tests;

/// Parse one `[start, end]` window's bounds. `None` when either bound fails to
/// parse — an unusable window must never match anything. An inverted pair is
/// normalized rather than treated as "everything is out of range in a confusing
/// way".
pub(super) fn parse_window(start: &str, end: &str) -> Option<(Timestamp, Timestamp)> {
    let (Ok(lo), Ok(hi)) = (start.parse::<Timestamp>(), end.parse::<Timestamp>()) else {
        return None;
    };
    Some(if lo <= hi { (lo, hi) } else { (hi, lo) })
}

/// The full attribution engine: window-based summing, contested-sample refusal
/// (D50), and consumed-sample deduplication. Returns `(totals, counted,
/// contested, consumed_ids, agreed_model)` where `counted` covers only the
/// uncontested, unconsumed in-window samples summed into `totals`.
///
/// An in-window sample that ALSO falls inside at least one `foreign` window
/// (another task's `[window_start, window_end]` over the same sample source)
/// is *contested* and banked for no one. An in-window sample whose
/// [`UsageSample::id`] is in `consumed` (already banked by another task on an
/// earlier tick) is contested *regardless of what its current stamp says*,
/// because a streamed re-emission can move a deduped stamp across a window
/// edge between reads while the id never changes.
///
/// Window bounds are inclusive on both ends. An unparseable bound makes that
/// window empty — a bad main window attributes nothing, a bad foreign window
/// contests nothing. An inverted pair is normalized rather than treated as
/// "everything is out of range".
///
/// The fourth return is the ids of the samples actually summed. The fifth
/// is the model every counted sample agreed on — `Some` only when at least
/// one counted sample named a model and none named a *different* one, `None`
/// on disagreement or silence.
pub(super) fn totals_in_window_refusing(
    samples: &[UsageSample],
    start: &str,
    done: &str,
    foreign: &[(String, String)],
    consumed: &HashSet<String>,
) -> (TokenTotals, usize, usize, Vec<String>, Option<String>) {
    let Some((lo, hi)) = parse_window(start, done) else {
        return (TokenTotals::default(), 0, 0, Vec::new(), None);
    };
    let foreign: Vec<(Timestamp, Timestamp)> = foreign
        .iter()
        .filter_map(|(s, e)| parse_window(s, e))
        .collect();

    let mut totals = TokenTotals::default();
    let mut counted = 0;
    let mut contested = 0;
    let mut counted_ids = Vec::new();
    let mut model: Option<String> = None;
    let mut model_disagrees = false;
    for s in samples {
        let Ok(ts) = s.ts.parse::<Timestamp>() else {
            continue;
        };
        if ts < lo || ts > hi {
            continue;
        }
        let already_banked = s.id.as_deref().is_some_and(|id| consumed.contains(id));
        if already_banked || foreign.iter().any(|&(flo, fhi)| ts >= flo && ts <= fhi) {
            contested += 1;
        } else {
            totals.add_sample(s);
            counted += 1;
            if let Some(id) = &s.id {
                counted_ids.push(id.clone());
            }
            if let Some(m) = &s.model {
                match &model {
                    None => model = Some(m.clone()),
                    Some(existing) if existing == m => {}
                    Some(_) => model_disagrees = true,
                }
            }
        }
    }
    if model_disagrees {
        model = None;
    }
    (totals, counted, contested, counted_ids, model)
}
