//! `task.list`, `task.get`, `task.next`, `task.brief` and the triage inbox: the
//! frozen answers.

use crate::case::{case, plain_task, pr_on, rich_task, scrub_one, self_report, stalled_task, Case};
use crate::memory::MEMORY_HIT_ROW;
use crate::task_rows::{
    TASK_ANNOTATION_PAGE, TASK_BLOCKED, TASK_BLOCKS, TASK_CARD_NOTES, TASK_CHECKS, TASK_CLAIM,
    TASK_CORE, TASK_GET_RELATIONS, TASK_GIT_REFS, TASK_LIST_CLAIM, TASK_LIVE_TIME,
    TASK_SPAWNED_FROM, TASK_STALLED, TASK_STATUS_FLAG, TASK_TOKENS, TASK_URGENCY_BREAKDOWN,
};
use crate::vocabulary::{nul, nul_of, opt, opt_of, req, req_of, Field, Shape, Ty};
use serde_json::json;

const R_TASK_LIST: Shape = &[&[
    req("count", Ty::Int),
    // How many rows MATCHED, against `count`'s how many were RETURNED (D70).
    // Under a limit those differ, and without this one a caller could not tell
    // a complete list from a truncated one.
    req("total", Ty::Int),
    // Nullable rather than absent, exactly as `annotations_next_offset` is: a
    // key that comes and goes makes every client branch on presence, and this
    // one flips on the last page of every walk.
    nul("next_offset", Ty::Int),
    // Whether the STORE has ever held a task, independent of this filter —
    // the fact `list`/`next`/`agenda` need to tell "nothing yet" from
    // "nothing matched" apart (#233).
    req("store_empty", Ty::Bool),
    req_of(
        "tasks",
        Ty::Array,
        &[
            TASK_CORE,
            TASK_LIVE_TIME,
            TASK_BLOCKED,
            TASK_LIST_CLAIM,
            TASK_STATUS_FLAG,
            TASK_STALLED,
        ],
    ),
]];

/// `task.list` under an explicit `fields`, which is the only way `depends_on`
/// reaches a row. The envelope is the same; the row is exactly what was asked
/// for, and nothing else.
const R_TASK_LIST_PROJECTED: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req("store_empty", Ty::Bool),
    req_of(
        "tasks",
        Ty::Array,
        &[&[req("short_id", Ty::Int), req("depends_on", Ty::Array)]],
    ),
]];

/// D139's derived pair, on the reads that assemble a whole task.
///
/// `fresh_tokens` is always present — a spend is a fact about the task whether
/// or not anybody set a threshold to read it against — and `over` is null
/// without a budget, because there is no verdict to give.
const TASK_BUDGET_GAUGE: &[Field] = &[req("fresh_tokens", Ty::Int), nul("over", Ty::Bool)];
const R_TASK_GET: Shape = &[
    TASK_CARD_NOTES,
    TASK_BUDGET_GAUGE,
    TASK_CHECKS,
    TASK_GIT_REFS,
    TASK_CORE,
    TASK_LIVE_TIME,
    TASK_GET_RELATIONS,
    TASK_BLOCKS,
    TASK_SPAWNED_FROM,
    TASK_CLAIM,
    TASK_ANNOTATION_PAGE,
    TASK_TOKENS,
    TASK_BLOCKED,
    TASK_STATUS_FLAG,
    TASK_URGENCY_BREAKDOWN,
    // Finding #8 (audit-2026-09): `why` needs the unmet blockers' titles, not
    // just the `blocked` bool, to explain WHY a task cannot be worked.
    &[req_of(
        "unmet_blockers",
        Ty::Array,
        &[&[req("short_id", Ty::Int), req("title", Ty::Str)]],
    )],
];

// D238: one page of the inbox.
const R_TASK_TRIAGE_LIST: Shape = &[&[
    req_of(
        "tasks",
        Ty::Array,
        &[&[
            req("short_id", Ty::Int),
            req("title", Ty::Str),
            req("created", Ty::Str),
            nul("client", Ty::Str),
            nul("discovered_from", Ty::Object),
        ]],
    ),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
]];

/// D136's neighbourhood rows. `depends_on` carries the prerequisite's newest
/// annotation — nullable, because a prerequisite nobody wrote on is still a
/// prerequisite — and `blocks` deliberately does not: an agent starting work
/// needs what was decided upstream, and `task.done`'s `unblocked` already
/// reports the forward direction when that direction matters.
const BRIEF_PREREQUISITE: &[Field] = &[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
    nul("annotation", Ty::Object),
];
const BRIEF_DEPENDENT: &[Field] = &[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
];
const BRIEF_NEIGHBOURHOOD: &[Field] = &[
    req_of("depends_on", Ty::Array, &[BRIEF_PREREQUISITE]),
    req_of("blocks", Ty::Array, &[BRIEF_DEPENDENT]),
];

/// `memory.search`'s own result, plus the project the brief scoped it to and
/// what D147's reservation did. `matched` is nullable HERE and not there: a
/// task with no searchable word runs no expression at all, and "none ran" is a
/// different answer from "one ran and matched nothing".
///
/// The three D147 rows are REQUIRED, including on that no-expression branch,
/// where they are zero: a field present on one branch and absent on another is
/// a field every reader has to test for.
const BRIEF_MEMORY: &[Field] = &[
    req("count", Ty::Int),
    req("total", Ty::Int),
    req("has_more", Ty::Bool),
    req_of("hits", Ty::Array, &[MEMORY_HIT_ROW]),
    nul("matched", Ty::Str),
    nul("project", Ty::Str),
    req("reserved_docs", Ty::Int),
    req("docs_total", Ty::Int),
    req("annotations_total", Ty::Int),
    // D196 (#838): what the meaning side ran — model, floor and the query
    // text the brief derived — or null when it compared nothing.
    nul_of("semantic", Ty::Object, BRIEF_SEMANTIC),
];
const BRIEF_SEMANTIC: Shape = &[&[
    req("model", Ty::Str),
    req("min_similarity", Ty::Num),
    req("query", Ty::Str),
]];

/// The brief's task half: `task.get`'s result, less `urgency_breakdown`.
///
/// Composed from the same groups [`R_TASK_GET`] is, so there is still one copy
/// of each row to keep in step — but declared, so a key that drifts inside the
/// brief's `task` fails here and in the reference guard rather than passing as
/// an opaque object. `urgency_breakdown` is left out because `task.brief`
/// never forwards `explain`, and an optional key no call can produce freezes
/// nothing.
const R_TASK_BRIEF_TASK: Shape = &[
    TASK_CARD_NOTES,
    TASK_BUDGET_GAUGE,
    TASK_CHECKS,
    TASK_GIT_REFS,
    TASK_CORE,
    TASK_LIVE_TIME,
    TASK_GET_RELATIONS,
    TASK_BLOCKS,
    TASK_SPAWNED_FROM,
    TASK_CLAIM,
    TASK_ANNOTATION_PAGE,
    TASK_TOKENS,
    TASK_BLOCKED,
    TASK_STATUS_FLAG,
    &[req_of(
        "unmet_blockers",
        Ty::Array,
        &[&[req("short_id", Ty::Int), req("title", Ty::Str)]],
    )],
];

/// D170: on a recurrence spawn, the previous occurrence and the first
/// paragraph of its newest note. `completed` is null while that occurrence is
/// open (it was reopened), `delivered` when nobody wrote on it.
const BRIEF_LAST_TIME: &[Field] = &[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    nul("completed", Ty::Str),
    nul("delivered", Ty::Str),
];
const R_TASK_BRIEF: Shape = &[&[
    req_of("task", Ty::Object, R_TASK_BRIEF_TASK),
    req_of("neighbourhood", Ty::Object, &[BRIEF_NEIGHBOURHOOD]),
    req_of("memory", Ty::Object, &[BRIEF_MEMORY]),
    // Present only on a recurrence spawn, like `task.done`'s `spawned`.
    opt_of("last_time", Ty::Object, &[BRIEF_LAST_TIME]),
    // D248: present only with `rulings: true`, and null when there are none.
    Field {
        null_ok: true,
        ..opt("rulings_section", Ty::Str)
    },
]];

/// One resume row of `task.next` (D213): a task and its newest note.
const NEXT_ROW: &[Field] = &[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
    nul_of(
        "note",
        Ty::Object,
        &[&[req("body", Ty::Str), req("created", Ty::Str)]],
    ),
];
const NEXT_STALLED_ROW: &[Field] = &[
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("stalled_since", Ty::Str),
    req("own", Ty::Bool),
    nul("claimed_by", Ty::Str),
    nul("started_by", Ty::Str),
    req("_rev", Ty::Int),
];
const R_TASK_NEXT: Shape = &[&[
    // The row is `task.list`'s own, null when nothing is workable.
    nul_of(
        "task",
        Ty::Object,
        &[
            TASK_CORE,
            TASK_LIVE_TIME,
            TASK_BLOCKED,
            TASK_LIST_CLAIM,
            TASK_STATUS_FLAG,
            TASK_STALLED,
        ],
    ),
    nul("summary", Ty::Str),
    req("store_empty", Ty::Bool),
    req("total", Ty::Int),
    opt_of(
        "active",
        Ty::Array,
        &[
            NEXT_ROW,
            &[nul("active_since", Ty::Str), nul("held_by", Ty::Str)],
        ],
    ),
    opt_of("recent", Ty::Array, &[NEXT_ROW]),
    // D359: only when an active task in scope has had no recent progress.
    opt_of(
        "stalled",
        Ty::Object,
        &[&[
            req("total", Ty::Int),
            req_of("tasks", Ty::Array, &[NEXT_STALLED_ROW]),
        ]],
    ),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "task.next",
        "D213: the pick with its summary, and the resume rows",
        |e| {
            plain_task(e);
            plain_task(e);
            e.annotation_add(&json!({ "ref": 1, "body": "Opening note.\n\nMore." }))
                .expect("annotate");
            e.annotation_add(&json!({ "ref": 2, "body": "Latest note" }))
                .expect("annotate");
            e.task_start(&json!({ "ref": 2, "actor": "agent-a" }))
                .expect("start");
            json!({ "resume": true })
        },
        R_TASK_NEXT,
    ),
    case(
        "task.next",
        "D359: an active task without recent progress",
        |e| {
            stalled_task(e);
            json!({})
        },
        R_TASK_NEXT,
    ),
    case(
        "task.list",
        "D359: the row of an active task without recent progress",
        |e| {
            stalled_task(e);
            json!({})
        },
        R_TASK_LIST,
    ),
    case(
        "task.list",
        "the default projection (no `fields`), with a blocked row",
        |e| {
            rich_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                .expect("dep");
            json!({ "filter": "", "sort": ["-urgency"], "limit": 20 })
        },
        R_TASK_LIST,
    ),
    case(
        "task.list",
        "a window: `offset` past the first row, with `next_offset` still set",
        |e| {
            rich_task(e);
            plain_task(e);
            e.task_add(&json!({ "title": "third" })).expect("add");
            json!({ "sort": ["short_id"], "offset": 1, "limit": 1 })
        },
        R_TASK_LIST,
    ),
    case(
        "task.list",
        "`depends_on` projected, which is the only way it reaches a row",
        |e| {
            rich_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                .expect("dep");
            json!({ "fields": ["short_id", "depends_on"] })
        },
        R_TASK_LIST_PROJECTED,
    ),
    case(
        "task.get",
        "a pending task with tags, a dependency, a CUT annotation, a scrubbed one, a check \
         and a measurement",
        |e| {
            rich_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dep");
            e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                .expect("annotate");
            scrub_one(e, 1);
            pr_on(e, 1);
            // D138: marked, so `evidence` is observed non-null — an
            // optional key no fixture emits is documentation rather than a
            // frozen shape.
            let check = e
                .check_add(&json!({ "ref": 1, "body": "the criterion" }))
                .expect("check");
            e.check_set(&json!({
                "ref": 1,
                "check_id": check["check"]["id"],
                "state": "passed",
                "evidence": "proof"
            }))
            .expect("set");
            e.token_add(&self_report(1)).expect("token");
            // D148: a cap SHORTER than the note, so `body_bytes` and
            // `body_truncated` are actually observed. An optional key no
            // case ever produces is a line of documentation, not a frozen
            // shape — this suite says so itself.
            json!({ "ref": 1, "max_body_bytes": 3 })
        },
        R_TASK_GET,
    ),
    case(
        "task.get",
        "#150: `explain: true` adds the urgency_breakdown the default read omits",
        |e| {
            rich_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dep");
            e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                .expect("annotate");
            scrub_one(e, 1);
            pr_on(e, 1);
            // D138: `checks` is on every `task.get`, so every case that
            // freezes that shape has to emit a row — the suite refuses to
            // freeze a row shape no fixture produces.
            e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                .expect("check");
            e.token_add(&self_report(1)).expect("token");
            json!({ "ref": 1, "explain": true })
        },
        R_TASK_GET,
    ),
    case(
        "task.get",
        "an active task, so `active_since` is pinned on its non-null branch",
        |e| {
            plain_task(e);
            plain_task(e);
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dep");
            e.task_start(&json!({ "ref": 1 })).expect("start");
            e.annotation_add(&json!({ "ref": 1, "body": "still going" }))
                .expect("annotate");
            scrub_one(e, 1);
            pr_on(e, 1);
            e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                .expect("check");
            e.token_add(&self_report(1)).expect("token");
            json!({ "ref": 1 })
        },
        R_TASK_GET,
    ),
    case(
        "task.triage_list",
        "the inbox, one page of two: a proposal with its client and origin (D238)",
        |e| {
            plain_task(e);
            e.task_add(&json!({ "title": "found", "status": "triage",
                                "discovered_from": 1, "client": "agent 1" }))
                .expect("add");
            e.task_add(&json!({ "title": "again", "status": "triage" }))
                .expect("add");
            json!({ "limit": 1 })
        },
        R_TASK_TRIAGE_LIST,
    ),
    case(
        "task.brief",
        "a task with an annotated prerequisite, a dependent, and a memory doc it matches",
        |e| {
            rich_task(e);
            plain_task(e);
            // #1 briefed: #2 is its prerequisite and #3 is what it
            // releases, so BOTH neighbourhood arrays carry a row and both
            // frozen row shapes are actually checked.
            e.task_add(&json!({ "title": "waits on the brief's subject" }))
                .expect("dependent");
            e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                .expect("dependency");
            e.dependency_add(&json!({ "ref": 3, "depends_on": 1 }))
                .expect("dependent edge");
            e.annotation_add(&json!({ "ref": 2, "body": "decided: the envelope is frozen" }))
                .expect("the prerequisite's conclusion");
            // #657: shares "freeze" with the derived query so this is a
            // GENUINE doc hit — it used to reach `hits` only through the
            // subject's own annotation below matching too (the exact
            // self-echo #607 found), which the brief now excludes.
            e.memory_add(&json!({
                "title": "Envelope rules",
                "body": "Every request carries a tasqx version and a method; the freeze holds across releases."
            }))
            .expect("doc");
            // The task half's row shapes are frozen too, so #1 needs a
            // row in every array `task.get` answers with, and the search
            // needs a hit — a row shape no fixture produces is unchecked.
            // The cap is shorter than the note so D148's markers show.
            // D220: two notes and a page of one, so the task half's
            // `annotations_next_offset` is observed as a number on the
            // brief and not only as `task.get`'s.
            e.annotation_add(&json!({ "ref": 1, "body": "an older note" }))
                .expect("annotate the subject");
            e.annotation_add(&json!({ "ref": 1, "body": "shipping the freeze today" }))
                .expect("annotate the subject");
            // D170's `last_time` is present only on a recurrence spawn, so
            // #1 is made one — through `store.import`, the door that writes
            // `spawned_from` directly — naming #2 as its predecessor.
            // Before the scrub: an import replaces the annotations
            // wholesale and would take the tombstone with it.
            let mut doc = e.store_export(&json!({})).expect("export to edit");
            let tasks = doc["tasks"].as_array_mut().expect("tasks");
            let predecessor = tasks.iter().find(|t| t["short_id"] == 2).expect("#2")["id"].clone();
            let subject = tasks.iter_mut().find(|t| t["short_id"] == 1).expect("#1");
            subject["spawned_from"] = predecessor;
            e.store_import(&doc).expect("re-import as a spawn");
            scrub_one(e, 1);
            pr_on(e, 1);
            e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                .expect("check");
            e.token_add(&self_report(1)).expect("token");
            // D248: an unscoped standing ruling, so `rulings: true`
            // answers a `rulings_section` string.
            e.memory_add(&json!({
                "title": "Standing ruling",
                "body": "Quarterly key rotation.",
                "standing": true
            }))
            .expect("standing doc");
            json!({ "ref": 1, "max_body_bytes": 3, "annotations_limit": 1, "rulings": true })
        },
        R_TASK_BRIEF,
    ),
];
