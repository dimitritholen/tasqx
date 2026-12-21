//! The tools `tools/list` publishes (D291): sixteen, grouped by object and by
//! effect, each a thin router over the per-action rows of
//! [`super::TOOL_SPECS`].
//!
//! An action names the earlier tool it replaces and how its arguments map
//! onto that tool's. The call then runs through that tool's own
//! `prepare_args` / `present` rows and dispatches its method with the same
//! params, so its events, rev pins, claims, budgets and views are the earlier
//! tool's by construction, not by a copy kept in step.
//!
//! Grouped by effect because MCP hints and host permissions are per tool: a
//! tool holding a read beside a write loses `readOnlyHint`, and a host may
//! then prompt on plain reads. So the reads are read-only tools, the permanent
//! deletes sit together behind `tasqx_remove` (D64's gate), and every other
//! tool holds additive or updating writes. The hints are derived from the
//! actions, never typed beside them.

use std::sync::LazyLock;

use serde_json::{json, Map, Value};

use super::{tool_specs, ToolSpec};

/// How one of the new tool's arguments reaches the earlier tool.
pub(super) enum Arg {
    /// The new tool's `.0` is the earlier tool's `.1`.
    Rename(&'static str, &'static str),
    /// `.0` names a check by id or by its 1-based position: the earlier
    /// tool's `check_id` or `position`.
    Check(&'static str),
    /// The object `.0` carries the earlier args `.1`, spread back out before
    /// dispatch. A caller that sends them flat is still understood.
    Group(&'static str, &'static [&'static str]),
    /// The earlier arg `.0` is pinned to `.1` and not listed.
    Fixed(&'static str, &'static str),
    /// `.0` is the earlier `.1`, a stable id only: a number, a digit string
    /// shorter than an id prefix, or any of the earlier args `.2` (positions)
    /// is refused, because a position shifts once a row is removed and a
    /// retried call would then remove a different row.
    StableId(&'static str, &'static str, &'static [&'static str]),
    /// D292: `.0` sent as `""` is forwarded as `null`, which clears it. It
    /// is the only clear here: a `null` is dropped as not sent (D325). The
    /// new tool's reading only; the earlier tool refuses `""` as it did.
    EmptyClears(&'static str),
    /// D292: the array `.0` names fields of the object `.1` to clear, each
    /// forwarded as `null`: `set: {due: null}` as the schema allows it.
    /// Only the names in [`CLEARABLE`]; one also set is refused.
    Clear(&'static str, &'static str),
    /// Earlier args the new tool does not list, still forwarded when sent:
    /// `client` is filled from the handshake, `replace_body` is named by the
    /// refusal that asks for it.
    Unlisted(&'static [&'static str]),
}

/// One action: the earlier tool it runs, and how its arguments map.
pub(super) struct Route {
    pub(super) action: &'static str,
    pub(super) tool: &'static str,
    pub(super) args: &'static [Arg],
}

/// How a call picks its action.
pub(super) enum Select {
    /// One action, named "".
    One,
    /// A string argument names the action; `default` answers its absence.
    Key {
        key: &'static str,
        default: Option<&'static str>,
    },
    /// A boolean argument: true runs the action named after it, absent or
    /// false runs the action named "".
    Flag(&'static str),
}

pub(super) struct Facade {
    pub(super) name: &'static str,
    pub(super) description: &'static str,
    pub(super) select: Select,
    pub(super) routes: &'static [Route],
    /// Shorter descriptions for properties the earlier tools describe at
    /// length, or describe differently per tool.
    pub(super) props: &'static [(&'static str, &'static str)],
    /// Properties of the new tool alone, consumed by the router: name, JSON
    /// type, description.
    pub(super) extra: &'static [(&'static str, &'static str, &'static str)],
    /// `tasqx_start_task`: `claim: true` claims the task, in the start's own
    /// transaction (D291), so its hints count `task.claim` as well.
    pub(super) claim: bool,
    /// Listed by `--tools core`.
    pub(super) core: bool,
}

/// Shorter descriptions every roster tool uses for these shared properties,
/// unless its own `props` says otherwise. The contract is the same; the
/// reasoning lives under the D-number (D155).
const COMMON: &[(&str, &str)] = &[
    ("session_id", "Your session id, for token attribution."),
    (
        "transcript_path",
        "Absolute path to your session transcript, likewise.",
    ),
    (
        "include_json",
        "Also send the JSON block. Default false: read the view (D151).",
    ),
    (
        "view",
        "\"card\": a box card for a person (D164). Default \"markdown\".",
    ),
    (
        "include_rank",
        "Add each hit's `rank` (LOWER is better) and `score` (D154).",
    ),
    (
        "include_unscoped",
        "Widen `project` to docs with no project (D250).",
    ),
    ("actor", "Actor ID (D236). Defaults to this connection."),
    ("force_claim", "Override another holder's claim (D236)."),
    (
        "max_body_bytes",
        "Cap each body, default 16384; the store is never cut (D148).",
    ),
    (
        "annotations_limit",
        "Newest annotations, default 20, cut to the budget `include_json` also spends.",
    ),
    (
        "annotations_offset",
        "Skip from the newest; pass `annotations_next_offset`.",
    ),
];

const UNLISTED_CLIENT: Arg = Arg::Unlisted(&["client"]);
/// D332: the refusal that needs it names it, so no prompt pays for listing it.
const UNLISTED_REPLACE: Arg = Arg::Unlisted(&["replace_body"]);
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

const fn one(tool: &'static str, args: &'static [Arg]) -> Route {
    Route {
        action: "",
        tool,
        args,
    }
}

const fn act(action: &'static str, tool: &'static str, args: &'static [Arg]) -> Route {
    Route { action, tool, args }
}

const fn action(default: Option<&'static str>) -> Select {
    Select::Key {
        key: "action",
        default,
    }
}

/// What [`Facade::resolve`] hands back: the route, the earlier tool's
/// arguments, and the fields whose `null` was read as padding where a `null`
/// can mean "clear" ([`Facade::drop_unsent`]).
pub(super) type Resolved = (&'static Route, Map<String, Value>, Vec<String>);

/// The `set` fields `clear` can name: every modifiable field that has an
/// unset state. A title is never cleared (D13), and a status is moved, not
/// cleared.
pub(super) const CLEARABLE: &[&str] = &[
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "budget_tokens",
    "tracked",
];

/// `update` and `move` name a note by id: a replayed `move` by position
/// would move the note that slid into that place.
const STABLE_NOTE: Arg = Arg::StableId("annotation_id", "annotation_id", &[]);

/// The shortest string [`Arg::StableId`] takes: the annotation prefix floor.
const MIN_STABLE_ID: usize = 8;

/// The roster, in `tools/list` order: reads first.
pub(super) static FACADES: &[Facade] = &[
    // ---- reads ------------------------------------------------------------
    Facade {
        name: "tasqx_next",
        description: "What to work on now, in one read: the top task and a summary \
            of the rest (D213). `resume: true` adds what is active and what you touched \
            last. The rendered view alone unless `include_json: true`.",
        select: Select::One,
        routes: &[one("tasqx_next", &[])],
        props: &[(
            "resume",
            "Also answer where you left off: active and recently annotated tasks.",
        )],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_list_tasks",
        description: "List tasks by filter-DSL query, e.g. \"project:work +api\"; \
            \"@working\" is the actionable set. Pages by `next_offset`, cut to the byte \
            budget (D292). Rows are compact unless you name `fields` (D152).",
        select: Select::One,
        routes: &[one("tasqx_list_tasks", &[])],
        props: &[
            (
                "filter",
                "Filter DSL; bare words match the title, \"status:any\" is every status. Omit \
                 for every task.",
            ),
            ("limit", "Rows per page; default 100, at most 10000, cut to the byte budget."),
            ("offset", "Rows to skip; pass the previous `next_offset`."),
            (
                "sort",
                "Sort keys, e.g. [\"-urgency\", \"due\"]; \"-\" descends: urgency, short_id, \
                 priority, due, created, modified, title, tokens, estimate, tracked.",
            ),
            ("actor", "Under @working, others' claims are hidden (D236)."),
            (
                "fields",
                "Restrict each row to these fields; omit for the compact row, [] for all (D152).",
            ),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_get_task",
        description: "One task in full: fields, checks, dependencies, newest annotations. \
            `brief: true` adds its prerequisites' conclusions, what it blocks, and memory \
            from the task itself (D136); read it before starting.",
        select: Select::Flag("brief"),
        routes: &[
            act("", "tasqx_get_task", &[]),
            act("brief", "tasqx_brief_task", &[]),
        ],
        props: &[
            (
                "explain",
                "Add `urgency_breakdown`, the terms `urgency` sums (D1). Default false.",
            ),
            ("memory_limit", "With `brief`: memory hits, default 5, half kept for docs (D147)."),
        ],
        extra: &[(
            "brief",
            "boolean",
            "Answer the brief (D136): prerequisites' conclusions and memory. Default false.",
        )],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_search_memory",
        description: "Search memory, docs and task annotations, by meaning and words \
            fused (D196); `via` says which matched (D193). A hit is an excerpt: `tasqx_browse` `get_memory` reads the doc. \
            Best-first, LOWER `rank` is better; `next_offset` pages the rest (D292).",
        select: Select::One,
        routes: &[one("tasqx_search_memory", &[])],
        props: &[
            ("query", "Plain search words; hyphens and dots are safe."),
            ("project", "Docs of this project and annotations of its tasks."),
            ("raw", "The query is FTS5 syntax (needs `mode: lexical`)."),
            ("limit", "Hits per page, default 10."),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_report",
        description: "Grouped numbers. `summary`: counts, estimates, tracked time and \
            tokens per group (D69, D97). `outcomes`: per group of CLOSED tasks, rework, \
            calibration, cost, silent and abandonment rates, each beside its `n` (D137).",
        select: action(None),
        routes: &[
            act("summary", "tasqx_summary", &[]),
            act("outcomes", "tasqx_outcomes", &[]),
        ],
        props: &[],
        extra: &[],
        claim: false,
        core: false,
    },
    Facade {
        name: "tasqx_browse",
        description: "List or read docs, notes and projects; `next_offset` pages a list (D292).",
        select: action(None),
        routes: &[
            act("list_memory", "tasqx_list_memory", &[]),
            act("get_memory", "tasqx_get_memory", &[]),
            act("list_notes", "tasqx_list_notes", &[]),
            act("get_note", "tasqx_get_note", &[]),
            act("list_projects", "tasqx_list_projects", &[]),
        ],
        props: &[
            ("id", "A doc UUID or a note id."),
            ("limit", "Rows per page."),
            ("offset", "The last `next_offset`."),
            ("project", "Only rows of this project."),
            ("max_body_bytes", "Cap each body; 640 on a note list."),
            ("body_offset", "A cut's `next_body_offset`."),
            ("include_preview", "The whole doc row (D154)."),
            ("standing", "true: only standing docs; false: the rest (D156)."),
            ("unscoped_only", "Only docs with no project (D250)."),
            ("links", "Only notes holding a link."),
            ("query", "A substring of the body, any case."),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    // ---- writes -----------------------------------------------------------
    Facade {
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
            ("annotation", "The task's first note: why, where, what was decided."),
            ("set", "Rarer fields, each as `tasqx_modify_task` sets it."),
            (
                "due",
                "Deadline; drives urgency, never hides the task. Dates: \"friday\", \
                 \"2026-07-20\", \"in 3 days\"; a bare clock is UTC.",
            ),
            ("title", "Stored verbatim; CLI sugar is not parsed."),
            ("depends_on", "Tasks this one waits on (D213); an unknown one refuses the add."),
            ("checks", "Acceptance criteria, created open (D213)."),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_start_task",
        description: "Start a task: moves it to active and starts its timer, answering \
            with the memory its brief would search (D186). `claim: true` first takes a \
            lease other agents skip (D236), so starting is one call.",
        select: Select::One,
        routes: &[one("tasqx_start_timer", &[UNLISTED_CLIENT])],
        props: &[
            ("include_memory", "Add the memory half, 3 hits (D186). Default true."),
            ("keep", "Keep your other clocks running."),
        ],
        extra: &[],
        claim: true,
        core: true,
    },
    Facade {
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
            ("annotation", "The delivery note: what was decided and delivered."),
            ("evidence", "One citation for `checks_passed`: a test name, output, a sha."),
            ("include_retro", "Add the `retro` block (D222). Default true."),
            (
                "tokens",
                "Self-reported spend: the four counts or `total_tokens` (D167); `model`, `tool`.",
            ),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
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
            ("check", "The check: its id, or its 1-based position as a string."),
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
    },
    Facade {
        name: "tasqx_annotate_task",
        description: "Annotate a task. `add` (the default) appends a note verbatim, \
            markdown included, and echoes it. `update` replaces a note's body in place \
            (D165); `move` moves it to the task `to` (D211). Removing is `tasqx_remove`.",
        select: action(Some("add")),
        routes: &[
            act("add", "tasqx_annotate_task", &[]),
            act("update", "tasqx_update_annotation", &[STABLE_NOTE, UNLISTED_REPLACE]),
            act("move", "tasqx_move_annotation", &[STABLE_NOTE]),
        ],
        props: &[
            ("body", "Note text, stored verbatim."),
            ("annotation_id", "The note's id or an 8+ prefix, never a position."),
            ("include_body", "Echo the body as proof it was kept (D72). Default true."),
            ("to", "The task to move it to."),
            ("expected_rev", "Guard on the task's `_rev`."),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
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
            act("add_tokens", "tasqx_add_tokens", &[Arg::Group("tokens", TOKENS)]),
        ],
        props: &[
            ("tokens", "The four counts, or `total_tokens` alone; `model`, `tool`."),
            ("lease", "How long, default 30m, at most 24h."),
        ],
        extra: &[],
        claim: false,
        core: false,
    },
    Facade {
        name: "tasqx_memory",
        description: "Write memory. `add` records a doc, the ruling first and the why \
            under it; `standing: true` is read by every session of its scope (D156). \
            `update` edits one in place. Removing is `tasqx_remove`.",
        select: action(None),
        routes: &[
            act("add", "tasqx_add_memory", &[]),
            act("update", "tasqx_update_memory", &[Arg::EmptyClears("project")]),
        ],
        props: &[
            ("id", "The doc UUID."),
            ("expected_rev", "Guard; the server supplies the doc's `rev` when omitted."),
            ("project", "Project scope; never defaulted. On `update`, \"\" clears it."),
            ("source", "Where it came from; one doc per source (D174)."),
            ("standing", "A ruling every session of its scope reads (D156)."),
            ("replace_body", "true: allow a body shorter than the stored one (D305)."),
        ],
        extra: &[],
        claim: false,
        core: true,
    },
    Facade {
        name: "tasqx_note",
        description: "Quick-capture notes (D241). `add` captures a body; `update` edits \
            one (never write back a body a list cut); `promote` files it as a task or a \
            memory doc in one transaction and archives it. Reading is `tasqx_browse`; \
            removing is `tasqx_remove`.",
        select: action(None),
        routes: &[
            act("add", "tasqx_add_note", &[]),
            act("update", "tasqx_update_note", &[UNLISTED_REPLACE]),
            act("promote", "tasqx_promote_note", &[]),
        ],
        props: &[
            ("id", "The note's uuid or short id."),
            ("title", "`promote`: defaults to the body's first line."),
        ],
        extra: &[],
        claim: false,
        core: false,
    },
    Facade {
        name: "tasqx_project",
        description: "Create a project. It becomes the default only when none is set; `current_default` says which is.",
        select: action(Some("create")),
        routes: &[act("create", "tasqx_create_project", &[])],
        props: &[],
        extra: &[],
        claim: false,
        core: false,
    },
    Facade {
        name: "tasqx_remove",
        description: "Delete one thing, permanently: a `memory` doc, a `note`, an \
            `annotation` (its body is scrubbed, D113), a `check`, a `dependency` edge, or \
            `tag`s from a task. It is permanent: `undo` restores only a `tag` or a \
            `dependency`. `ref` names the task for the last four; `id` names the thing.",
        select: Select::Key {
            key: "object",
            default: None,
        },
        routes: &[
            act("memory", "tasqx_remove_memory", &[]),
            act("note", "tasqx_remove_note", &[]),
            act(
                "annotation",
                "tasqx_remove_annotation",
                &[Arg::StableId("id", "annotation_id", &["annotation_id"])],
            ),
            act(
                "check",
                "tasqx_remove_check",
                &[Arg::StableId("id", "check_id", &["position", "check_id"])],
            ),
            act(
                "dependency",
                "tasqx_remove_dependency",
                &[Arg::Rename("id", "depends_on")],
            ),
            act("tag", "tasqx_untag_task", &[]),
        ],
        props: &[
            (
                "id",
                "What to delete: a doc or note id, an annotation or check id (never a \
                 position, so a retry is safe), or the prerequisite task.",
            ),
            ("tags", "`tag`: the tags to take off; all of them must be on the task."),
        ],
        extra: &[],
        claim: false,
        core: false,
    },
];

pub(super) fn find(name: &str) -> Option<&'static Facade> {
    FACADES.iter().find(|f| f.name == name)
}

pub(super) fn legacy(name: &str) -> &'static ToolSpec {
    tool_specs()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("the roster routes to `{name}`, which has no spec"))
}

impl Facade {
    pub(super) fn specs(&self) -> impl Iterator<Item = &'static ToolSpec> + '_ {
        self.routes.iter().map(|r| legacy(r.tool))
    }

    /// Every spec a call can run, the claim step included.
    fn effects(&self) -> Vec<&'static ToolSpec> {
        let mut all: Vec<&ToolSpec> = self.specs().collect();
        if self.claim {
            all.push(legacy("tasqx_claim_task"));
        }
        all
    }

    pub(super) fn write(&self) -> bool {
        self.effects().iter().any(|s| s.write)
    }

    pub(super) fn destructive(&self) -> bool {
        self.effects().iter().any(|s| s.destructive)
    }

    pub(super) fn idempotent(&self) -> bool {
        self.effects().iter().all(|s| s.idempotent)
    }

    fn select_key(&self) -> Option<&'static str> {
        match self.select {
            Select::Key { key, .. } | Select::Flag(key) => Some(key),
            Select::One => None,
        }
    }

    fn action_names(&self) -> String {
        self.routes
            .iter()
            .map(|r| r.action)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Pick the action for `args` and rewrite them into the earlier tool's.
    pub(super) fn resolve(&self, mut args: Map<String, Value>) -> Result<Resolved, String> {
        let wanted: String = match self.select {
            Select::One => String::new(),
            Select::Flag(key) => match args.remove(key) {
                None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
                Some(Value::Bool(true)) => key.to_string(),
                Some(other) => {
                    return Err(format!("`{key}` is a boolean, got {other}"));
                }
            },
            Select::Key { key, default } => match args.remove(key) {
                Some(Value::String(s)) => s,
                None | Some(Value::Null) => match default {
                    Some(d) => d.to_string(),
                    None => {
                        return Err(format!(
                            "`{}` needs `{key}`: one of {}",
                            self.name,
                            self.action_names()
                        ))
                    }
                },
                Some(other) => return Err(format!("`{key}` is a string, got {other}")),
            },
        };
        let route = self
            .routes
            .iter()
            .find(|r| r.action == wanted)
            .ok_or_else(|| {
                format!(
                    "`{}` has no {} `{wanted}`; it takes one of {}",
                    self.name,
                    self.select_key().unwrap_or("action"),
                    self.action_names()
                )
            })?;
        let padding = self.drop_unsent(route, &mut args);
        for arg in route.args {
            Self::map_arg(arg, &mut args)?;
        }
        Ok((route, args, padding))
    }

    /// Drop each listed property sent as `null`. The schemas are not OpenAI
    /// strict ones; a host that converts them (every key required, optional
    /// ones nullable) sends `null` for each key a call does not use, and that
    /// is what is read here (D325). An unlisted key stays, so a misspelling is
    /// still refused.
    ///
    /// A `null` that clears is kept in one place: the object [`Arg::Clear`]
    /// writes into, unless it names every property the schema lists. The nulls
    /// dropped from such an object are returned, because its caller may have
    /// meant them as clears and the answer has to say they were not.
    fn drop_unsent(&self, route: &Route, args: &mut Map<String, Value>) -> Vec<String> {
        let props = &schema_of(self)["properties"];
        let nulls_clear_in = |key: &str| {
            route
                .args
                .iter()
                .any(|a| matches!(a, Arg::Clear(_, into) if *into == key))
        };
        let mut padding = Vec::new();
        args.retain(|k, v| !v.is_null() || props.get(k).is_none());
        for (key, value) in args.iter_mut() {
            let inner_props = &props[key.as_str()]["properties"];
            let Some(inner) = value.as_object_mut().filter(|_| inner_props.is_object()) else {
                continue;
            };
            let clearing = nulls_clear_in(key);
            if clearing && !names_every(inner_props, inner) {
                continue;
            }
            inner.retain(|k, v| {
                let drop = v.is_null() && inner_props.get(k).is_some();
                if drop && clearing {
                    padding.push(k.clone());
                }
                !drop
            });
        }
        padding
    }

    fn map_arg(arg: &Arg, args: &mut Map<String, Value>) -> Result<(), String> {
        match arg {
            Arg::Rename(from, to) => {
                if let Some(v) = args.remove(*from) {
                    args.insert((*to).to_string(), v);
                }
            }
            Arg::Check(from) => match args.remove(*from) {
                Some(Value::Number(n)) => {
                    args.insert("position".to_string(), Value::Number(n));
                }
                Some(Value::String(s))
                    if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) =>
                {
                    let n: i64 = s
                        .parse()
                        .map_err(|_| format!("`{from}` position {s} is out of range"))?;
                    args.insert("position".to_string(), json!(n));
                }
                Some(v) => {
                    args.insert("check_id".to_string(), v);
                }
                None => {}
            },
            Arg::Group(from, keys) => match args.remove(*from) {
                Some(Value::Object(inner)) => {
                    for (k, v) in inner {
                        if !keys.contains(&k.as_str()) {
                            return Err(format!("`{from}` takes {}, not `{k}`", keys.join(", ")));
                        }
                        args.insert(k, v);
                    }
                }
                None | Some(Value::Null) => {}
                Some(other) => return Err(format!("`{from}` is an object, got {other}")),
            },
            Arg::Fixed(to, value) => {
                args.insert((*to).to_string(), json!(value));
            }
            Arg::StableId(from, to, refused) => {
                if let Some(k) = refused.iter().find(|k| args.contains_key(**k)) {
                    return Err(format!(
                        "`{k}` is not taken here: pass `{from}`, the stable id from tasqx_get_task"
                    ));
                }
                match args.remove(*from) {
                    Some(Value::String(s))
                        if s.len() >= MIN_STABLE_ID && !s.bytes().all(|c| c.is_ascii_digit()) =>
                    {
                        args.insert((*to).to_string(), Value::String(s));
                    }
                    Some(other) => {
                        return Err(format!(
                            "`{from}` must be the stable id from tasqx_get_task, not a position \
                             ({other}): a position shifts once a row is removed, so a retry would \
                             remove a different one"
                        ))
                    }
                    None => {}
                }
            }
            Arg::Clear(from, into) => match args.remove(*from) {
                Some(Value::Array(names)) => {
                    let target = args.entry((*into).to_string()).or_insert_with(|| json!({}));
                    let Some(fields) = target.as_object_mut() else {
                        return Err(format!("`{into}` is an object"));
                    };
                    for name in names {
                        let Some(name) = name.as_str().filter(|n| CLEARABLE.contains(n)) else {
                            return Err(format!(
                                "`{from}` names fields to clear: {}, not {name}",
                                CLEARABLE.join(", ")
                            ));
                        };
                        if fields.contains_key(name) {
                            return Err(format!(
                                "`{name}` is in both `{into}` and `{from}`; send it in one"
                            ));
                        }
                        fields.insert(name.to_string(), Value::Null);
                    }
                }
                None | Some(Value::Null) => {}
                Some(other) => return Err(format!("`{from}` is an array of names, got {other}")),
            },
            Arg::EmptyClears(key) => {
                if args.get(*key) == Some(&json!("")) {
                    args.insert((*key).to_string(), Value::Null);
                }
            }
            Arg::Unlisted(_) => {}
        }
        Ok(())
    }

    /// The `inputSchema`: the union of the actions' properties, renamed as
    /// the args map them, each one used by only some actions saying which.
    fn build_schema(&self) -> Value {
        let mut props: Map<String, Value> = Map::new();
        let mut used: Vec<(String, Vec<&'static str>)> = Vec::new();
        let mut required_by_all: Option<Vec<String>> = None;
        if let Select::Key { key, default } = self.select {
            let desc = match default {
                Some(d) => format!("What to do; default {d}."),
                None => "What to do.".to_string(),
            };
            props.insert(
                key.to_string(),
                json!({
                    "type": "string",
                    "enum": self.routes.iter().map(|r| r.action).collect::<Vec<_>>(),
                    "description": desc,
                }),
            );
        }
        for route in self.routes {
            let spec = legacy(route.tool);
            let schema = &*spec.schema;
            let mut mine: Vec<String> = Vec::new();
            let empty = Map::new();
            let legacy_props = schema["properties"].as_object().unwrap_or(&empty);
            for (name, prop) in legacy_props {
                let Some((as_name, as_prop)) = Self::listed_as(route, name, prop) else {
                    continue;
                };
                match props.get_mut(&as_name) {
                    Some(existing) => merge_prop(existing, &as_prop),
                    None => {
                        props.insert(as_name.clone(), as_prop);
                    }
                }
                if !mine.contains(&as_name) {
                    mine.push(as_name.clone());
                }
                match used.iter_mut().find(|(n, _)| *n == as_name) {
                    Some((_, acts)) => acts.push(route.action),
                    None => used.push((as_name, vec![route.action])),
                }
            }
            let req: Vec<String> = schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|r| Self::listed_as(route, r, &json!({})).map(|(n, _)| n))
                .collect();
            required_by_all = Some(match required_by_all {
                None => req,
                Some(prev) => prev.into_iter().filter(|r| req.contains(r)).collect(),
            });
        }
        for (name, ty, desc) in self.extra {
            let mut prop = json!({ "type": ty, "description": desc });
            if *ty == "array" {
                prop["items"] = json!({ "type": "string" });
            }
            props.insert((*name).to_string(), prop);
        }
        for (name, desc) in COMMON.iter().chain(self.props) {
            if let Some(p) = props.get_mut(*name) {
                p["description"] = json!(desc);
            }
        }
        // Say which actions use a property only some of them take.
        if matches!(self.select, Select::Key { .. }) && self.routes.len() > 1 {
            for (name, acts) in &used {
                if acts.len() < self.routes.len() {
                    let mut acts = acts.clone();
                    acts.dedup();
                    if let Some(p) = props.get_mut(name) {
                        let d = p["description"].as_str().unwrap_or("").trim_end();
                        let joined = acts.join(", ");
                        p["description"] = json!(if d.is_empty() {
                            format!("({joined})")
                        } else {
                            format!("{d} ({joined})")
                        });
                    }
                }
            }
        }
        let mut required: Vec<String> = Vec::new();
        if let Select::Key { key, default: None } = self.select {
            required.push(key.to_string());
        }
        required.extend(required_by_all.unwrap_or_default());
        json!({ "type": "object", "properties": props, "required": required })
    }

    /// The name and schema the earlier property `name` is listed under on
    /// this route, or `None` when the route does not list it.
    fn listed_as(route: &Route, name: &str, prop: &Value) -> Option<(String, Value)> {
        for arg in route.args {
            match arg {
                Arg::Rename(from, to) if *to == name => {
                    return Some(((*from).to_string(), prop.clone()))
                }
                Arg::Check(from) if name == "check_id" => {
                    return Some((
                        (*from).to_string(),
                        json!({ "type": "string", "description": "The check id or 1-based position." }),
                    ))
                }
                Arg::Check(_) if name == "position" => return None,
                Arg::StableId(from, to, _) if *to == name => {
                    return Some((
                        (*from).to_string(),
                        json!({ "type": "string", "description": "The stable id from `tasqx_get_task`; a position is refused." }),
                    ))
                }
                Arg::StableId(_, _, refused) if refused.contains(&name) => return None,
                Arg::Group(from, keys) if keys.contains(&name) => {
                    let mut p = prop.clone();
                    if let Some(o) = p.as_object_mut() {
                        o.remove("description");
                    }
                    return Some((
                        (*from).to_string(),
                        json!({
                            "type": "object",
                            "description": "",
                            "properties": { name: p },
                        }),
                    ));
                }
                Arg::Fixed(to, _) if *to == name => return None,
                Arg::Unlisted(keys) if keys.contains(&name) => return None,
                _ => {}
            }
        }
        Some((name.to_string(), prop.clone()))
    }
}

/// Whether `args` holds every key of the schema `properties`.
fn names_every(properties: &Value, args: &Map<String, Value>) -> bool {
    properties
        .as_object()
        .is_some_and(|p| p.keys().all(|k| args.contains_key(k)))
}

/// Merge a second action's schema for one property into the first's: the
/// union of `enum` lists, and of a grouped object's `properties`.
fn merge_prop(existing: &mut Value, other: &Value) {
    if let (Some(a), Some(b)) = (
        existing
            .get_mut("properties")
            .and_then(Value::as_object_mut),
        other.get("properties").and_then(Value::as_object),
    ) {
        for (k, v) in b {
            a.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    union_enum(existing, other);
    if let (Some(a), Some(b)) = (existing.get_mut("items"), other.get("items")) {
        union_enum(a, b);
    }
}

fn union_enum(a: &mut Value, b: &Value) {
    if let (Some(Value::Array(x)), Some(Value::Array(y))) = (a.get_mut("enum"), b.get("enum")) {
        for v in y {
            if !x.contains(v) {
                x.push(v.clone());
            }
        }
    }
}

/// Built once, in [`FACADES`] order.
pub(super) static SCHEMAS: LazyLock<Vec<Value>> =
    LazyLock::new(|| FACADES.iter().map(Facade::build_schema).collect());

pub(super) fn schema_of(f: &Facade) -> &'static Value {
    let i = FACADES
        .iter()
        .position(|x| x.name == f.name)
        .expect("a roster facade");
    &SCHEMAS[i]
}

/// How an earlier tool's name is reached now: the new tool and the words
/// that pick its action, for the deprecation note.
pub(super) fn replacement(legacy_name: &str) -> Option<(&'static str, String)> {
    for f in FACADES {
        let actions: Vec<&str> = f
            .routes
            .iter()
            .filter(|r| r.tool == legacy_name)
            .map(|r| r.action)
            .collect();
        let Some(first) = actions.first() else {
            continue;
        };
        let how = match f.select {
            Select::One => String::new(),
            Select::Flag(key) if !first.is_empty() => format!(" with `{key}: true`"),
            Select::Flag(_) => String::new(),
            Select::Key { key, .. } => {
                let quoted: Vec<String> = actions.iter().map(|a| format!("\"{a}\"")).collect();
                format!(" with `{key}: {}`", quoted.join(" | "))
            }
        };
        return Some((f.name, how));
    }
    None
}
