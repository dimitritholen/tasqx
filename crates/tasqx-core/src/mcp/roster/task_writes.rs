//! The published tools that write to a task: create, start, complete, change,
//! annotate, and its time and claims.

use super::{act, action, one, Arg, Facade, Select, UNLISTED_REPLACE};

const UNLISTED_CLIENT: Arg = Arg::Unlisted(&["client"]);

const TOKENS: &[&str] = &[
    "input_tokens",
    "output_tokens",
    "cache_read_tokens",
    "cache_creation_tokens",
    "total_tokens",
    "model",
    "tool",
];

const ADD_SET: &[&str] = &[
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "budget_tokens",
    "status",
    "discovered_from",
];

/// `update` and `move` name a note by id: a replayed `move` by position
/// would move the note that slid into that place.
const STABLE_NOTE: Arg = Arg::StableId("annotation_id", "annotation_id", &[]);

pub(super) const ADD_TASK: Facade = Facade {
    name: "tasqx_add_task",
    description: "Create a task. `checks`, `depends_on` and a first `annotation` land \
        in the same transaction (D213, D291); the answer echoes them with their ids. \
        Rarer fields go in `set`; a future `scheduled` or `wait` parks it in `backlog`.",
    select: Select::One,
    routes: &[one(
        "tasqx_add_task",
        &[Arg::Group("set", ADD_SET), UNLISTED_CLIENT],
    )],
    props: &[
        (
            "annotation",
            "The task's first note: why, where, what was decided.",
        ),
        ("set", "Rarer fields, each as `tasqx_modify_task` sets it."),
        (
            "due",
            "Deadline; drives urgency, never hides the task. Dates: \"friday\", \
             \"2026-07-20\", \"in 3 days\"; a bare clock is UTC.",
        ),
        ("title", "Stored verbatim; CLI sugar is not parsed."),
        (
            "depends_on",
            "Tasks this one waits on (D213); an unknown one refuses the add.",
        ),
        ("checks", "Acceptance criteria, created open (D213)."),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const START_TASK: Facade = Facade {
    name: "tasqx_start_task",
    description: "Start a task: moves it to active and starts its timer, answering \
        with the memory its brief would search (D186). `claim: true` first takes a \
        lease other agents skip (D236), so starting is one call.",
    select: Select::One,
    routes: &[one("tasqx_start_timer", &[UNLISTED_CLIENT])],
    props: &[
        (
            "include_memory",
            "Add the memory half, 3 hits (D186). Default true.",
        ),
        ("keep", "Keep your other clocks running."),
    ],
    extra: &[],
    claim: true,
    core: true,
};

pub(super) const COMPLETE_TASK: Facade = Facade {
    name: "tasqx_complete_task",
    description: "Mark a task done; returns the tasks it unblocked. Name what you \
        proved in `checks_passed` and the delivery note in `annotation`, one \
        transaction (D291); spend in `tokens` (D167). Open dependencies are a \
        `conflict` unless `force` (D150).",
    select: Select::One,
    routes: &[one(
        "tasqx_complete_task",
        &[Arg::Group("tokens", TOKENS), UNLISTED_CLIENT],
    )],
    props: &[
        (
            "checks_passed",
            "Checks proved: ids, or 1-based indexes into `checks`, as strings (D138).",
        ),
        (
            "annotation",
            "The delivery note: what was decided and delivered.",
        ),
        (
            "evidence",
            "One citation for `checks_passed`: a test name, output, a sha.",
        ),
        (
            "include_retro",
            "Add the `retro` block (D222). Default true.",
        ),
        (
            "tokens",
            "Self-reported spend: the four counts or `total_tokens` (D167); `model`, `tool`.",
        ),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const MODIFY_TASK: Facade = Facade {
    name: "tasqx_modify_task",
    description: "Change a task. `set` writes fields from a map; `cancel`, `reopen`; \
        `accept`, `decline` and `duplicate` settle a triage proposal (D238); `tag`; \
        `add_check` and `set_check` (D138); `depend` adds a prerequisite. On `set` the \
        server pins the task's `_rev` when `expected_rev` is omitted, so a concurrent \
        edit is a `conflict`, with no way to opt out: re-read, re-apply, retry (D75). \
        Deletes are `tasqx_remove`.",
    select: action(Some("set")),
    routes: &[
        act("set", "tasqx_modify_task", &[Arg::Clear("clear", "set")]),
        act("cancel", "tasqx_cancel_task", &[]),
        act("reopen", "tasqx_reopen_task", &[]),
        act(
            "accept",
            "tasqx_triage_task",
            &[Arg::Fixed("action", "accept")],
        ),
        act(
            "decline",
            "tasqx_triage_task",
            &[Arg::Fixed("action", "decline")],
        ),
        act(
            "duplicate",
            "tasqx_triage_task",
            &[Arg::Fixed("action", "duplicate")],
        ),
        act("tag", "tasqx_tag_task", &[]),
        act("add_check", "tasqx_add_check", &[]),
        act("set_check", "tasqx_set_check", &[Arg::Check("check")]),
        act("depend", "tasqx_add_dependency", &[]),
    ],
    props: &[
        ("body", "The new check's text."),
        (
            "check",
            "The check: its id, or its 1-based position as a string.",
        ),
        (
            "evidence",
            "Your proof: a test name, output, a commit sha. Optional.",
        ),
        ("depends_on", "The prerequisite task."),
        ("reason", "Why it was declined."),
        ("of", "The task it duplicates."),
        ("tags", "Tags to add."),
        (
            "set",
            "Field → new value, e.g. {\"priority\":\"M\",\"due\":\"2026-07-22T17:00:00+02:00\"}; \
             `clear` unsets one.",
        ),
    ],
    extra: &[(
        "clear",
        "array",
        "With `set`: fields to unset, e.g. [\"due\"]: priority, project, due, scheduled, \
         wait, estimate, recurrence, remind, budget_tokens or tracked (to zero).",
    )],
    claim: false,
    core: false,
};

pub(super) const ANNOTATE_TASK: Facade = Facade {
    name: "tasqx_annotate_task",
    description: "Annotate a task. `add` (the default) appends a note verbatim, \
        markdown included, and echoes it. `update` replaces a note's body in place \
        (D165); `move` moves it to the task `to` (D211). Removing is `tasqx_remove`.",
    select: action(Some("add")),
    routes: &[
        act("add", "tasqx_annotate_task", &[]),
        act(
            "update",
            "tasqx_update_annotation",
            &[STABLE_NOTE, UNLISTED_REPLACE],
        ),
        act("move", "tasqx_move_annotation", &[STABLE_NOTE]),
    ],
    props: &[
        ("body", "Note text, stored verbatim."),
        (
            "annotation_id",
            "The note's id or an 8+ prefix, never a position.",
        ),
        (
            "include_body",
            "Echo the body as proof it was kept (D72). Default true.",
        ),
        ("to", "The task to move it to."),
        ("expected_rev", "Guard on the task's `_rev`."),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const WORK: Facade = Facade {
    name: "tasqx_work",
    description: "Time, claims and spend on a task. `stop` stops its timer; `claim` \
        takes or renews a lease other agents skip and `release` gives it back (D236); \
        `adjust_tracked` corrects tracked time by a signed `delta` with a `reason` \
        (D166); `add_tokens` records spend after the fact, always a self-report (D167). \
        Starting is `tasqx_start_task`.",
    select: action(None),
    routes: &[
        act("stop", "tasqx_stop_timer", &[]),
        act("claim", "tasqx_claim_task", &[]),
        act("release", "tasqx_release_task", &[]),
        act("adjust_tracked", "tasqx_adjust_tracked", &[]),
        act(
            "add_tokens",
            "tasqx_add_tokens",
            &[Arg::Group("tokens", TOKENS)],
        ),
    ],
    props: &[
        (
            "tokens",
            "The four counts, or `total_tokens` alone; `model`, `tool`.",
        ),
        ("lease", "How long, default 30m, at most 24h."),
    ],
    extra: &[],
    claim: false,
    core: false,
};
