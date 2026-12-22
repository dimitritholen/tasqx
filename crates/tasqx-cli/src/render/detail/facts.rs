//! The facts a detail row works out from more than one field.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::detail::values::duration_value;
use crate::render::{s, san, token_figures};
use crate::theme::Ctx;

/// What blocks a task, by id and title with `dot` between the two.
pub(crate) fn blocker_names(result: &Value, dot: &str) -> String {
    let empty = Vec::new();
    let blockers: Vec<String> = result
        .get("unmet_blockers")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .map(|b| {
            let sid = b.get("short_id").and_then(Value::as_i64).unwrap_or(0);
            let title = san(b.get("title").and_then(Value::as_str).unwrap_or(""));
            if title.is_empty() {
                format!("#{sid}")
            } else {
                format!("#{sid}{dot}{title}")
            }
        })
        .collect();
    if blockers.is_empty() {
        // An older core, or a caller that trimmed the field: the edge is
        // still in `depends_on`.
        result
            .get("depends_on")
            .and_then(Value::as_array)
            .map(|d| {
                d.iter()
                    .filter_map(Value::as_i64)
                    .map(|n| format!("#{n}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    } else {
        blockers.join(", ")
    }
}

/// The time tracked, or `None` before the first second of it.
pub(super) fn tracked_value(ctx: &Ctx, result: &Value, now: Timestamp) -> Option<String> {
    let fmt_d = |v: &str| duration_value(ctx, v, now);
    let tracked = s(result, "tracked");
    if tracked.is_empty() || tracked == "PT0S" {
        return None;
    }
    // D166: the net of the `adjust` corrections inside the total, signed.
    let adj = s(result, "tracked_adjustment");
    Some(match adj.strip_prefix('-') {
        _ if adj.is_empty() || adj == "PT0S" => fmt_d(&tracked),
        Some(m) => format!("{} (adjusted -{})", fmt_d(&tracked), fmt_d(m)),
        None => format!("{} (adjusted +{})", fmt_d(&tracked), fmt_d(&adj)),
    })
}

/// The fresh tokens spent against the task's budget, or `None` without one.
pub(super) fn budget_value(result: &Value) -> Option<String> {
    let budget = result.get("budget_tokens").and_then(Value::as_i64)?;
    let fresh = result
        .get("fresh_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let over = result.get("over").and_then(Value::as_bool).unwrap_or(false);
    Some(format!(
        "{} / {} fresh{}",
        crate::tokens::compact(fresh),
        crate::tokens::compact(budget),
        if over { " — over" } else { "" }
    ))
}

/// The tokens every measurement adds up to, or `None` without a measurement.
pub(super) fn tokens_value(result: &Value) -> Option<String> {
    let tokens = result.get("tokens").and_then(Value::as_array)?;
    if tokens.is_empty() {
        return None;
    }
    let sum = |key: &str| -> u64 {
        tokens
            .iter()
            .filter_map(|m| m.get(key).and_then(Value::as_u64))
            .fold(0u64, u64::saturating_add)
    };
    // #217: the sum above blends every measurement's counts together
    // with no way back to which row contributed what, so the WORST
    // confidence across them is appended — the one fact a reader
    // needs to know before budgeting against this total. Silent when
    // every measurement is `high`: a marker on the common case would
    // train the reader to stop noticing it.
    let worst_confidence = tasqx_core::tokens::worst_confidence(
        tokens
            .iter()
            .filter_map(|m| m.get("confidence").and_then(Value::as_str)),
    );
    let confidence_suffix = match worst_confidence {
        Some(c) if c != tasqx_core::tokens::CONFIDENCE_HIGH => format!(" [{c} confidence]"),
        _ => String::new(),
    };
    Some(format!("{}{confidence_suffix}", token_figures(sum)))
}
