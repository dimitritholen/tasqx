//! Finding and reading memory docs.

use std::sync::LazyLock;

use serde_json::json;

use crate::engine::{
    MEMORY_MIN_SIMILARITY, MEMORY_SCOPES, MEMORY_SEARCH_MAX_LIMIT, MEMORY_SEARCH_MODES,
};
use crate::mcp::limits::{ANNOTATION_BODY_CAP, MEMORY_LIST_PAGE};
use crate::mcp::schema::enum_of;
use crate::mcp::spec::{ListPage, Prep, Present, ToolSpec};

// Read, deliberately (D41): consulting knowledge mutates nothing, so a
// read-only agent gets it too.
pub(in crate::mcp) const fn search_memory() -> ToolSpec {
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
        // D196, D193, D180, D235
        description: "Search memory — imported docs and task annotations — by meaning and \
            words, fused; each hit's `via` says which matched. Words match by STEM; \
            a hit with only some of them says `partial: true` and makes `relaxed: true`. \
            `matched` is the all-words expression, `matched_any` the any-word one. \
            `mode: lexical` forces exact words; an id is matched by words alone. \
            A hit is an excerpt: `tasqx_get_memory` reads a doc (a long one in slices), \
            `tasqx_get_task` an annotation. `hits` is sorted best-first (LOWER `rank` is better); `total` and \
            `has_more` say what `limit` cut. A doc hit adds `stale` and `stale_refs`.",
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
                        // D292
                        "description": "Hits to skip; pass the previous `next_offset`."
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
                        // D240
                        "description": "Docs whose source starts with this, literally."
                    },
                    "include_rank": {
                        "type": "boolean",
                        // D154
                        "description": "Add the fused `rank` and `score` to each hit. Default \
                             false. LOWER `rank` is better and `hits` is already sorted \
                             best-first, so never use it as a threshold."
                    }
                },
                "required": ["query"]
            })
        }),
    }
}

pub(in crate::mcp) const fn list_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_memory",
        method: "memory.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep { list_page: Some(ListPage::Docs), ..Prep::NONE },
        present: Present { narrow_docs: true, ..Present::NONE },
        // D154
        description: "Browse memory docs without a query, which `tasqx_search_memory` \
            needs. Newest-modified first, paged like `tasqx_list_tasks`. A row is `id`, `title`, `source` and `modified`, \
            enough to RECOGNISE a doc; `include_preview: true` adds the rest, and \
            `tasqx_get_memory` reads one.",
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
                    // D154
                    "description": "Return the whole engine row (`project`, `created`, `_rev`, \
                         `body_preview`, `body_truncated`), not four fields. Default false."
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
                    // D156
                    "description": "true: only standing docs; false: only the rest."
                },
                "include_unscoped": {
                    "type": "boolean",
                    // D250
                    "description": "Also docs with no project; needs `project`."
                },
                "unscoped_only": {
                    "type": "boolean",
                    // D250
                    "description": "Only docs with no project; excludes `project`."
                }
            }
        })),
    }
}

pub(in crate::mcp) const fn get_memory() -> ToolSpec {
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
        // D305
        description: "Read one knowledge doc by the `id` a search hit carries — \
            `tasqx_search_memory` returns only an excerpt. A body over `max_body_bytes` \
            is cut and marked `body_truncated` with `body_bytes`; `next_body_offset` \
            reads on. An annotation id is refused, naming its task.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The doc UUID, as a search hit or `tasqx_add_memory` prints it."
                    },
                    // D305
                    "max_body_bytes": { "type": "integer", "minimum": 0, "description": format!("Cap the body at this many bytes, never below one character. Over MCP the default is {ANNOTATION_BODY_CAP}, cut further to the response budget; the JSON API answers the whole body unless this or `body_offset` is given.") },
                    // D305
                    "body_offset": { "type": "integer", "minimum": 0, "description": "Start the body at this byte, stepped back to a character boundary: a cut's `next_body_offset`." }
                },
                "required": ["id"]
            })
        }),
    }
}
