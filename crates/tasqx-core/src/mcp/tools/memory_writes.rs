//! Writing and removing memory docs.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::cut_body::CutBodyRead;
use crate::mcp::spec::{Prep, Present, RevPin, ToolSpec};

pub(in crate::mcp) const fn add_memory() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_memory",
        method: "memory.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D237
        description: "Store a knowledge document in memory: patterns, documentation, \
            decisions worth finding again. The body is stored verbatim (markdown fine) \
            and becomes searchable through tasqx_search_memory. `similar` lists up to \
            three look-alike docs.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string", "description": "Stored verbatim; multi-line markdown is fine." },
                    // D174
                    "source": { "type": "string", "description": "Where this came from: a path, URL, or ticket. One doc per source: one another doc holds is a `conflict` naming it." },
                    "project": { "type": "string", "description": "Optional project scope. Omit to leave the doc unscoped; it is never defaulted onto a current project." },
                    "standing": {
                        "type": "boolean",
                        // D156
                        "description": "True marks a ruling that belongs in every session of \
                            its scope until retracted; default false."
                    }
                },
                "required": ["title", "body"]
            })
        }),
    }
}

pub(in crate::mcp) const fn update_memory() -> ToolSpec {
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
        // D75
        description: "Correct a memory doc in place — title, body, source and/or project \
            — by id. Prefer it over a second `tasqx_add_memory`: a correction written as \
            a new doc leaves the stale one polluting search rankings, and \
            `tasqx_remove_memory` is permanent. Optimistic concurrency as on \
            `tasqx_modify_task`: an omitted `expected_rev` pins the current `rev`, so a \
            concurrent edit is a `conflict` naming both.",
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
                    // D174
                    "source": { "type": "string", "description": "New source. Omit to leave unchanged. One another doc holds is a `conflict` naming it." },
                    "project": { "type": "string", "description": "Project scope; null clears it. Omit: unchanged." },
                    "standing": {
                        "type": "boolean",
                        // D156
                        "description": "Set or clear the standing flag; omit to leave \
                            unchanged."
                    },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the doc's current `rev` when omitted; pass it to pin a rev you read earlier." },
                    // D305
                    "replace_body": { "type": "boolean", "description": "true: replace the doc with a shorter body. Without it a shorter body is refused, as probably a slice read back." }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(in crate::mcp) const fn remove_memory() -> ToolSpec {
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
