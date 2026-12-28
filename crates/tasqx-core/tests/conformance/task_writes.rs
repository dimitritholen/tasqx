//! Every method that creates a task or changes its fields or status: the frozen
//! answers.

use crate::case::{case, plain_task, Case};
use crate::vocabulary::{nul, opt, opt_of, req, req_of, Shape, Ty};
use serde_json::json;

/// D236: `task.claim`'s answer — which of claim, renew or takeover it was.
const R_TASK_CLAIM: Shape = &[&[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("op", Ty::Str),
    req("claimed_by", Ty::Str),
    req("claim_expires", Ty::Str),
    req("_rev", Ty::Int),
]];

/// D236: `task.release`'s answer.
const R_TASK_RELEASE: Shape = &[&[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("released_by", Ty::Str),
    req("forced", Ty::Bool),
    req("_rev", Ty::Int),
]];
const R_TASK_ADD: Shape = &[&[
    req("id", Ty::Str),
    req("short_id", Ty::Int),
    req("status", Ty::Str),
    // §4/D21: the project the task actually landed in — for an inherited
    // default this is the only place the caller learns it.
    nul("project", Ty::Str),
    req("urgency", Ty::Num),
    nul("recurrence", Ty::Str),
    // #191, additive (D56): the fields the CLI's inline sugar scanner can
    // silently rewrite (`title`) or fabricate out of nothing (`due`), echoed
    // back so a caller — especially one writing an English title with no
    // human reading the "Added #N" line — can verify what was actually
    // stored rather than trust that the request was applied unchanged.
    req("title", Ty::Str),
    nul("due", Ty::Str),
    req("tags", Ty::Array),
    // tasqx audit #174 (D69 gap): `status` names the EFFECT of an ambiguous
    // `scheduled` (`"in 3 days"`, `"friday"`) without naming the CAUSE — the
    // resolved instant the caller could not have predicted. Additive per
    // D56, the same move D85 already made for `due`.
    nul("scheduled", Ty::Str),
    // #621/D169, additive: this door parses none of the CLI's inline sugar,
    // so a title carrying it is named here. Absent when there is none.
    opt("warnings", Ty::Array),
    // D213, additive: present only when the call named `checks` /
    // `depends_on`. The ids are what `check.set` needs next.
    opt_of(
        "checks",
        Ty::Array,
        &[&[
            req("id", Ty::Str),
            req("body", Ty::Str),
            req("state", Ty::Str),
            req("position", Ty::Int),
        ]],
    ),
    opt("depends_on", Ty::Array),
    opt("blocked", Ty::Bool),
    // D237, additive: always present, empty when nothing looks alike.
    req_of(
        "similar",
        Ty::Array,
        &[&[
            req("id", Ty::Str),
            req("short_id", Ty::Int),
            req("title", Ty::Str),
            req("similarity", Ty::Num),
        ]],
    ),
    // D237, additive: whether the comparison could not run (and `similar`
    // is empty for that reason, not because nothing looks alike).
    req("similar_skipped", Ty::Bool),
    // D238: only when the call named `discovered_from`.
    opt("discovered_from", Ty::Int),
]];
const R_TASK_START: Shape = &[&[
    req("id", Ty::Str),
    req("status", Ty::Str),
    // Null only on the idempotent re-start of a task whose `active_since` is
    // missing; §4 documents the key itself as always present.
    nul("interval_started", Ty::Str),
    // Finding #3 (audit-2026-09): the CLI needs the task's name to echo
    // "Started #144 title" instead of a bare "Started task".
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    // Finding #9 (audit-2026-09): true on the idempotent re-start path, so
    // the CLI can say "already running" instead of "Started" for a request
    // that opened no new interval.
    req("already_running", Ty::Bool),
    // #75: the tasks D6's single-active rule auto-stopped to make room for
    // this one, empty when nothing was displaced (`keep`, or nothing else
    // was running).
    req_of(
        "auto_stopped",
        Ty::Array,
        &[&[
            req("id", Ty::Str),
            req("short_id", Ty::Int),
            req("tracked", Ty::Str),
        ]],
    ),
]];
const R_TASK_STOP: Shape = &[&[
    req("status", Ty::Str),
    req("interval", Ty::Str),
    req("tracked", Ty::Str),
    req("short_id", Ty::Int),
    req("title", Ty::Str),
]];

/// D166: the correction, the total it left and the net of every correction.
const R_TASK_ADJUST_TRACKED: Shape = &[&[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("delta", Ty::Str),
    req("tracked", Ty::Str),
    req("tracked_adjustment", Ty::Str),
    req("_rev", Ty::Int),
]];
const R_TASK_DONE: Shape = &[&[
    req("status", Ty::Str),
    req("completed", Ty::Str),
    req("unblocked", Ty::Array),
    // Present only when the completed task carried a recurrence rule (D2). Not
    // descended into: it is the spawned instance's summary, and `task.add`'s
    // shape already freezes that vocabulary.
    opt("spawned", Ty::Object),
    // D50: present only when the completion self-reported no token counts.
    opt("tokens_hint", Ty::Str),
    // Finding #3 (audit-2026-09): the name of the task that just completed,
    // plus the tracked-vs-estimate comparison that used to require a
    // separate `show`.
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("tracked", Ty::Str),
    nul("estimate", Ty::Str),
    // D150: present only on a completion that overrode still-open blockers.
    // Both keys or neither — the unblocked completion, which is every one that
    // existed before, answers exactly as it did.
    opt("forced", Ty::Bool),
    // The row shape is `task.get`'s `unmet_blockers`, frozen here too: the
    // whole point of reusing that vocabulary is that a client reads blockers
    // one way, and a shape declared without its rows would let the two drift.
    opt_of(
        "blocked_by",
        Ty::Array,
        &[&[req("short_id", Ty::Int), req("title", Ty::Str)]],
    ),
]];
const R_TASK_MODIFY: Shape = &[&[
    req("short_id", Ty::Int),
    req("_rev", Ty::Int),
    // tasqx audit #174 (D69 gap): the RESOLVED value of every field this call
    // named — `due:"friday"` as its ISO instant, `estimate:"90m"` as
    // `PT90M` — because a write that parses ambiguous caller text into a
    // stored value must name what it resolved that text to, on the same
    // rule D69 already applied to `task.reopen`/`report.summary`/
    // `memory.search`. Its own keys are not frozen here: they vary with
    // whatever `set` named on a given call, exactly as `set`'s own keys do.
    req("set", Ty::Object),
    // D385: the title that `set.title` replaced. Absent without a new title.
    opt("previous_title", Ty::Str),
    // #621/D169: the same title warning `task.add` carries, when `set` names
    // a title holding CLI inline sugar. Absent otherwise.
    opt("warnings", Ty::Array),
]];
const R_TASK_BULK: Shape = &[&[
    req("count", Ty::Int),
    req("dry_run", Ty::Bool),
    req_of(
        "tasks",
        Ty::Array,
        &[&[
            req("short_id", Ty::Int),
            req("title", Ty::Str),
            req("_rev", Ty::Int),
            req("results", Ty::Array),
        ]],
    ),
]];

const R_TASK_CANCEL: Shape = &[&[
    req("short_id", Ty::Int),
    req("status", Ty::Str),
    req("unblocked", Ty::Array),
]];
const R_TASK_REOPEN: Shape = &[&[
    req("short_id", Ty::Int),
    req("status", Ty::Str),
    // The inverse of `task.done`'s `unblocked` (D69): the open dependents this
    // reopen put back into `blocked`. Always present, empty when none.
    req("blocked", Ty::Array),
]];

// D238: `of` and `moved_annotations` only on `duplicate`; `unblocked` is
// always present, empty on `accept`.
const R_TASK_TRIAGE: Shape = &[&[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("action", Ty::Str),
    req("status", Ty::Str),
    req("_rev", Ty::Int),
    req("unblocked", Ty::Array),
    opt("of", Ty::Object),
    opt("moved_annotations", Ty::Int),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "task.add",
        "every optional column filled, and an open look-alike so `similar` has a row",
        |e| {
            e.project_create(&json!({ "name": "work" }))
                .expect("create");
            e.task_add(&json!({ "title": "ship the freeze", "project": "work" }))
                .expect("seed a look-alike (D237)");
            json!({
                "title": "ship the freeze",
                "project": "work",
                "priority": "H",
                "due": "2026-07-20T17:00:00Z",
                "scheduled": "2026-07-19T09:00:00Z",
                "wait": "2026-07-18T09:00:00Z",
                "estimate": "PT4H",
                "tags": ["release", "api"],
                "recurrence": "every 3 days",
                "remind": "-1h",
            })
        },
        R_TASK_ADD,
    ),
    case(
        "task.add",
        "#621: a title carrying CLI inline sugar, so `warnings` is observed",
        |e| {
            e.task_add(&json!({ "title": "fix crash +bug due:friday" }))
                .expect("seed a look-alike (D237)");
            json!({ "title": "fix crash +bug due:friday" })
        },
        R_TASK_ADD,
    ),
    case(
        "task.add",
        "D213: checks and depends_on created with the task",
        |e| {
            plain_task(e);
            json!({ "title": "a plain task", "checks": ["tests pass"], "depends_on": [1] })
        },
        R_TASK_ADD,
    ),
    case(
        "task.add",
        "D238: a proposal filed in triage, found while working on another task",
        |e| {
            plain_task(e);
            json!({ "title": "a plain task", "status": "triage", "discovered_from": 1 })
        },
        R_TASK_ADD,
    ),
    case(
        "task.start",
        "pending -> active, auto-stopping another running task (#75)",
        |e| {
            plain_task(e);
            plain_task(e);
            // One holder for both, named, so the MCP path (which stamps
            // its connection's actor on a call naming none) auto-stops
            // #2 exactly as the direct call does: D6 is per holder (D236).
            e.task_start(&json!({ "ref": 2, "actor": "conformance" }))
                .expect("start #2 first");
            json!({ "ref": 1, "keep": false, "client": "conformance", "actor": "conformance" })
        },
        R_TASK_START,
    ),
    case(
        "task.stop",
        "active -> pending, the interval folded into tracked time",
        |e| {
            plain_task(e);
            e.task_start(&json!({ "ref": 1 })).expect("start");
            json!({ "ref": 1 })
        },
        R_TASK_STOP,
    ),
    case(
        "task.claim",
        "a fresh claim with a named lease (D236)",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "lease": "1h", "actor": "agent-1" })
        },
        R_TASK_CLAIM,
    ),
    case(
        "task.release",
        "the holder gives its claim up (D236)",
        |e| {
            plain_task(e);
            e.task_claim(&json!({ "ref": 1, "actor": "agent-1" }))
                .expect("claim");
            json!({ "ref": 1, "actor": "agent-1" })
        },
        R_TASK_RELEASE,
    ),
    case(
        "task.adjust_tracked",
        "a negative correction on a done task (D166)",
        |e| {
            plain_task(e);
            e.task_modify(&json!({ "ref": 1, "set": { "tracked": "3h" } }))
                .expect("tracked");
            e.task_done(&json!({ "ref": 1 })).expect("done");
            json!({ "ref": 1, "delta": "-2h25m", "reason": "idle gap" })
        },
        R_TASK_ADJUST_TRACKED,
    ),
    case(
        "task.done",
        "a recurring completion: `spawned` present, `tokens_hint` present (D50)",
        |e| {
            e.task_add(&json!({
                "title": "water the plants",
                "due": "2026-07-20T17:00:00Z",
                "recurrence": "every 3 days",
            }))
            .expect("add");
            json!({ "ref": 1 })
        },
        R_TASK_DONE,
    ),
    case(
        "task.done",
        "a self-reported completion: neither optional key appears",
        |e| {
            plain_task(e);
            json!({
                "ref": 1,
                "tool": "claude-code",
                "model": "opus",
                "input_tokens": 100,
                "output_tokens": 20,
                "cache_read_tokens": 0,
                "cache_creation_tokens": 0,
                "session_id": "s-1",
                "client": "conformance",
            })
        },
        R_TASK_DONE,
    ),
    case(
        "task.done",
        "D150: a completion forced past an open blocker, so `forced` and `blocked_by` are \
         observed — an optional key no fixture emits is documentation rather than a frozen \
         shape",
        |e| {
            plain_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dep");
            json!({ "ref": 1, "force": true })
        },
        R_TASK_DONE,
    ),
    case(
        "task.modify",
        "a `set` under an expected_rev that matches",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "set": { "priority": "M" }, "expected_rev": 1 })
        },
        R_TASK_MODIFY,
    ),
    case(
        "task.modify",
        "#621: a `set` title carrying CLI inline sugar, so `warnings` is observed",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "set": { "title": "fix it !H est:2h" } })
        },
        R_TASK_MODIFY,
    ),
    case(
        "task.bulk",
        "one change on two tasks (D393)",
        |e| {
            plain_task(e);
            plain_task(e);
            json!({
                "tasks": [{ "ref": 1 }, { "ref": 2 }],
                "changes": [{ "method": "tag.add", "params": { "tags": ["x"] } }],
            })
        },
        R_TASK_BULK,
    ),
    case(
        "task.cancel",
        "cancelling a blocker releases its dependents (D11)",
        |e| {
            plain_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                .expect("dep");
            json!({ "ref": 1 })
        },
        R_TASK_CANCEL,
    ),
    case(
        "task.reopen",
        "done -> pending, with a dependent that goes back to blocked",
        |e| {
            plain_task(e);
            e.task_add(&json!({ "title": "dependent" })).expect("add");
            e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                .expect("dep");
            e.task_done(&json!({ "ref": 1 })).expect("done");
            json!({ "ref": 1 })
        },
        R_TASK_REOPEN,
    ),
    case(
        "task.triage",
        "a proposal marked a duplicate: cancelled, notes moved, linked (D238)",
        |e| {
            plain_task(e);
            e.task_add(&json!({ "title": "again", "status": "triage" }))
                .expect("add");
            json!({ "ref": 2, "action": "duplicate", "of": 1 })
        },
        R_TASK_TRIAGE,
    ),
];
