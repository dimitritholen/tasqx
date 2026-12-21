//! Acceptance checks.

use super::{f, n, FieldDoc, MethodShape};

/// The acceptance criteria hanging off a task (D138).
pub const TASK_CHECKS: &[FieldDoc] = &[f(
    "checks",
    "array",
    "The acceptance criteria on the task, in position order (D138).",
)];

/// One acceptance criterion (D138) — a claim tasqx stores and never runs.
pub const TASK_CHECK: &[FieldDoc] = &[
    f("id", "string", "The criterion's uuid — what `check.set` and `check.remove` take."),
    f("body", "string", "The criterion itself, stored verbatim. tasqx never runs it; it is a claim, not a command."),
    f("state", "string", "`open`, `passed` or `failed`. A failure is a normal outcome, not an error."),
    n("evidence", "string", "The citation for the state, or null — some criteria are met by something nobody can quote."),
    f("position", "integer", "Where it sits in the list, from zero."),
    f("created", "string", "When the criterion was added."),
    f("modified", "string", "When its state or evidence last changed."),
];

/// `check.add`'s result.
pub const R_CHECK_ADD: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "check",
        "object",
        "The criterion as stored, appended at the end and starting `open`.",
    ),
];

/// `check.set`'s result.
pub const R_CHECK_SET: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("check_id", "string", "The criterion that moved."),
    f("state", "string", "Its new state."),
];

/// `check.remove`'s result.
pub const R_CHECK_REMOVE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("check_id", "string", "The criterion that was dropped."),
    f(
        "removed",
        "boolean",
        "Always true on success; an unknown id is `not_found` instead.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "check.add",
        &[("result", R_CHECK_ADD), ("result.check", TASK_CHECK)],
    ),
    ("check.set", &[("result", R_CHECK_SET)]),
    ("check.remove", &[("result", R_CHECK_REMOVE)]),
];
