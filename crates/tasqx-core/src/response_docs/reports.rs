//! The two reports.

use super::{f, n, o, FieldDoc, MethodShape};

/// `report.summary`'s result.
pub const R_REPORT_SUMMARY: &[FieldDoc] = &[
    f("groups", "array", "One row per group, on the axis `group_by` named."),
    f("generated", "string", "When the report was computed — the time of the call, not the window."),
    f("filter", "string", "The filter this total was taken over, echoed so it cannot be read against the wrong scope (D69)."),
    f("all", "boolean", "Whether cancelled work was counted (D24)."),
    f("tokens_excluded_cancelled_tasks", "integer", "How many cancelled tasks carrying token spend the default just excluded."),
    n("since", "string", "The start of the time window, or null when the caller set none (D97)."),
    n("until", "string", "The end of that window, or null."),
    f("store_empty", "boolean", "Whether the store has ever held a task at all — how \"nothing yet\" is told apart from \"nothing matched\"."),
];

/// One group of `report.summary`. The key column is NAMED by `group_by`.
pub const SUMMARY_GROUP_ROW: &[FieldDoc] = &[
    f(
        "project",
        "string",
        "The group key — named by `group_by`, so this column is `project`, `status` or `priority`.",
    ),
    f("count", "integer", "How many tasks fell in this group."),
    f(
        "est_total",
        "string",
        "Their estimates summed, as an ISO duration. Only when `metrics` names it — the default is `count` alone.",
    ),
    f("overdue", "integer", "How many of them are past due. Only when `metrics` names it."),
];

/// `report.outcomes`'s result.
pub const R_REPORT_OUTCOMES: &[FieldDoc] = &[
    f("groups", "array", "One row per group, each metric beside the `n` it was computed over."),
    f("group_by", "string", "The axis the rows are grouped on, echoed."),
    f("metrics", "array", "The metrics computed. Omitting `metrics` on the request emits all of them."),
    f("generated", "string", "When the report was computed."),
    f("filter", "string", "The filter applied, echoed."),
    n("since", "string", "The start of the window over when tasks CLOSED, or null."),
    n("until", "string", "The end of that window, or null."),
    f("store_empty", "boolean", "Whether the store has ever held a task at all — how \"nothing yet\" is told apart from \"nothing matched\"."),
];

/// One group of `report.outcomes`, each metric beside the `n` it was computed over.
pub const OUTCOME_GROUP_ROW: &[FieldDoc] = &[
    f("project", "string", "The group key, named by `group_by`."),
    f(
        "completions",
        "integer",
        "How many tasks completed in the window.",
    ),
    f(
        "closed",
        "integer",
        "How many closed — completions plus cancellations.",
    ),
    f("rework", "object", "Completions that were later reopened."),
    f(
        "calibration",
        "object",
        "Tracked time over estimate, as a median.",
    ),
    f("cost", "object", "The four token buckets, never blended."),
    f(
        "silent",
        "object",
        "Completions carrying no annotation — work that left no record of what it decided.",
    ),
    f(
        "abandonment",
        "object",
        "Work that was started and then cancelled, with the time inside it.",
    ),
    f(
        "overrun",
        "object",
        "Completions that went past their `budget_tokens` (D139).",
    ),
    f(
        "unproven",
        "object",
        "Completions whose acceptance criteria were not all passed — open or failed (D138, D205).",
    ),
    f(
        "forced",
        "object",
        "Completions that overrode still-open blockers (D150).",
    ),
    f(
        "unbriefed",
        "object",
        "Completions of a task that was never the subject of `task.brief` and whose start carried no memory (D227).",
    ),
];

/// A rate and its denominator (D137). Never one without the other.
pub const OUTCOME_RATE: &[FieldDoc] = &[
    f("count", "integer", "How many occurrences."),
    f(
        "n",
        "integer",
        "The denominator this rate was computed over. A rate never travels without it.",
    ),
    n(
        "rate",
        "number",
        "`count` over `n`; null rather than zero when there was nothing to divide by.",
    ),
    f(
        "refs",
        "array",
        "The short ids behind the count, so a number can be opened.",
    ),
];

/// `unproven`'s one field beyond the rate (D205).
pub const OUTCOME_UNPROVEN: &[FieldDoc] = &[f(
    "failed",
    "integer",
    "How many of `count` had a check marked failed rather than left open (D205).",
)];

/// Tracked time over estimate, as a median.
pub const OUTCOME_CALIBRATION: &[FieldDoc] = &[
    n(
        "median_ratio",
        "number",
        "Median tracked-over-estimate. Null when nothing in the group carried both.",
    ),
    f(
        "n",
        "integer",
        "The denominator this rate was computed over. A rate never travels without it.",
    ),
];

/// The four buckets, plus how checkable they are.
pub const OUTCOME_COST: &[FieldDoc] = &[
    f("tokens_in", "integer", "Fresh input tokens across the group."),
    f("tokens_out", "integer", "Output tokens."),
    f("tokens_cache_read", "integer", "Cache reads."),
    f("tokens_cache_creation", "integer", "Cache writes."),
    f("tokens_unsplit", "integer", "Unsplit `total_tokens` counts, summed apart from the four (D167)."),
    f("n", "integer", "The denominator this rate was computed over. A rate never travels without it."),
    o("confidence", "string", "How checkable the figures are. Absent — not null — when nothing was measured, because there is nothing to grade."),
];

/// The rate shape plus the time inside the abandoned work.
pub const OUTCOME_ABANDONMENT: &[FieldDoc] = &[
    f(
        "count",
        "integer",
        "How many started tasks were then cancelled.",
    ),
    f(
        "n",
        "integer",
        "The denominator this rate was computed over. A rate never travels without it.",
    ),
    n("rate", "number", "`count` over `n`, or null."),
    f(
        "tracked_total",
        "string",
        "The time spent inside the abandoned work — how much, not only how many.",
    ),
    f("refs", "array", "The short ids behind the count."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "report.summary",
        &[
            ("result", R_REPORT_SUMMARY),
            ("result.groups[]", SUMMARY_GROUP_ROW),
        ],
    ),
    (
        "report.outcomes",
        &[
            ("result", R_REPORT_OUTCOMES),
            ("result.groups[]", OUTCOME_GROUP_ROW),
            ("result.groups[].rework", OUTCOME_RATE),
            ("result.groups[].calibration", OUTCOME_CALIBRATION),
            ("result.groups[].cost", OUTCOME_COST),
            ("result.groups[].silent", OUTCOME_RATE),
            ("result.groups[].abandonment", OUTCOME_ABANDONMENT),
            ("result.groups[].overrun", OUTCOME_RATE),
            ("result.groups[].unproven", OUTCOME_RATE),
            ("result.groups[].unproven", OUTCOME_UNPROVEN),
            ("result.groups[].forced", OUTCOME_RATE),
            ("result.groups[].unbriefed", OUTCOME_RATE),
        ],
    ),
];
