//! The params of the `memory.*` and `note.*` methods.

use super::{Row, REV};

pub(super) const ROWS: &[Row] = &[
    (
        "memory.add",
        // #101: `standing` marks a doc that belongs in every session of its
        // scope until retracted, not one retrieval has to rediscover.
        &["title", "body", "source", "project", "standing"],
        false,
    ),
    (
        "memory.search",
        &[
            "query",
            "limit",
            // D292: the page start, answered back as `next_offset`.
            "offset",
            "scope",
            "raw",
            "project",
            "include_unscoped",
            // D240: only docs whose stored source starts with this.
            "source_prefix",
            // D196: words, meaning or both, and the meaning side's floor.
            "mode",
            "min_similarity",
            // D235: the caller's checkout, which `stale_refs` is checked in.
            "workdir",
        ],
        false,
    ),
    (
        "memory.get",
        &["id", "workdir", "max_body_bytes", "body_offset"],
        false,
    ),
    ("memory.remove", &["id"], false),
    // #657: `project` scopes the whole batch, the same additive shape
    // `memory.add`'s own `project` already has.
    // D357: `path` in place of `docs` has the engine read the files itself.
    ("memory.import", &["docs", "path", "project"], false),
    // #789: the sweep takes no scope and no path — it re-reads what the store
    // already says it imported (D180). D357: `id` narrows it to one doc.
    ("memory.refresh", &["dry_run", "id"], false),
    // D332: the standing rulings, packed; `workdir` is the caller's directory.
    ("memory.rulings", &["workdir", "ref", "max_bytes"], false),
    (
        "memory.list",
        &[
            "limit",
            "offset",
            "project",
            "standing",
            "include_unscoped",
            "unscoped_only",
        ],
        false,
    ),
    (
        "memory.update",
        &["id", "title", "body", "source", "project", "standing", REV],
        false,
    ),
    // D241: quick-capture notes, outside tasks and memory alike.
    ("note.add", &["body", "project"], false),
    (
        "note.list",
        &[
            "status",
            "links",
            "query",
            "project",
            "limit",
            "offset",
            "max_body_bytes",
        ],
        false,
    ),
    ("note.get", &["id", "max_body_bytes"], false),
    (
        "note.update",
        &["id", "body", "project", "status", REV],
        false,
    ),
    ("note.remove", &["id", REV], false),
    ("note.promote", &["id", "to", "title", REV], false),
];
