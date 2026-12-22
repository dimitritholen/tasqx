//! Reading tasks: the list, one task, its brief, and what to do next.

use std::sync::LazyLock;

use serde_json::json;

use crate::engine::{SORT_KEYS, TASK_FIELDS};
use crate::mcp::limits::{ANNOTATION_BODY_CAP, ANNOTATION_PAGE, LIST_DEFAULT_FIELDS, LIST_PAGE};
use crate::mcp::schema::{enum_of, max_body_bytes_schema, ref_schema};
use crate::mcp::spec::{ListPage, Prep, Present, Render, ToolSpec};

/// The row keys the schema offers. `stalled_since` is accepted but not listed
/// (D359): `@stalled` answers the question, and the list is sent every session.
fn offered_fields() -> impl Iterator<Item = &'static str> {
    let names = TASK_FIELDS.iter().map(String::as_str);
    names.filter(|name| *name != "stalled_since" && *name != "started_by")
}

pub(in crate::mcp) const fn list_tasks() -> ToolSpec {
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
        // D152
        description: "List tasks matching a filter-DSL query — the CLI's grammar, e.g. \
            \"project:work status:pending +api due.before:tomorrow\". Paged: the response \
            carries `count`, `total` and `next_offset`, null once nothing is left. Rows \
            carry a default field set unless you name `fields`.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "filter": {
                        "type": "string",
                        "description": "Filter DSL, e.g. \"status:pending +api\". \"@working\" is the actionable set. Bare words match the title (\"memory explorer\" as a phrase); \"status:any\" is every status. Omit it (or send \"\") for every task."
                    },
                    "actor": {
                        "type": "string", // D236
                        "description": "Who chooses: under @working, others' claims are hidden."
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
                        "items": { "type": "string", "enum": enum_of(offered_fields()) },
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

pub(in crate::mcp) const fn get_task() -> ToolSpec {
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
                        "type": "boolean", // D151
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE: it is one result twice and you \
                             read the view. True when a SCRIPT parses this."
                    },
                    "view": {
                        "type": "string",
                        "enum": enum_of(["markdown", "card"]), // D146, D164
                        "description": "How the rendered block is spelled. Default \
                             \"markdown\", the view YOU read; \"card\" is the 72-column \
                             box card in a text fence, for a PERSON deciding on the task, \
                             and quotes only the first annotation."
                    },
                    "annotations_offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Annotations to skip, counted back from the newest; \
                            pass the previous `annotations_next_offset`."
                    },
                    "explain": {
                        "type": "boolean", // D1
                        "description": "Add `urgency_breakdown` (`priority`, `due_proximity`, \
                            `age`, `total`) — the terms `urgency` sums. Default false."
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
pub(in crate::mcp) const fn brief_task() -> ToolSpec {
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
        // D136
        description: "Everything you need before starting one task, in ONE call: \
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
                        "minimum": 0, // D220
                        "description": format!(
                            "The task's most-recent annotations, as on tasqx_get_task; \
                             default {ANNOTATION_PAGE}. Over budget, memory is cut first, \
                             then this page."
                        )
                    },
                    "annotations_offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Annotations to skip from the newest, as on tasqx_get_task."
                    },
                    "max_body_bytes": max_body_bytes_schema(),
                    "include_json": {
                        "type": "boolean", // D151
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE: it is the brief again, snippets \
                             included. True when a script parses this."
                    },
                    "view": {
                        "type": "string",
                        "enum": enum_of(["markdown", "card"]), // D146, D164
                        "description": "How the TASK HALF is spelled. Default \"markdown\", \
                             the view YOU read; \"card\" is the 72-column box card in a \
                             text fence, for a PERSON deciding on the task. Prerequisites \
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
pub(in crate::mcp) const fn next() -> ToolSpec {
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
        // D213
        description: "The ONE task to work on now: the most urgent unblocked task, \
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
                        "type": "string", // D236
                        "description": "Who chooses: others' claims are skipped."
                    },
                    "include_json": {
                        "type": "boolean", // D151
                        "description": "Send the machine-readable JSON block beside the \
                             rendered view. Default FALSE."
                    }
                }
            })
        }),
    }
}
