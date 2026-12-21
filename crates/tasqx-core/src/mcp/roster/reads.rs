//! The published tools that only read, so a host can run them without asking.

use super::{act, action, one, Facade, Select};

pub(super) const NEXT: Facade = Facade {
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
};

pub(super) const LIST_TASKS: Facade = Facade {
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
        (
            "limit",
            "Rows per page; default 100, at most 10000, cut to the byte budget.",
        ),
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
};

pub(super) const GET_TASK: Facade = Facade {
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
        (
            "memory_limit",
            "With `brief`: memory hits, default 5, half kept for docs (D147).",
        ),
    ],
    extra: &[(
        "brief",
        "boolean",
        "Answer the brief (D136): prerequisites' conclusions and memory. Default false.",
    )],
    claim: false,
    core: true,
};

pub(super) const SEARCH_MEMORY: Facade = Facade {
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
};

pub(super) const REPORT: Facade = Facade {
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
};

pub(super) const BROWSE: Facade = Facade {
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
        (
            "standing",
            "true: only standing docs; false: the rest (D156).",
        ),
        ("unscoped_only", "Only docs with no project (D250)."),
        ("links", "Only notes holding a link."),
        ("query", "A substring of the body, any case."),
    ],
    extra: &[],
    claim: false,
    core: true,
};
