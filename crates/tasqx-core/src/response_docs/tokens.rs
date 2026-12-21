//! Token measurements and their recomputation.

use super::{f, n, FieldDoc, MethodShape};

/// The measurements on a task read live — always present, empty when there are none.
pub const TASK_TOKENS: &[FieldDoc] = &[f(
    "tokens",
    "array",
    "Every token measurement banked against this task.",
)];

/// One token measurement.
pub const MEASUREMENT_ROW: &[FieldDoc] = &[
    f("id", "string", "The measurement's uuid — what `token.remove` takes."),
    f("tool", "string", "Which tool spent the tokens (`claude-code`, `codex`, …)."),
    f("source", "string", "How the figure was obtained: `self-report`, `log-parse` or `otel`."),
    n("model", "string", "The model that did the work, or null."),
    f("input_tokens", "integer", "Fresh input tokens."),
    f("output_tokens", "integer", "Output tokens."),
    f("cache_read_tokens", "integer", "Tokens read from cache — never blended with the others (D48)."),
    f("cache_creation_tokens", "integer", "Tokens spent writing the cache."),
    f("confidence", "string", "How checkable the figure is: `high`, `medium` or `low`. A self-report may not claim `high`."),
    f("created", "string", "When the measurement was banked."),
    f("total_tokens", "integer", "One unsplit count, from a reporter that could not split it — 0 on a split measurement, and never folded into the four (D167)."),
];

/// `token.add`'s result.
pub const R_TOKEN_ADD: &[FieldDoc] = &[
    f("short_id", "integer", "The task's short id — the small number every `ref` accepts and the CLI prints."),
    f("measurement", "object", "The measurement as banked. A repeated `idempotency_key` returns the one already stored, unchanged."),
];

/// `token.remove`'s result.
pub const R_TOKEN_REMOVE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "removed",
        "object",
        "The measurement that is now gone — the same object `token.add` hands back (#210).",
    ),
];

/// `tokens.recompute`'s result.
pub const R_TOKENS_RECOMPUTE: &[FieldDoc] = &[
    f(
        "dry_run",
        "boolean",
        "Whether this run wrote anything. Defaults to true: report the delta, change nothing.",
    ),
    f(
        "tasks",
        "array",
        "One row per task whose attribution would change.",
    ),
    f(
        "totals",
        "object",
        "The whole-store totals, before and after.",
    ),
];

/// One task the attribution pass would change.
pub const RECOMPUTE_ROW: &[FieldDoc] = &[
    f("task", "integer", "The task's short id."),
    f(
        "action",
        "string",
        "What the pass would do to it: `insert`, `update` or `delete`.",
    ),
    f("before", "object", "The four buckets as they stand."),
    f("after", "object", "The four buckets the pass computed."),
];

/// The four token buckets, never blended (D48).
pub const TOKEN_BUCKETS_ROW: &[FieldDoc] = &[
    f("input_tokens", "integer", "Fresh input tokens."),
    f("output_tokens", "integer", "Output tokens."),
    f("cache_read_tokens", "integer", "Tokens read from cache."),
    f(
        "cache_creation_tokens",
        "integer",
        "Tokens spent writing the cache.",
    ),
];

/// The whole-store token total, before and after the pass.
pub(crate) const RECOMPUTE_TOTALS: &[FieldDoc] = &[
    f(
        "before",
        "integer",
        "Total attributed tokens before the pass.",
    ),
    f("after", "integer", "Total attributed tokens after it."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "token.add",
        &[
            ("result", R_TOKEN_ADD),
            ("result.measurement", MEASUREMENT_ROW),
        ],
    ),
    (
        "token.remove",
        &[
            ("result", R_TOKEN_REMOVE),
            ("result.removed", MEASUREMENT_ROW),
        ],
    ),
    (
        "tokens.recompute",
        &[
            ("result", R_TOKENS_RECOMPUTE),
            ("result.tasks[]", RECOMPUTE_ROW),
            ("result.tasks[].before", TOKEN_BUCKETS_ROW),
            ("result.tasks[].after", TOKEN_BUCKETS_ROW),
            ("result.totals", RECOMPUTE_TOTALS),
        ],
    ),
];
