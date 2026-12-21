//! The §7 tool surface, one `const fn` per tool, grouped by area.
//!
//! [`super::TOOL_SPECS`] lists these calls in `tools/list` order; that order
//! is what a client sees, so a new tool is a fn here AND a line there. Each fn
//! is `const` so the table stays a plain `static` built at compile time, its
//! schemas still `LazyLock`s that render on first read (#43).

use std::sync::LazyLock;

use serde_json::json;

use super::{
    enum_of, lifecycle_rev_schema, max_body_bytes_schema, modifiable_fields_schema, ref_schema,
    when_schema, with_correlation, CutBodyRead, ListPage, Prep, Present, Render, RevPin, ToolSpec,
    ANNOTATION_BODY_CAP, ANNOTATION_PAGE, LIST_DEFAULT_FIELDS, LIST_PAGE, MEMORY_LIST_PAGE,
    NOTE_LIST_BODY_CAP, START_MEMORY_LIMIT,
};
use crate::engine::{
    Engine, MEMORY_MIN_SIMILARITY, MEMORY_SCOPES, MEMORY_SEARCH_MAX_LIMIT, MEMORY_SEARCH_MODES,
    NOTE_LIST_STATUSES, NOTE_PROMOTE_TARGETS, NOTE_STATUSES, OUTCOME_METRICS, SORT_KEYS,
    SUMMARY_GROUP_BY, SUMMARY_METRICS, TASK_FIELDS,
};
use crate::types::Priority;

// ---- reads -----------------------------------------------------------------

pub(super) const fn list_tasks() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_tasks",
        method: "task.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            list_page: Some(ListPage::Tasks),
            ..Prep::NONE
        },
        present: Present {
            working_rulings: true,
            ..Present::NONE
        },
        description: "List tasks matching a filter-DSL query — the CLI's grammar, e.g. \
            \"project:work status:pending +api due.before:tomorrow\". Paged: the response \
            carries `count`, `total` and `next_offset`, null once nothing is left. Rows \
            carry a default field set unless you name `fields` (D152).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "filter": {
                        "type": "string",
                        "description": "Filter DSL, e.g. \"status:pending +api\". \"@working\" is the actionable set. Bare words match the title (\"memory explorer\" as a phrase); \"status:any\" is every status. Omit it (or send \"\") for every task."
                    },
                    "actor": {
                        "type": "string",
                        "description": "Who chooses: under @working, others' claims are hidden (D236)."
                    },
                    // No `enum` here: a key may carry a `-` prefix, which a
                    // plain enum of the bare names would forbid. The valid set
                    // is still stated once, rendered from SORT_KEYS, so an
                    // agent reads the same list the engine validates against
                    // instead of guessing and being refused.
                    "sort": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": format!(
                            "Sort keys, e.g. [\"-urgency\", \"due\"]; \"-\" descends. Valid: {}. \
                             An unknown key is rejected.",
                            SORT_KEYS.join(", ")
                        )
                    },
                    // `minimum: 0`, not 1: `opt_u64` accepts 0 and the engine's
                    // own refusal for a negative limit says "send 0 or more".
                    // A schema that contradicts the sentence the engine prints
                    // denies an agent a call that works.
                    "limit": {
                        "type": "integer",
                        "minimum": 0,
                        "description": format!(
                            "Rows to return. Omit for this tool's page ({LIST_PAGE}), shrunk \
                             to fit the response byte budget; a named limit is honoured up \
                             to {max_limit}.",
                            max_limit = crate::engine::task::MAX_TASK_LIST_LIMIT
                        )
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Matching rows to skip; pass the previous \
                             `next_offset`. Ordering is stable across pages."
                    },
                    "fields": {
                        "type": "array",
                        "items": { "type": "string", "enum": enum_of(TASK_FIELDS.iter().map(String::as_str)) },
                        "description": format!(
                            "Restrict each row to these fields. Omit for {default}, with \
                             null-valued keys dropped; send [] for the whole row.",
                            default = LIST_DEFAULT_FIELDS.join(", ")
                        )
                    }
                }
            })
        }),
    }
}

pub(super) const fn get_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_get_task",
        method: "task.get",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            annotation_page: true,
            body_cap: Some(ANNOTATION_BODY_CAP),
            ..Prep::NONE
        },
        present: Present {
            render: Some(Render::Detail),
            ..Present::NONE
        },
        description: "Get one task's full detail: fields, tags, annotations, \
            dependencies. Annotations come back in pages counted from the newest, oldest \
            first within a page — the response carries `annotations_total`, and \
            `annotations_next_offset` whenever older ones were left out.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "annotations_limit": {
                        "type": "integer",
                        "minimum": 0,
                        "description": format!(
                            "Most-recent annotations to return; omit for this tool's page \
                             ({ANNOTATION_PAGE}). An over-budget page is cut to what fits and \
                             the view names the `annotations_offset` for the rest; \
                             `include_json: true` spends that budget first. 0 returns none."
                        )
                    },
                    "max_body_bytes": max_body_bytes_schema(),
                    "include_json": {
                        "type": "boolean",
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE: it is one result twice and you \
                             read the view (D151). True when a SCRIPT parses this."
                    },
                    "view": {
                        "type": "string",
                        "enum": enum_of(["markdown", "card"]),
                        "description": "How the rendered block is spelled. Default \
                             \"markdown\", the view YOU read; \"card\" is the D146 72-column \
                             box card in a text fence, for a PERSON deciding on the task (D164), \
                             and quotes only the first annotation."
                    },
                    "annotations_offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Annotations to skip, counted back from the newest; \
                            pass the previous `annotations_next_offset`."
                    },
                    "explain": {
                        "type": "boolean",
                        "description": "Add `urgency_breakdown` (`priority`, `due_proximity`, \
                            `age`, `total`) — the terms `urgency` sums (D1). Default false."
                    }
                },
                "required": ["ref"]
            })
        }),
    }
}

// D136. Read-scoped like every other orientation tool, and deliberately
// NOT a flag on `tasqx_get_task`: the two answer different questions
// ("what is this task" vs "what do I need before starting it"), and a
// flag that swings one result between two shapes is a method with two
// shapes and one name.
pub(super) const fn brief_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_brief_task",
        method: "task.brief",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            annotation_page: true,
            body_cap: Some(ANNOTATION_BODY_CAP),
            ..Prep::NONE
        },
        present: Present {
            strip_rank_at: Some("/memory/hits"),
            render: Some(Render::Brief),
            ..Present::NONE
        },
        description: "Everything you need before starting one task, in ONE call (D136): \
            the task, the tasks it depends on with what each of THEM concluded, what it \
            blocks, and memory found under a query tasqx derives from the task's title, \
            tags and project. Use tasqx_get_task when you only need the task.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": { "type": "string", "description": "Task short_id or UUID." },
                    "memory_limit": {
                        "type": "integer",
                        "description": format!(
                            "Memory hits to return; default {}. Half the slots (rounded up) \
                             are reserved for knowledge docs, annotations fill the rest, and \
                             either kind takes the other's unused slots.",
                            crate::engine::BRIEF_MEMORY_LIMIT
                        )
                    },
                    "include_rank": {
                        "type": "boolean",
                        "description": "Add the fused `rank` and `score` to each memory hit; \
                             default false, and visible only in the `include_json` block. \
                             LOWER `rank` is the better match and hits arrive sorted best-first."
                    },
                    "annotations_limit": {
                        "type": "integer",
                        "minimum": 0,
                        "description": format!(
                            "The task's most-recent annotations, as on tasqx_get_task; \
                             default {ANNOTATION_PAGE}. Over budget, memory is cut first, \
                             then this page (D220)."
                        )
                    },
                    "annotations_offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Annotations to skip from the newest, as on tasqx_get_task."
                    },
                    "max_body_bytes": max_body_bytes_schema(),
                    "include_json": {
                        "type": "boolean",
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE: it is the brief again, snippets \
                             included (D151). True when a script parses this."
                    },
                    "view": {
                        "type": "string",
                        "enum": enum_of(["markdown", "card"]),
                        "description": "How the TASK HALF is spelled. Default \"markdown\", \
                             the view YOU read; \"card\" is the D146 72-column box card in a \
                             text fence, for a PERSON deciding on the task (D164). Prerequisites \
                             and memory hits stay markdown."
                    }
                },
                "required": ["ref"]
            })
        }),
    }
}

// D213. `tasqx next` over MCP, with the resume half folded in: the pick
// and "where was I" are one question asked at the start of a session.
pub(super) const fn next() -> ToolSpec {
    ToolSpec {
        name: "tasqx_next",
        method: "task.next",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present {
            render: Some(Render::Next),
            ..Present::NONE
        },
        description: "The ONE task to work on now (D213): the most urgent unblocked task, \
            as `tasqx next` picks it, with the first paragraph of its opening note. With \
            `resume: true` it also lists the active tasks (and who holds each clock) and \
            the five open tasks annotated most recently, each with the start of its newest \
            note and when it was written. Use tasqx_list_tasks for more than one.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Limit the pick to this project." },
                    "filter": {
                        "type": "string",
                        "description": "Filter DSL ANDed onto `@working`, e.g. `+mcp`."
                    },
                    "resume": {
                        "type": "boolean",
                        "description": "Also answer \"where did I leave off\": active tasks and \
                             recently annotated open tasks in the same scope. Default false."
                    },
                    "actor": {
                        "type": "string",
                        "description": "Who chooses: others' claims are skipped (D236)."
                    },
                    "include_json": {
                        "type": "boolean",
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE (D151)."
                    }
                }
            })
        }),
    }
}

pub(super) const fn summary() -> ToolSpec {
    ToolSpec {
        name: "tasqx_summary",
        method: "report.summary",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Aggregate report grouped by project, status or priority. Pure read.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "group_by": {
                        "type": "string",
                        "enum": enum_of(SUMMARY_GROUP_BY),
                        "description": format!("Grouping axis. Optional; defaults to {}.", SUMMARY_GROUP_BY[0])
                    },
                    "filter": { "type": "string", "description": "Optional filter DSL to scope the report." },
                    "all": {
                        "type": "boolean",
                        "description": "Count cancelled tasks too. By default a report with no status term skips cancelled only — done work always counts (D24)."
                    },
                    "metrics": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "enum": enum_of(SUMMARY_METRICS)
                        },
                        "description": "Extra columns per group. Omit and each group carries \
                             only `count`: every other metric is opt-in here, unlike \
                             `tasqx report`."
                    },
                    "since": {
                        "type": "string",
                        "description": "Window `tracked_total` and the token buckets to spend at or after this instant, not the task's lifetime total — a different axis from `filter`'s `completed.*` terms (D97)."
                    },
                    "until": {
                        "type": "string",
                        "description": "The other end of `since`: excludes anything at or after this instant. Together they window WHEN the spend happened."
                    }
                }
            })
        }),
    }
}

// Read-scoped on purpose (D137), for the reason `tasqx_search_memory`
// is: an agent with no write access should still be able to see its own
// record. A retrospective that can cite the project's rework rate is
// answering from evidence rather than from its memory of the session,
// which is the failure mode `docs/guides/self-improving-agent.md`
// already names.
pub(super) const fn outcomes() -> ToolSpec {
    ToolSpec {
        name: "tasqx_outcomes",
        method: "report.outcomes",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "How the work went rather than what it cost: rework, estimate \
            calibration, token cost, unannotated completions, started-then-cancelled \
            work, `forced` (overrode blockers), `unbriefed`. \
            Every rate carries the `n` it was computed over. Scope is tasks that CLOSED; \
            `tasqx_summary` reads work in flight.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "group_by": {
                        "type": "string",
                        "enum": enum_of(SUMMARY_GROUP_BY),
                        "description": format!("Grouping axis. Optional; defaults to {}.", SUMMARY_GROUP_BY[0])
                    },
                    "filter": { "type": "string", "description": "Optional filter DSL to scope the report — `tasqx_list_tasks`' grammar." },
                    "metrics": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "enum": enum_of(OUTCOME_METRICS)
                        },
                        "description": "Which metrics to emit. Omit for ALL of them; naming \
                             none does not mean a bare count here."
                    },
                    "since": {
                        "type": "string",
                        "description": "Only count tasks that closed at or after this instant. \
                             `since`/`until` window WHEN THE TASK CLOSED, not when spend \
                             happened."
                    },
                    "until": {
                        "type": "string",
                        "description": "The other end of `since`: excludes tasks that closed at or after this instant."
                    }
                }
            })
        }),
    }
}

pub(super) const fn list_projects() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_projects",
        method: "project.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "List projects by name, paged like `tasqx_list_tasks` (D325). Excludes \
            archived ones by default.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "include_archived": { "type": "boolean" },
                    "limit": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Projects to return; default all. Over MCP, cut to the byte budget."
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Projects to skip; pass the last `next_offset`."
                    }
                }
            })
        }),
    }
}

// Read, deliberately (D41): consulting knowledge mutates nothing, so a
// read-only agent gets it too.
pub(super) const fn search_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_search_memory",
        method: "memory.search",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            session_workdir: true,
            ..Prep::NONE
        },
        present: Present {
            strip_rank_at: Some("/hits"),
            ..Present::NONE
        },
        description: "Search memory — imported docs and task annotations — by meaning and \
            words, fused (D196); each hit's `via` says which matched. Words match by STEM; \
            a hit with only some of them says `partial: true` and makes `relaxed: true` \
            (D193). `matched` is the all-words expression, `matched_any` the any-word one. \
            `mode: lexical` forces exact words; an id like `D41` is matched by words alone. \
            A hit is an excerpt: `tasqx_get_memory` reads a doc (a long one in slices), \
            `tasqx_get_task` an annotation. `hits` is sorted best-first (LOWER `rank` is better); `total` and \
            `has_more` say what `limit` cut. A doc hit adds `stale` (D180) and \
            `stale_refs` (D235).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Plain-text search words. Matched as quoted phrases, so hyphens and dots are safe."
                    },
                    // No `minimum` bound: `query` is required, so the one-key
                    // boundary probe in the minimum guard could never test it.
                    "limit": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": MEMORY_SEARCH_MAX_LIMIT,
                        "description": "Max hits; default 10. `total`/`has_more` say what this left out."
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Hits to skip; pass the previous `next_offset` (D292)."
                    },
                    "scope": {
                        "type": "string",
                        "enum": enum_of(MEMORY_SCOPES),
                        "description": format!("What to search. Optional; defaults to {}.", MEMORY_SCOPES[0])
                    },
                    "raw": {
                        "type": "boolean",
                        "description": "Pass the query through as FTS5 syntax (words only: needs mode lexical or none). Invalid syntax is bad_request."
                    },
                    "mode": {
                        "type": "string",
                        "enum": enum_of(MEMORY_SEARCH_MODES),
                        "description": "Default hybrid: meaning and words. lexical: words only."
                    },
                    "min_similarity": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 1,
                        "description": format!("Meaning floor; default {MEMORY_MIN_SIMILARITY:.2}.")
                    },
                    "project": {
                        "type": "string",
                        "description": "Scope to one project: docs stored with it, and annotations whose task carries it. Omit to search every project."
                    },
                    "include_unscoped": {
                        "type": "boolean",
                        "description": "Widen a `project` scope to docs and annotations with \
                             NO project — what `tasqx memory import` produces. Never admits \
                             another project's. Refused without `project`."
                    },
                    "source_prefix": {
                        "type": "string",
                        "description": "Docs whose source starts with this, literally (D240)."
                    },
                    "include_rank": {
                        "type": "boolean",
                        "description": "Add the fused `rank` and `score` to each hit. Default \
                             false. LOWER `rank` is better and `hits` is already sorted \
                             best-first, so never use it as a threshold (D154)."
                    }
                },
                "required": ["query"]
            })
        }),
    }
}

pub(super) const fn list_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_memory",
        method: "memory.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep { list_page: Some(ListPage::Docs), ..Prep::NONE },
        present: Present { narrow_docs: true, ..Present::NONE },
        description: "Browse memory docs without a query, which `tasqx_search_memory` \
            needs. Newest-modified first, paged like `tasqx_list_tasks`. A row is `id`, `title`, `source` and `modified`, \
            enough to RECOGNISE a doc; `include_preview: true` adds the rest, and \
            `tasqx_get_memory` reads one (D154).",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "minimum": 0,
                    "description": format!(
                        "Rows to return; default {MEMORY_LIST_PAGE}."
                    )
                },
                "include_preview": {
                    "type": "boolean",
                    "description": "Return the whole engine row (`project`, `created`, `_rev`, \
                         `body_preview`, `body_truncated`), not four fields. Default false (D154)."
                },
                "offset": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Docs to skip; pass the last `next_offset`."
                },
                "project": {
                    "type": "string",
                    "description": "Only docs stored with this project; omit for all."
                },
                "standing": {
                    "type": "boolean",
                    "description": "true: only standing docs; false: only the rest (D156)."
                },
                "include_unscoped": {
                    "type": "boolean",
                    "description": "Also docs with no project; needs `project` (D250)."
                },
                "unscoped_only": {
                    "type": "boolean",
                    "description": "Only docs with no project; excludes `project` (D250)."
                }
            }
        })),
    }
}

pub(super) const fn get_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_get_memory",
        method: "memory.get",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            session_workdir: true,
            body_cap: Some(ANNOTATION_BODY_CAP),
            ..Prep::NONE
        },
        present: Present {
            fit_body: true,
            ..Present::NONE
        },
        description: "Read one knowledge doc by the `id` a search hit carries — \
            `tasqx_search_memory` returns only an excerpt. A body over `max_body_bytes` \
            is cut and marked `body_truncated` with `body_bytes`; `next_body_offset` \
            reads on (D305). An annotation id is refused, naming its task.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The doc UUID, as a search hit or `tasqx_add_memory` prints it."
                    },
                    "max_body_bytes": { "type": "integer", "minimum": 0, "description": format!("Cap the body at this many bytes, never below one character. Over MCP the default is {ANNOTATION_BODY_CAP}, cut further to the response budget; the JSON API answers the whole body unless this or `body_offset` is given (D305).") },
                    "body_offset": { "type": "integer", "minimum": 0, "description": "Start the body at this byte, stepped back to a character boundary: a cut's `next_body_offset` (D305)." }
                },
                "required": ["id"]
            })
        }),
    }
}

// ---- writes ----------------------------------------------------------------

pub(super) const fn add_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_task",
        method: "task.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep {
            add_status: true,
            stamp_client: Some("client"),
            ..Prep::NONE
        },
        present: Present {
            created_rulings: true,
            ..Present::NONE
        },
        description: "Create a task. Returns short_id, urgency and status — `backlog` \
            while `scheduled` or `wait` is in the future, outside `@working`; `triage` for \
            a proposal (D238) — plus the stored title, due, tags and resolved `scheduled`, \
            to check a parsed date. CLI sugar in the title adds a `warnings` \
            entry. `checks` and `depends_on` are created in the same transaction (D213) \
            and echoed back, checks with ids. `similar`: up to three open look-alikes \
            (D237).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Stored verbatim: CLI sugar (`+tag`, `due:`, `!prio`) \
                            is not parsed; use the fields below."
                    },
                    "project": { "type": "string" },
                    "priority": {
                        "type": "string",
                        "enum": enum_of(Priority::ALL.map(Priority::as_str)),
                        "description": "Priority: H (high), M (medium), or L (low)."
                    },
                    // Every date field names the SAME grammar, because they all
                    // run through `datetime::parse_when` (D33). Advertising
                    // RFC3339 alone was a schema narrower than the engine: an
                    // agent would never send `tomorrow`, which works. What the
                    // grammar cannot say is which field to reach for, so each
                    // one now leads with its own effect — see `when_schema`.
                    "due": when_schema(
                        "The deadline; drives urgency and anchors relative reminders, and \
                         never hides the task."
                    ),
                    "scheduled": when_schema(
                        "When you intend to start; a future value holds the task in \
                         `backlog` until it arrives."
                    ),
                    "wait": when_schema(
                        "Hides the task until then, in `backlog` like `scheduled` but \
                         meaning \"not my problem yet\"."
                    ),
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "checks": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Acceptance criteria, created open with the task (D213)."
                    },
                    "depends_on": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Short_ids or UUIDs this task waits on (D213). An \
                            unknown one refuses the whole add."
                    },
                    "estimate": { "type": "string", "description": "Duration: \"4h\", \"90m\", \"1h30m\", \"2d\", \"1w\", or ISO-8601 \"PT4H\"." },
                    "recurrence": {
                        "type": "string",
                        "description": "Recurrence rule (D2 subset): \"daily\", \"every 3 days\", \"weekly on mon,wed\", \"monthly on day 15\", \"monthly on the last friday\"."
                    },
                    "remind": {
                        "type": "string",
                        "description": "Reminder: a signed offset from `due` (\"-1h\", \"-30m\", \"-2d\", \"+15m\") or an absolute date in the `due` grammar."
                    },
                    "budget_tokens": {
                        "type": "integer",
                        "description": "Token budget (D139): a size gauge over FRESH tokens — \
                            input, output, cache creation, never cache reads. It STOPS \
                            NOTHING; a blown budget signals a task too big to hand over \
                            whole. `tasqx_get_task` reports `over` against it."
                    },
                    "status": {
                        "type": "string",
                        "enum": ["pending", "triage"],
                        "description": "triage: a proposal, outside @working (D238)."
                    },
                    "discovered_from": { "type": "string" },
                    "annotation": { "type": "string", "description": "The task's first note, in the same transaction (D291)." },
                    "client": { "type": "string" }
                },
                "required": ["title"]
            })
        }),
    }
}

pub(super) const fn modify_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_modify_task",
        method: "task.modify",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep {
            pin_rev: Some(RevPin::Task),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "Change fields on a task via a `set` map. Returns `{short_id, _rev, \
            set}`, where `set` echoes the RESOLVED value stored for each field named. \
            Optimistic concurrency is ON: when `expected_rev` is omitted this server pins \
            the task's current `_rev`, so a concurrent edit is a `conflict` naming both \
            revs rather than a silent overwrite, and there is no way to opt out. On \
            `conflict`, re-read the task, re-apply, retry (D75).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "set": {
                        "type": "object",
                        "description": "Field → new value, e.g. {\"priority\":\"M\",\"due\":\"2026-07-22T17:00:00+02:00\"}; null clears a field.",
                        "properties": modifiable_fields_schema()
                    },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the task's current `_rev` when omitted; pass it to pin a rev you read earlier. There is no last-writer-wins mode." },
                    "actor": { "type": "string", "description": "Holder (D236)." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref", "set"]
            })
        }),
    }
}

pub(super) const fn complete_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_complete_task",
        method: "task.done",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep { stamp_client: Some("client"), ..Prep::NONE },
        present: Present { retro: true, closing_card: true, ..Present::NONE },
        description: "Mark a task done. Returns any tasks its completion newly unblocked. \
            Report what this task cost via the *_tokens params, or `total_tokens` alone when \
            you only know one number (D167): a transcript measurement wins when tasqx finds \
            the session that ran this task, and self-report is the fallback, graded `medium` \
            because nothing can check it (D50, D188). `tool`/`model` are recorded on the \
            event even with no count. Open dependencies are a `conflict` unless `force` (D150, counted by \
            `tasqx_outcomes`); another holder's claim, unless `force_claim` (D236). \
            `view: \"card\"` leads with the task's box card (D153), for a person deciding on \
            it; a routine completion needs none (D164).",
        // The token-count fields carry no `minimum`: the numeric-minimum
        // drift guard cannot probe a bound on a tool with required args,
        // so the floor lives in the engine (opt_u64 refuses negatives)
        // and the description says "0 or more".
        schema: LazyLock::new(|| with_correlation(json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                "expected_rev": lifecycle_rev_schema(),
                "tool": {
                    "type": "string",
                    "description": "The AI tool doing the work, free-form (e.g. \
                        \"claude-code\"). Also names a token measurement, defaulting \
                        to `client`."
                },
                "model": {
                    "type": "string",
                    "description": "The model doing the work, e.g. \"claude-opus-5\". \
                        Recorded with or without token counts."
                },
                "input_tokens": {
                    "type": "integer",
                    "description": "Self-reported input tokens (0 or more)."
                },
                "output_tokens": {
                    "type": "integer",
                    "description": "Self-reported output tokens (0 or more)."
                },
                "cache_read_tokens": {
                    "type": "integer",
                    "description": "Self-reported cache-read tokens (0 or more)."
                },
                "cache_creation_tokens": {
                    "type": "integer",
                    "description": "Self-reported cache-creation tokens (0 or more)."
                },
                "total_tokens": {
                    "type": "integer",
                    "description": "One unsplit count, instead of the four (D167)."
                },
                "checks_passed": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Ids of the acceptance criteria this work proved (D138). \
                        Completing with criteria open or failed is not refused, but \
                        `checks_hint` says so and `tasqx_outcomes` counts it unproven."
                },
                "evidence": {
                    "type": "string",
                    "description": "One citation covering `checks_passed`: a test name, an \
                        excerpt of output, a commit sha."
                },
                "annotation": { "type": "string", "description": "A delivery note, in the same transaction (D291)." },
                "force": {
                    "type": "boolean",
                    "description": "Past open dependencies (D150)."
                },
                "actor": { "type": "string" },
                // D155's per-tool cap: these two are described in the tool's
                // description and in the API page's fallback table.
                "force_claim": { "type": "boolean" },
                "view": {
                    "type": "string",
                    "enum": enum_of(["markdown", "card"]),
                    "description": "\"card\" puts the D146 box card of the task AS \
                        COMPLETED, in a text fence, before the JSON, for a PERSON deciding \
                        on it (D164). Default \"markdown\": the JSON alone."
                },
                "include_retro": {
                    "type": "boolean",
                    "description": "Add the `retro` block (D222). Default true."
                }
            },
            "required": ["ref"]
        }))),
    }
}

pub(super) const fn cancel_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_cancel_task",
        method: "task.cancel",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D114 narrows D67's UNEXPOSED_METHODS placement of task.cancel:
        // task_modify status:cancelled already reached this, but its
        // schema names no status enum, so the reachable path was
        // reachable in principle and undiscoverable in practice.
        description: "Cancel a task: backlog, pending or active moves to cancelled. The \
            row is kept and stops counting in reports. Returns the tasks it newly \
            unblocked, as a completion does (D11). \
            A task already closed is a conflict, not a no-op.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "expected_rev": lifecycle_rev_schema(),
                    "actor": { "type": "string", "description": "Holder (D236)." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn triage_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_triage_task",
        method: "task.triage",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Settle a task in triage (D238): `accept` makes it pending, \
            `decline` cancels it with an optional `reason` note, `duplicate` cancels it, \
            moves its notes to `of` and links the two. A task not in triage is a conflict.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "action": {
                        "type": "string",
                        "enum": Engine::TRIAGE_ACTIONS,
                    },
                    "reason": { "type": "string", "description": "Why it was declined." },
                    "of": {
                        "type": "string",
                        "description": "The task it duplicates (action `duplicate`)."
                    },
                    "expected_rev": lifecycle_rev_schema(),
                    "actor": { "type": "string", "description": "Holder (D236)." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref", "action"]
            })
        }),
    }
}

pub(super) const fn reopen_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_reopen_task",
        method: "task.reopen",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // The inverse of the two closes an agent can reach: `task.done` has
        // its own tool and cancellation goes through `task.modify
        // status:cancelled` (§7). Both were reachable and neither could be
        // taken back, which is the additive-only shape D67 removes.
        description: "Reopen a closed task: done or cancelled goes back to pending, and \
            its completion timestamp is cleared, so no week counts it as finished. A task \
            that is not closed is a conflict, not a no-op.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": { "ref": ref_schema(), "expected_rev": lifecycle_rev_schema() },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn start_timer() -> ToolSpec {
    ToolSpec {
        name: "tasqx_start_timer",
        method: "task.start",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep {
            stamp_client: Some("client"),
            ..Prep::NONE
        },
        present: Present {
            start_memory: true,
            ..Present::NONE
        },
        description: "Start the timer on a task, moving it to active. The correlation \
            params land on the start event for token attribution.",
        schema: LazyLock::new(|| {
            with_correlation(json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "expected_rev": lifecycle_rev_schema(),
                    "keep": {
                        "type": "boolean",
                        "description": "Keep other active tasks running (opt out of single-active)."
                    },
                    "claim": {
                        "type": "boolean",
                        "description": "Claim it in the start's own transaction (D236). Default false."
                    },
                    "lease": {
                        "type": "string",
                        "description": "With `claim`: how long, default 30m, at most 24h."
                    },
                    "actor": {
                        "type": "string",
                        "description": "Who is asking for the clock (D140); filled in with \
                            this connection's id when omitted. Starting while ANOTHER actor \
                            holds an active clock or a claim (D236) is a `conflict`, not a \
                            silent stop of their timer; pass `keep: true` to run both. Reconnecting? Pass a stable id."
                    },
                    "include_memory": {
                        "type": "boolean",
                        "description": format!(
                            "Add `task.brief`'s memory search, {START_MEMORY_LIMIT} hits \
                             (D186). Default true; false answers the bare result."
                        )
                    }
                },
                "required": ["ref"]
            }))
        }),
    }
}

pub(super) const fn claim_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_claim_task",
        method: "task.claim",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Lease a task so parallel agents skip it and cannot start, stop or \
            close it (D236). Claim again to renew. The default holder is this connection, \
            and a restarted server is a NEW holder locked out of its old claims: if you may \
            reconnect, pass the same stable `actor` on the claim AND on every later call \
            (start, stop, complete, cancel, release); `force_claim` passes a stranded claim.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "expected_rev": lifecycle_rev_schema(),
                    "lease": { "type": "string", "description": "Default 30m, max 24h." },
                    "actor": {
                        "type": "string",
                        "description": "The holder; default this connection. Reconnecting? Pass a stable id."
                    }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn release_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_release_task",
        method: "task.release",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Give up your claim (D236).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "expected_rev": lifecycle_rev_schema(),
                    "actor": {
                        "type": "string",
                        "description": "The holder; default this connection. Reconnecting? Pass a stable id."
                    },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn stop_timer() -> ToolSpec {
    ToolSpec {
        name: "tasqx_stop_timer",
        method: "task.stop",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Stop the timer on a task. Returns `interval` (the duration just \
            closed) and `tracked` (the task's running total, matching `tasqx_get_task`).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "expected_rev": lifecycle_rev_schema(),
                    "actor": { "type": "string", "description": "Holder (D236)." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn adjust_tracked() -> ToolSpec {
    ToolSpec {
        name: "tasqx_adjust_tracked",
        method: "task.adjust_tracked",
        write: true,
        // D68: a correction subtracts from or overwrites recorded time, which
        // no later call restores, so `tasqx_work` derives destructive too.
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Correct tracked time by a signed `delta` (`-2h25m`, `+30m`); any status. \
            `tasqx undo` reverts it.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "delta": { "type": "string", "description": "Signed duration: `-2h25m`, `+30m`." },
                    "reason": { "type": "string", "description": "Why the time is corrected." }
                },
                "required": ["ref", "delta", "reason"]
            })
        }),
    }
}

pub(super) const fn tag_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_tag_task",
        method: "tag.add",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Add one or more tags to a task. Tags are stored lowercase; one containing whitespace is refused. Returns the resulting tag set.",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["ref", "tags"]
        })),
    }
}

pub(super) const fn untag_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_untag_task",
        method: "tag.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Remove one or more tags from a task. Returns the resulting tag set. \
            A tag the task does not carry is `not_found` and removes NONE of the tags \
            named — all or nothing, so a typo can never answer ok.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["ref", "tags"]
            })
        }),
    }
}

// D138. Write-scoped; `check_add` is append-only so it is not
// destructive, while `set` overwrites a state and `remove` drops a row.
pub(super) const fn add_check() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_check",
        method: "check.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Add an acceptance criterion to a task — one thing that must be true \
            for it to count as done (D138). tasqx NEVER RUNS a check: it is a claim you \
            mark later with evidence, not a command.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "body": { "type": "string", "description": "The criterion, in your own words. Stored verbatim." }
                },
                "required": ["ref", "body"]
            })
        }),
    }
}

pub(super) const fn set_check() -> ToolSpec {
    ToolSpec {
        name: "tasqx_set_check",
        method: "check.set",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Mark one acceptance criterion passed or failed, with the evidence \
            for it. `failed` is a normal outcome worth recording. Evidence is stored \
            verbatim and never interpreted.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "check_id": { "type": "string", "description": "The check's id, from `tasqx_get_task` or the add." },
                    "expected_rev": lifecycle_rev_schema(),
                    "position": { "type": "integer", "description": "Or its 1-based place in tasqx_get_task's list." },
                    "state": {
                        "type": "string",
                        "enum": enum_of(crate::engine::CHECK_STATES),
                        "description": "open | passed | failed."
                    },
                    "evidence": {
                        "type": "string",
                        "description": "Your proof: a test name, an excerpt of output, a commit \
                            sha. Optional — an invented citation is worse than an unproven \
                            `passed`."
                    }
                },
                "required": ["ref", "state"]
            })
        }),
    }
}

pub(super) const fn remove_check() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_check",
        method: "check.remove",
        write: true,
        destructive: true,
        // A `position` shifts once a row is removed: a replay removes another.
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Drop an acceptance criterion that turned out to be the wrong thing \
            to ask. Use `tasqx_set_check` with `failed` when the criterion was right and \
            the work did not meet it; deleting it would hide the finding.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "check_id": { "type": "string", "description": "The check's id." },
                    "position": { "type": "integer", "description": "Or its 1-based place in tasqx_get_task's list." },
                    "expected_rev": { "type": "integer", "description": "Remove only at this `_rev`; else a `conflict`." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn annotate_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_annotate_task",
        method: "annotation.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present {
            body_opt_out: true,
            ..Present::NONE
        },
        description: "Attach a timestamped note to a task. The body is stored verbatim, \
            newlines and markdown included, so long-form context lives here. The response \
            echoes the body back as proof of that, or `{id, created, body_bytes}` under \
            `include_body: false`. `tasqx_remove_annotation` takes a note back.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "body": { "type": "string", "description": "Note text, stored verbatim. Multi-line markdown is fine." },
                    "expected_rev": lifecycle_rev_schema(),
                    "include_body": {
                        "type": "boolean",
                        "description": "Echo the stored body back. Default true (D72/D75): \
                             your proof the store kept it verbatim. Pass false for \
                             `body_bytes` in its place on a long note."
                    }
                },
                "required": ["ref", "body"]
            })
        }),
    }
}

// D167. `token.add` was on `UNEXPOSED_METHODS` because the completion
// carries the self-report; a count that arrives AFTER completion had
// no door an agent could reach.
pub(super) const fn add_tokens() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_tokens",
        method: "token.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep {
            pin_self_report: true,
            stamp_client: Some("tool"),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "Record token spend on a task after the fact, e.g. a count that arrived \
            after completion (D167). Send the split counts, or `total_tokens` alone when only \
            one number is known — never both. Stored as a self-report at confidence \
            `medium`, as on `tasqx_complete_task`: nothing can check it, so it is never \
            `high` (D50); only a session-confirmed transcript or OTLP telemetry earns that. \
            Reuse `idempotency_key` on a retry.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "tool": { "type": "string", "description": "The AI tool that spent them; defaults to the handshake's client." },
                    "model": { "type": "string" },
                    "input_tokens": { "type": "integer" },
                    "output_tokens": { "type": "integer" },
                    "cache_read_tokens": { "type": "integer" },
                    "cache_creation_tokens": { "type": "integer" },
                    "total_tokens": { "type": "integer", "description": "One unsplit count, instead of the four." },
                    "idempotency_key": { "type": "string", "description": "The same key twice on one task banks once." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(super) const fn remove_annotation() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_annotation",
        method: "annotation.remove",
        write: true,
        destructive: true,
        // A `position` shifts once a row is removed: a replay removes another.
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D113. Stated for the same reason `tasqx_remove_memory`'s
        // description states its own permanence: it is the one property of
        // this tool a caller cannot learn by trying.
        description: "Permanently scrub one annotation's text, named by id, id prefix or position. Unlike every other \
            write here this is a HARD delete: the body is overwritten in the store and \
            the original `annotation.add` event's body is redacted in the same \
            transaction, so a secret is gone from `event.list` and `store.export` too \
            (D113). A text-free tombstone stays for audit under `annotations_removed`. \
            `tasqx undo` does NOT cover this. An unknown or removed id is `not_found`.",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                "annotation_id": {
                    "type": "string",
                    "description": "Full id, unique prefix of 8+ characters, or the 1-based \
                        position `tasqx show` prints (D211)."
                },
                "expected_rev": { "type": "integer", "description": "Remove only at this `_rev`; else a `conflict`." }
            },
            "required": ["ref", "annotation_id"]
        })),
    }
}

pub(super) const fn update_annotation() -> ToolSpec {
    ToolSpec {
        name: "tasqx_update_annotation",
        method: "annotation.update",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep {
            pin_rev: Some(RevPin::Task),
            refuse_cut_body: Some(CutBodyRead::Annotation),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "Correct one annotation's body in place, by id, id prefix or position (D165, D211): id, timestamp \
            and position are kept, and search stops finding the old text. `tasqx undo` \
            covers it. An omitted `expected_rev` pins the task's current `_rev`, as on \
            `tasqx_modify_task`.",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                "annotation_id": {
                    "type": "string",
                    "description": "Full id, unique prefix of 8+ characters, or the 1-based \
                        position `tasqx show` prints (D211)."
                },
                "body": { "type": "string", "description": "The corrected text; replaces the old body whole." },
                "expected_rev": { "type": "integer", "description": "Guard on the task's `_rev`; supplied by the server when omitted." },
                "replace_body": { "type": "boolean", "description": "true: replace the annotation with the start of itself. Without it such a body is refused, as probably a cut read (D332)." }
            },
            "required": ["ref", "annotation_id", "body"]
        })),
    }
}

pub(super) const fn move_annotation() -> ToolSpec {
    ToolSpec {
        name: "tasqx_move_annotation",
        method: "annotation.move",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Move one annotation to another task (D211): id, body and timestamp \
            are kept and search follows. For a note written on the wrong task. `tasqx \
            undo` puts it back. The same task is `conflict`; a missing one `not_found`.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "annotation_id": {
                        "type": "string",
                        "description": "Full id, unique prefix of 8+ characters, or 1-based \
                            position on `ref`."
                    },
                    "to": {
                        "type": "string",
                        "description": "The task to move it to: short_id (integer) or full UUID."
                    }
                },
                "required": ["ref", "annotation_id", "to"]
            })
        }),
    }
}

pub(super) const fn add_dependency() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_dependency",
        method: "dependency.add",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Make one task depend on another: `ref` is blocked until \
            `depends_on` is done or cancelled, and a `ref` already closed is never \
            blocked. Returns the dependency list and blocked state. A cycle is a conflict.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "depends_on": {
                        "type": "string",
                        "description": "The task `ref` must wait for: short_id or UUID."
                    },
                    "expected_rev": lifecycle_rev_schema()
                },
                "required": ["ref", "depends_on"]
            })
        }),
    }
}

pub(super) const fn remove_dependency() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_dependency",
        method: "dependency.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Cut a dependency edge: `ref` stops waiting on `depends_on`. Returns \
            the remaining dependency list and blocked state.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "depends_on": {
                        "type": "string",
                        "description": "The blocker to stop waiting for: short_id or UUID."
                    },
                    "expected_rev": lifecycle_rev_schema()
                },
                "required": ["ref", "depends_on"]
            })
        }),
    }
}

pub(super) const fn add_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_memory",
        method: "memory.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Store a knowledge document in memory: patterns, documentation, \
            decisions worth finding again. The body is stored verbatim (markdown fine) \
            and becomes searchable through tasqx_search_memory. `similar` lists up to \
            three look-alike docs (D237).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string", "description": "Stored verbatim; multi-line markdown is fine." },
                    "source": { "type": "string", "description": "Where this came from: a path, URL, or ticket. One doc per source: one another doc holds is a `conflict` naming it (D174)." },
                    "project": { "type": "string", "description": "Optional project scope. Omit to leave the doc unscoped; it is never defaulted onto a current project." },
                    "standing": {
                        "type": "boolean",
                        "description": "True marks a ruling that belongs in every session of \
                            its scope until retracted; default false (D156)."
                    }
                },
                "required": ["title", "body"]
            })
        }),
    }
}

pub(super) const fn update_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_update_memory",
        method: "memory.update",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep {
            pin_rev: Some(RevPin::Doc("memory.get")),
            refuse_cut_body: Some(CutBodyRead::Doc),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "Correct a memory doc in place — title, body, source and/or project \
            — by id. Prefer it over a second `tasqx_add_memory`: a correction written as \
            a new doc leaves the stale one polluting search rankings, and \
            `tasqx_remove_memory` is permanent. Optimistic concurrency as on \
            `tasqx_modify_task`: an omitted `expected_rev` pins the current `rev`, so a \
            concurrent edit is a `conflict` naming both (D75).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The doc UUID, as a search hit, `tasqx_add_memory` or `tasqx_list_memory` prints it."
                    },
                    "title": { "type": "string", "description": "New title. Omit to leave unchanged." },
                    "body": { "type": "string", "description": "New body, stored verbatim. Omit to leave unchanged." },
                    "source": { "type": "string", "description": "New source. Omit to leave unchanged. One another doc holds is a `conflict` naming it (D174)." },
                    "project": { "type": "string", "description": "Project scope; null clears it. Omit: unchanged." },
                    "standing": {
                        "type": "boolean",
                        "description": "Set or clear the standing flag; omit to leave \
                            unchanged (D156)."
                    },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the doc's current `rev` when omitted; pass it to pin a rev you read earlier." },
                    "replace_body": { "type": "boolean", "description": "true: replace the doc with a shorter body. Without it a shorter body is refused, as probably a slice read back (D305)." }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(super) const fn remove_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_memory",
        method: "memory.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        // The permanence is stated because it is the one property of this
        // tool a caller cannot learn by trying: every other write reachable
        // through this server is either revertible or restatable, so an
        // agent handed a delete with nothing said reads it as reversible.
        // D54's `undo` covers task edits and deliberately not memory docs —
        // the event log records that a doc went and does not carry its body,
        // so there is nothing to put back.
        description: "Remove one knowledge document from memory by id. Use it to retract \
            something that turned out wrong: a correction written as a second document \
            leaves both in the store, with search ranking them together. The removal is \
            permanent — `tasqx undo` does not cover memory docs, and the body is not \
            recoverable from the event log.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The document's id, as tasqx_search_memory reports it \
                            on a `doc` hit."
                    }
                },
                "required": ["id"]
            })
        }),
    }
}

// ---- D241: quick-capture notes ---------------------------------------------

pub(super) const fn add_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_note",
        method: "note.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Capture a quick note: an idea, a URL to read later, a throwaway \
            line. Not a task and not memory, so it stays out of `@working`, reports and \
            `tasqx_search_memory` until `tasqx_promote_note` files it (D241).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string", "description": "Stored verbatim." },
                    "project": { "type": "string", "description": "An existing project to file it under. Optional." }
                },
                "required": ["body"]
            })
        }),
    }
}

pub(super) const fn list_notes() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_notes",
        method: "note.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            list_page: Some(ListPage::Docs),
            body_cap: Some(NOTE_LIST_BODY_CAP),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "List notes, newest first, paged like `tasqx_list_tasks`. A \
            body over `max_body_bytes` is cut and marked `body_truncated`; \
            `tasqx_get_note` reads it whole. Never write a cut body back. `query` is a case-insensitive substring, not \
            a ranked search; each row says `has_links` (D241).",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "status": {
                    "type": "string",
                    "enum": enum_of(NOTE_LIST_STATUSES),
                    "description": format!("Default {}.", NOTE_LIST_STATUSES[0])
                },
                "links": { "type": "boolean", "description": "Only notes holding an `http://` or `https://` link." },
                "query": { "type": "string", "description": "A substring of the body, any case." },
                "project": { "type": "string" },
                "limit": { "type": "integer", "minimum": 0, "description": format!("Default {MEMORY_LIST_PAGE}.") },
                "offset": { "type": "integer", "minimum": 0, "description": "Pass the previous response's `next_offset`." },
                "max_body_bytes": { "type": "integer", "minimum": 0, "description": format!("Default {NOTE_LIST_BODY_CAP}.") }
            }
        })),
    }
}

pub(super) const fn get_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_get_note",
        method: "note.get",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep {
            body_cap: Some(ANNOTATION_BODY_CAP),
            ..Prep::NONE
        },
        present: Present {
            fit_body: true,
            ..Present::NONE
        },
        description: "Read one note. A body over `max_body_bytes` is cut and marked \
            `body_truncated` with its real `body_bytes`; raise the cap to that to read \
            every byte (D148, D241).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The note's uuid or short id." },
                    "max_body_bytes": { "type": "integer", "minimum": 0, "description": format!("Default {ANNOTATION_BODY_CAP}.") }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(super) const fn update_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_update_note",
        method: "note.update",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep {
            pin_rev: Some(RevPin::Doc("note.get")),
            refuse_cut_body: Some(CutBodyRead::Note),
            ..Prep::NONE
        },
        present: Present::NONE,
        description: "Change a note's body, project or status; `status: archived` \
            archives it and `open` brings it back. A body that is a prefix of the stored \
            one, as a `body_truncated` row is, is a `conflict`. An omitted `expected_rev` pins the \
            current `_rev`, so a concurrent edit is a `conflict` (D241).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The note's uuid or short id." },
                    "body": { "type": "string", "description": "New body. Omit to leave unchanged." },
                    "project": { "type": "string", "description": "New project. Omit to leave unchanged." },
                    "status": { "type": "string", "enum": enum_of(NOTE_STATUSES) },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the note's current `_rev` when omitted." },
                    "replace_body": { "type": "boolean", "description": "true: replace the note with the start of itself. Without it such a body is refused, as probably a cut read (D332)." }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(super) const fn remove_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_note",
        method: "note.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Delete a note for good. Permanent: `tasqx undo` does not cover \
            notes (D241). Archive it with `tasqx_update_note` to keep it.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The note's uuid or short id." },
                    "expected_rev": { "type": "integer", "description": "Remove only at this `_rev`." }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(super) const fn promote_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_promote_note",
        method: "note.promote",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "File a note as a task or a memory doc in one transaction, then \
            archive it with `promoted_to` naming what it became. The title is `title` or \
            the body's first line; a task gets the full body as a note when it says more. \
            A promoted note is refused (D241).",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The note's uuid or short id." },
                    "to": { "type": "string", "enum": enum_of(NOTE_PROMOTE_TARGETS) },
                    "title": { "type": "string", "description": "Optional; defaults to the body's first line." },
                    "expected_rev": { "type": "integer", "description": "Optional guard on the note's `_rev`." }
                },
                "required": ["id", "to"]
            })
        }),
    }
}

// ---- projects --------------------------------------------------------------

pub(super) const fn create_project() -> ToolSpec {
    ToolSpec {
        name: "tasqx_create_project",
        method: "project.create",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Create a project. Returns its id and name. It does NOT become the \
            default project — MCP exposes no `project.use` (D22) — so pass `project` \
            explicitly on every `tasqx_add_task` that should land here.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "description": { "type": "string" }
                },
                "required": ["name"]
            })
        }),
    }
}
