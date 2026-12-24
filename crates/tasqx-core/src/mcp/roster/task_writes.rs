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
    // D213, D291
    description: "Create a task. `checks`, `depends_on` and a first `annotation` land \
        in the same transaction; the answer echoes them with their ids. \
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
             \"2026-07-20\", \"in 3 days\"; a day and a bare clock are this machine's.",
        ),
        ("title", "Stored verbatim; CLI sugar is not parsed."),
        // D213
        (
            "depends_on",
            "Tasks this one waits on; an unknown one refuses the add.",
        ),
        // D213
        ("checks", "Acceptance criteria, created open."),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const START_TASK: Facade = Facade {
    name: "tasqx_start_task",
    // D186, D236
    description: "Start a task: moves it to active and starts its timer, answering \
        with the memory its brief would search. `claim: true` first takes a \
        lease other agents skip, so starting is one call.",
    select: Select::One,
    routes: &[one("tasqx_start_timer", &[UNLISTED_CLIENT])],
    props: &[
        // D186
        (
            "include_memory",
            "Add the memory half, 3 hits. Default true.",
        ),
        ("keep", "Keep your other clocks running."),
    ],
    extra: &[],
    claim: true,
    core: true,
};

pub(super) const COMPLETE_TASK: Facade = Facade {
    name: "tasqx_complete_task",
    // D291, D167, D150
    description: "Mark a task done; returns the tasks it unblocked. Name what you \
        proved in `checks_passed` and the delivery note in `annotation`, one \
        transaction; spend in `tokens`. Open dependencies are a \
        `conflict` unless `force`.",
    select: Select::One,
    routes: &[one(
        "tasqx_complete_task",
        &[Arg::Group("tokens", TOKENS), UNLISTED_CLIENT],
    )],
    props: &[
        // D138
        (
            "checks_passed",
            "Checks proved: ids, or 1-based indexes into `checks`, as strings.",
        ),
        (
            "annotation",
            "The delivery note: what was decided and delivered.",
        ),
        (
            "evidence",
            "One citation for `checks_passed`: a test name, output, a sha.",
        ),
        // D222
        ("include_retro", "Add the `retro` block. Default true."),
        // D167
        (
            "tokens",
            "Self-reported spend: the four counts or `total_tokens`; `model`, `tool`.",
        ),
    ],
    extra: &[],
    claim: false,
    core: true,
};

pub(super) const MODIFY_TASK: Facade = Facade {
    name: "tasqx_modify_task",
    // D238, D138, D75
    description: "Change a task. `set` writes fields from a map; `cancel`, `reopen`; \
        `accept`, `decline` and `duplicate` settle a triage proposal; `tag`; \
        `add_check` and `set_check`; `depend` adds a prerequisite. On `set` the \
        server pins the task's `_rev` when `expected_rev` is omitted, so a concurrent \
        edit is a `conflict`, with no way to opt out: re-read, re-apply, retry. \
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
    // D165, D211
    description: "Annotate a task. `add` (the default) appends a note verbatim, \
        markdown included, and echoes it. `update` replaces a note's body in place; \
        `move` moves it to the task `to`. Removing is `tasqx_remove`.",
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
        // D72
        (
            "include_body",
            "Echo the body as proof it was kept. Default true.",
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
    // D236, D166, D167, D375
    description: "Time, claims and spend on a task. `stop` stops its timer; `claim` \
        takes or renews a lease other agents skip and `release` gives it back; \
        `adjust_tracked` corrects tracked time by a signed `delta` with a `reason`; \
        `add_tokens` records spend after the fact, always a self-report, and counts \
        add up: `correct: true` replaces yours. Starting is `tasqx_start_task`.",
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
        // D375
        (
            "correct",
            "Replace every count you reported on the task (this `actor`) with this one: \
             send the total of them all, not the last turn's. A measured count and \
             another's stay.",
        ),
    ],
    extra: &[],
    claim: false,
    core: false,
};
