//! The params of the `project.*` and `task.*` methods.

use super::{Row, REV};

pub(super) const ROWS: &[Row] = &[
    ("project.create", &["name", "description"], false),
    (
        "project.list",
        // D325: the page every other list has.
        &["include_archived", "limit", "offset"],
        false,
    ),
    ("project.use", &["name"], false),
    ("project.archive", &["name"], false),
    ("project.unarchive", &["name"], false),
    (
        "task.add",
        &[
            "title",
            "project",
            "priority",
            "due",
            "scheduled",
            "wait",
            "estimate",
            "tags",
            "recurrence",
            "remind",
            // D213: acceptance criteria and prerequisites created with the task.
            "checks",
            "depends_on",
            // D139: a size gauge over fresh tokens, null for no threshold.
            "budget_tokens",
            // D238: `pending` (the default) or `triage`; the task this one was
            // found while working on (a `derived_from` link); and the tool that
            // proposed it, kept on the `add` event.
            "status",
            "discovered_from",
            "client",
            // D291: the task's first note, written in the same transaction.
            "annotation",
        ],
        false,
    ),
    (
        "task.list",
        // D236: `actor` is who is asking. With `@working` in the filter the
        // list chooses for that caller and leaves out other holders' live
        // claims; any other list is a view and shows them.
        &["filter", "sort", "limit", "offset", "fields", "actor"],
        false,
    ),
    (
        "task.get",
        &[
            "ref",
            "annotations_limit",
            "annotations_offset",
            // D148: a per-annotation body cap IN BYTES. `annotations_limit`
            // bounds rows and cannot bound one row, so a single enormous note
            // was past any byte budget at every page size the bisection could
            // reach. Absent means no cap, exactly as absent `annotations_limit`
            // means the whole history (D63): the bound belongs to the transport
            // that has a payload limit.
            "max_body_bytes",
            "explain",
        ],
        false,
    ),
    // D136. The task half is `task.get`'s own result, so it takes
    // `task.get`'s page and body cap (D148, D220): without a page, a long
    // history left the transport's budget no lever but the memory page, and
    // an oversized brief went out whole. Absent, both mean what they mean on
    // `task.get` — the whole history, every body whole.
    (
        "task.brief",
        &[
            "ref",
            "memory_limit",
            "annotations_limit",
            "annotations_offset",
            "max_body_bytes",
            // D248: the D246 rulings section, and the directory it is for.
            "rulings",
            "workdir",
        ],
        false,
    ),
    // D213. `resume` is the only part that reads beyond `task.list`.
    (
        "task.next",
        &["project", "filter", "resume", "actor"],
        false,
    ),
    // task.start/task.done also take the #12 correlation params: they are
    // stored in the start/done event payloads, the durable per-occurrence
    // record the async token-attribution engine reads later.
    (
        "task.start",
        &[
            "ref",
            "keep",
            "session_id",
            "transcript_path",
            "client",
            // D140: who is asking for the clock. Distinct from `session_id`,
            // which the attribution engine reads to match telemetry — this one
            // is only ever compared with itself.
            "actor",
            // D236: the claim holder, when it is not `actor` — the CLI's
            // `--holder`, which leaves the clock's actor anonymous.
            "holder",
            // #638: the lifecycle verbs take `task.modify`'s guard too.
            REV,
            // D291: claim first, in the start's own transaction, and for how long.
            "claim",
            "lease",
            // D376: end another holder's live claim and start.
            "force_claim",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` stop a task under another holder's claim.
    ("task.stop", &["ref", REV, "actor", "force_claim"], false),
    // D236: a lease on a task; the holder is D140's `actor`, `user` when absent.
    ("task.claim", &["ref", "lease", "actor", REV], false),
    // D236: `force_claim` releases a claim the caller does not hold.
    ("task.release", &["ref", "actor", "force_claim", REV], false),
    // D166: an auditable correction to tracked time, undoable by `undo`.
    ("task.adjust_tracked", &["ref", "delta", "reason"], false),
    // task.done additionally takes the #13 self-report params: any present
    // token count records one self-report measurement in the completing
    // transaction, echoed in the done event payload.
    (
        "task.done",
        &[
            "ref",
            "session_id",
            "transcript_path",
            "client",
            "tool",
            "model",
            // D138: which criteria this completion proved, and the one citation
            // covering them.
            "checks_passed",
            "evidence",
            // D150: complete the task even though its dependencies are still
            // open. Without it, a blocked completion is a `conflict`.
            "force",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            // D167: one unsplit count, for a harness that reports only that.
            "total_tokens",
            REV,
            // D236: who is completing, against a live claim, and the flag
            // that overrides another holder's (`force` stays D150's).
            "actor",
            "force_claim",
            // D291: a delivery note written in the completing transaction.
            "annotation",
        ],
        false,
    ),
    // D236: `actor` and `force_claim` close a task under another holder's
    // claim.
    (
        "task.modify",
        &["ref", "set", REV, "actor", "force_claim"],
        false,
    ),
    ("task.cancel", &["ref", REV, "actor", "force_claim"], false),
    // D393: the same changes on several tasks, as one step.
    ("task.bulk", &["tasks", "changes", "dry_run"], false),
    ("task.reopen", &["ref", REV], false),
    // D238: leave triage — accept, decline (with an optional `reason` note) or
    // mark a duplicate `of` another task.
    (
        "task.triage",
        &["ref", "action", "reason", "of", REV, "actor", "force_claim"],
        false,
    ),
    // D238: the inbox, in one read.
    ("task.triage_list", &["limit", "offset"], false),
];
