//! Quick-capture notes (D241).

use std::sync::LazyLock;

use serde_json::json;

use crate::engine::{NOTE_LIST_STATUSES, NOTE_PROMOTE_TARGETS, NOTE_STATUSES};
use crate::mcp::cut_body::CutBodyRead;
use crate::mcp::limits::{ANNOTATION_BODY_CAP, MEMORY_LIST_PAGE, NOTE_LIST_BODY_CAP};
use crate::mcp::schema::enum_of;
use crate::mcp::spec::{ListPage, Prep, Present, RevPin, ToolSpec};

pub(in crate::mcp) const fn add_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_note",
        method: "note.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D241
        description: "Capture a quick note: an idea, a URL to read later, a throwaway \
            line. Not a task and not memory, so it stays out of `@working`, reports and \
            `tasqx_search_memory` until `tasqx_promote_note` files it.",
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

pub(in crate::mcp) const fn list_notes() -> ToolSpec {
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
        // D241
        description: "List notes, newest first, paged like `tasqx_list_tasks`. A \
            body over `max_body_bytes` is cut and marked `body_truncated`; \
            `tasqx_get_note` reads it whole. Never write a cut body back. `query` is a case-insensitive substring, not \
            a ranked search; each row says `has_links`.",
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

pub(in crate::mcp) const fn get_note() -> ToolSpec {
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
        // D148, D241
        description: "Read one note. A body over `max_body_bytes` is cut and marked \
            `body_truncated` with its real `body_bytes`; raise the cap to that to read \
            every byte.",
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

pub(in crate::mcp) const fn update_note() -> ToolSpec {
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
        // D241
        description: "Change a note's body, project or status; `status: archived` \
            archives it and `open` brings it back. A body that is a prefix of the stored \
            one, as a `body_truncated` row is, is a `conflict`. An omitted `expected_rev` pins the \
            current `_rev`, so a concurrent edit is a `conflict`.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The note's uuid or short id." },
                    "body": { "type": "string", "description": "New body. Omit to leave unchanged." },
                    "project": { "type": "string", "description": "New project. Omit to leave unchanged." },
                    "status": { "type": "string", "enum": enum_of(NOTE_STATUSES) },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the note's current `_rev` when omitted." },
                    // D332
                    "replace_body": { "type": "boolean", "description": "true: replace the note with the start of itself. Without it such a body is refused, as probably a cut read." }
                },
                "required": ["id"]
            })
        }),
    }
}

pub(in crate::mcp) const fn remove_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_remove_note",
        method: "note.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        // D241
        description: "Delete a note for good. Permanent: `tasqx undo` does not cover \
            notes. Archive it with `tasqx_update_note` to keep it.",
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

pub(in crate::mcp) const fn promote_note() -> ToolSpec {
    ToolSpec {
        name: "tasqx_promote_note",
        method: "note.promote",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D241
        description: "File a note as a task or a memory doc in one transaction, then \
            archive it with `promoted_to` naming what it became. The title is `title` or \
            the body's first line; a task gets the full body as a note when it says more. \
            A promoted note is refused.",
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
