//! Git references and `git.event`.

use super::{f, n, o, FieldDoc, MethodShape};

/// D239: the branch, PR and merge commit recorded on a task.
pub const TASK_GIT_REFS: &[FieldDoc] = &[f(
    "git_refs",
    "array",
    "The branch, PR and merge commit `git.event` recorded on this task (D239), oldest first.",
)];

/// D239: `store.export`'s copy, absent on a task with none.
pub const TASK_EXPORT_GIT_REFS: &[FieldDoc] = &[o(
    "git_refs",
    "array",
    "The branch, PR and merge commit recorded on this task (D239). Omitted entirely for a task that has none.",
)];

/// D239: one recorded git ref.
pub const GIT_REF_ROW: &[FieldDoc] = &[
    f("id", "string", "The ref row's id."),
    f("kind", "string", "`branch`, `pr` or `commit`."),
    f(
        "ref",
        "string",
        "The branch name, the PR's URL (its link) or the merge commit's sha.",
    ),
    f(
        "state",
        "string",
        "`open`, `closed` or `merged`. `merged` is final; a PR can move between `open` and `closed`.",
    ),
    f("created", "string", "When the ref was first recorded."),
    f(
        "modified",
        "string",
        "When `state` last changed. Between `open` and `closed`, the later change wins when two stores merge.",
    ),
    n(
        "noted",
        "string",
        "On a branch row, what `git.event` has already done for that branch (JSON keyed per PR: the PRs that started the task, the fact its last note stated, the delivery note, the note it completed the task with), so a retry writes a missing note, never a duplicate, and never overrides the user. Null before any.",
    ),
];

/// D239: `git.event`'s answer.
pub const R_GIT_EVENT: &[FieldDoc] = &[
    f(
        "changed",
        "boolean",
        "False when the event wrote nothing: a replay whose outcome already holds, or an event a recorded merge already settled.",
    ),
    f(
        "event",
        "string",
        "The event, as given: `opened`, `merged` or `closed`.",
    ),
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f("title", "string", "The task's title."),
    f("status", "string", "The task's status after the event."),
    n(
        "transition",
        "string",
        "`started`, `completed` or `annotated`; null when the event moved nothing beyond the refs.",
    ),
    n(
        "note",
        "string",
        "The note the event wrote (on `completed`, the delivery note); null when it wrote none.",
    ),
    n(
        "reason",
        "string",
        "Why nothing was written when `changed` is false: `already recorded`, or the state that kept the event from moving its ref (`merged` is final). Null otherwise.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[("git.event", &[("result", R_GIT_EVENT)])];
