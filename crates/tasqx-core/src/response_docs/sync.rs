//! The daemon's answers about sync (D379): how it stands, and the start of one.

use super::{f, n, o, FieldDoc, MethodShape};

/// `sync.status`'s result.
pub const R_SYNC_STATUS: &[FieldDoc] = &[
    f("set_up", "boolean", "Whether this store syncs."),
    f("encrypted", "boolean", "Whether it has a sync passphrase."),
    n("connector", "string", "The connector it syncs through: `dir` for a folder, `r2` for a bucket, or the name of another one. Null when sync is not set up."),
    n("place", "object", "Where the shared copy is. Null when only the connector knows, when sync is not set up, and when the settings may be those of another store."),
    n("version", "string", "The version of the shared copy at the last sync. Null for a connector other than `dir` and `r2`: nothing that such a one writes is in an answer or an event of the daemon."),
    n("synced_at", "string", "When a sync of this store last ended well, whoever started it."),
    n("problem", "object", "Why every sync would stop before it begins, in the words of that sync: a person has to act. Null when nothing is known to be wrong. What only a sync can find out is in `last.error` and in `automatic.failed`."),
    f("automatic", "object", "How automatic sync stands."),
    n("running", "object", "The sync that runs now, or null."),
    n("last", "object", "How the last sync that this daemon ran ended, one that a client asked for or an automatic one: a later one of either kind takes its place. Null when it ran none since it started, and after a later sync in a terminal, a setup or a disconnect."),
    o("renumbered", "array", "The tasks that the last sync to change a number gave another one here: `id`, `from`, `to` and `title`. The same as in `tasqx sync --status`."),
    o("notes_renumbered", "array", "The same for quick-capture notes, with `text` in place of `title`."),
    o("deduplicated", "array", "The task numbers that are gone, because the task was the same occurrence of a repeating task as another one."),
    o("renumbered_at", "string", "When that sync was. There with any of these three lists."),
];

/// Where a store syncs to.
pub const SYNC_PLACE: &[FieldDoc] = &[
    f("kind", "string", "`folder` or `bucket`."),
    o("path", "string", "The folder. Only with `folder`."),
    o(
        "bucket",
        "string",
        "The name of the bucket. Only with `bucket`.",
    ),
    o(
        "object_key",
        "string",
        "The name of the copy in it. Only with `bucket`.",
    ),
];

/// An error as every method answers one.
pub const SYNC_ERROR: &[FieldDoc] = &[
    f("code", "string", "The error code, as in the `error` of any answer: `bad_request` and `not_found` are for a person, `conflict` can be tried again, `internal` is the rest."),
    f("message", "string", "Why, in the words of `tasqx sync`. It can have more than one line. No secret is in it. When a connector other than `dir` and `r2` failed, it says only that, and that `tasqx sync` in a terminal shows what the connector said."),
    o("data", "object", "More about it. When the sync merged something before it failed, the lists of changed numbers are in here."),
];

/// The automatic sync of a store (D366).
pub const SYNC_AUTOMATIC: &[FieldDoc] = &[
    f("on", "boolean", "Whether `sync.automatic` is on."),
    f(
        "daemon",
        "boolean",
        "Whether a daemon has the store, without which none runs. True in this answer.",
    ),
    o("last", "object", "The last automatic sync that ended well."),
    o(
        "failed",
        "object",
        "Why the last ones failed. Absent once one went well.",
    ),
];

/// An automatic sync that ended well.
pub const SYNC_AUTOMATIC_LAST: &[FieldDoc] = &[
    f("at", "string", "When it ended."),
    f("did", "object", "What it did, in numbers: `version`, `pushed`, `attempts`, `snapshots_merged`, `tasks_new` and `tasks_updated`. `version` is null for a connector other than `dir` and `r2`."),
];

/// Automatic syncs that failed.
pub const SYNC_AUTOMATIC_FAILED: &[FieldDoc] = &[
    f("at", "string", "When the last one failed."),
    f("since", "string", "When the first of them did."),
    f("tries", "integer", "How many failed in a row."),
    f("message", "string", "Why the last one did."),
    f(
        "for_a_person",
        "boolean",
        "Whether trying again changes nothing until a person acts.",
    ),
];

/// A sync under way.
pub const SYNC_RUNNING: &[FieldDoc] = &[
    f("by", "string", "Who started it: `request` for `sync.start`, `automatic` for the daemon by itself, `elsewhere` for another process, such as `tasqx sync` in a terminal."),
    n("since", "string", "When it began. Null for one from elsewhere."),
];

/// A sync that ended.
pub const SYNC_LAST: &[FieldDoc] = &[
    f("at", "string", "When it ended."),
    f("by", "string", "Who started it: `request` or `automatic`."),
    f("ok", "boolean", "Whether it ended well."),
    o("result", "object", "What it did. Only with `ok: true`."),
    o("error", "object", "Why it stopped. Only with `ok: false`."),
];

/// What a sync that ended well did, as `tasqx sync --json` prints it.
pub const SYNC_RESULT: &[FieldDoc] = &[
    f("connector", "string", "The connector it went through."),
    n("version", "string", "The version of the shared copy since. Null for a connector other than `dir` and `r2`."),
    f("pushed", "boolean", "Whether it sent anything. False when the shared copy had it all."),
    f("attempts", "integer", "How often it began again because another computer sent something meanwhile, the first time included."),
    f("snapshots_merged", "integer", "How many copies it merged into this store."),
    f("tasks_new", "integer", "How many tasks came in that this store did not have."),
    f("tasks_updated", "integer", "How many tasks here were changed by it."),
    f("synced_at", "string", "When it ended, as this store keeps it."),
    o("automatic_blocked", "string", "Why automatic sync, which is on, cannot go on from this sync."),
    o("renumbered", "array", "The tasks that it gave another number here: `id`, `from`, `to` and `title`."),
    o("notes_renumbered", "array", "The same for quick-capture notes, with `text` in place of `title`."),
    o("deduplicated", "array", "The task numbers that are gone, because the task was the same occurrence of a repeating task as another one."),
];

/// `sync.start`'s result.
pub const R_SYNC_START: &[FieldDoc] = &[
    f(
        "started",
        "boolean",
        "Whether this call started one. False when one that a client asked for runs already.",
    ),
    f(
        "running",
        "object",
        "The sync that this call started, or the one that it found running.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "sync.status",
        &[
            ("result", R_SYNC_STATUS),
            ("result.place", SYNC_PLACE),
            ("result.problem", SYNC_ERROR),
            ("result.automatic", SYNC_AUTOMATIC),
            ("result.automatic.last", SYNC_AUTOMATIC_LAST),
            ("result.automatic.failed", SYNC_AUTOMATIC_FAILED),
            ("result.running", SYNC_RUNNING),
            ("result.last", SYNC_LAST),
            ("result.last.result", SYNC_RESULT),
            ("result.last.error", SYNC_ERROR),
        ],
    ),
    (
        "sync.start",
        &[("result", R_SYNC_START), ("result.running", SYNC_RUNNING)],
    ),
    (
        "sync.automatic",
        &[
            ("result", SYNC_AUTOMATIC),
            ("result.last", SYNC_AUTOMATIC_LAST),
            ("result.failed", SYNC_AUTOMATIC_FAILED),
        ],
    ),
];
