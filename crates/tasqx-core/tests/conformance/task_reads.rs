//! `task.list`, `task.get`, `task.next`, `task.brief` and the triage inbox: the
//! frozen answers.

use crate::memory::MEMORY_HIT_ROW;
use crate::task_rows::{
    TASK_ANNOTATION_PAGE, TASK_BLOCKED, TASK_BLOCKS, TASK_CARD_NOTES, TASK_CHECKS, TASK_CLAIM,
    TASK_CORE, TASK_GET_RELATIONS, TASK_GIT_REFS, TASK_LIST_CLAIM, TASK_LIVE_TIME,
    TASK_SPAWNED_FROM, TASK_STATUS_FLAG, TASK_TOKENS, TASK_URGENCY_BREAKDOWN,
};
use crate::vocabulary::{nul, nul_of, opt, opt_of, req, req_of, Field, Shape, Ty};

pub(super) const R_TASK_LIST: Shape = &[&[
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
        ],
    ),
]];

/// `task.list` under an explicit `fields`, which is the only way `depends_on`
/// reaches a row. The envelope is the same; the row is exactly what was asked
/// for, and nothing else.
pub(super) const R_TASK_LIST_PROJECTED: Shape = &[&[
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
pub(super) const R_TASK_GET: Shape = &[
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
pub(super) const R_TASK_TRIAGE_LIST: Shape = &[&[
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
pub(super) const R_TASK_BRIEF: Shape = &[&[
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
pub(super) const R_TASK_NEXT: Shape = &[&[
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
]];
