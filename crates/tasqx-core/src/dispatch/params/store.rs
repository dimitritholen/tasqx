//! The params of the methods over the whole store: reports, export and import,
//! the event log, and what the service says about itself.

use super::{Row, REV};

pub(super) const ROWS: &[Row] = &[
    // The D50 Decision 3 one-shot history repair. `dry_run` defaults to TRUE —
    // report the per-task delta, write nothing — and must be explicitly false
    // to apply; it is the one method in this table built to delete
    // measurement rows.
    ("tokens.recompute", &["dry_run"], false),
    (
        "report.summary",
        &["group_by", "filter", "metrics", "all", "since", "until"],
        false,
    ),
    // D137. No `all`: that param is `report.summary`'s D24 escape hatch for
    // whether CANCELLED work counts, and here a cancellation is a measured
    // outcome rather than noise to exclude — there is nothing for it to turn
    // on. A caller who wants only completions says so in the `filter`.
    (
        "report.outcomes",
        &["group_by", "filter", "metrics", "since", "until"],
        false,
    ),
    (
        "store.export",
        &["filter", "include_unscoped", "out_path"],
        false,
    ),
    (
        "store.import",
        &[
            "tasks",
            "projects",
            "default_project",
            "docs",
            "events",
            "links",
            "notes",
            "dry_run",
            "merge",
            "path",
        ],
        true,
    ),
    // D239: a PR event reported by a caller; tasqx never asks GitHub. `task`
    // overrides the task the branch's `task/<id>-<slug>` names.
    (
        "git.event",
        &["event", "branch", "pr", "sha", "task"],
        false,
    ),
    (
        "event.list",
        &[
            "limit", "ref", "entity", "from", "order", "ops", "statuses", "id",
        ],
        false,
    ),
    // `event.revert` takes NO params, and that is the decision rather than an
    // omission: it undoes the newest event in the log and nothing else, because
    // that is the only position from which the inverse is exact rather than
    // plausible (see engine/undo.rs). A `ref` here would look like a courtesy
    // and would silently reach past whatever happened elsewhere.
    // #638: `ref` + `expected_rev` make undo conditional on nothing having
    // happened since the caller's own write.
    ("event.revert", &["ref", REV], false),
    ("event.steps", &["limit"], false),
    ("reminder.fire", &["ref", "at"], false),
    ("core.capabilities", &[], false),
    // #222: read-only visibility into the opt-in OTLP receiver's buffer — no
    // params, like `event.revert` and `core.capabilities` above.
    ("otlp.status", &[], false),
    // D379: about the one connection of the store, so there is nothing to choose.
    ("sync.status", &[], false),
    ("sync.start", &[], false),
    // D380: one setting of `config.toml`, and no other can be named.
    ("sync.automatic", &["on"], false),
];
