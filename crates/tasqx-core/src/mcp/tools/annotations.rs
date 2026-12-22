//! A task's annotations.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::cut_body::CutBodyRead;
use crate::mcp::schema::{lifecycle_rev_schema, ref_schema};
use crate::mcp::spec::{Prep, Present, RevPin, ToolSpec};

pub(in crate::mcp) const fn annotate_task() -> ToolSpec {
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
                        // D72, D75
                        "description": "Echo the stored body back. Default true: \
                             your proof the store kept it verbatim. Pass false for \
                             `body_bytes` in its place on a long note."
                    }
                },
                "required": ["ref", "body"]
            })
        }),
    }
}

pub(in crate::mcp) const fn remove_annotation() -> ToolSpec {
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
        // D113
        description: "Permanently scrub one annotation's text, named by id, id prefix or position. Unlike every other \
            write here this is a HARD delete: the body is overwritten in the store and \
            the original `annotation.add` event's body is redacted in the same \
            transaction, so a secret is gone from `event.list` and `store.export` too. \
            A text-free tombstone stays for audit under `annotations_removed`. \
            `tasqx undo` does NOT cover this. An unknown or removed id is `not_found`.",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                // D211
                "annotation_id": { "type": "string", "description": "Full id, unique prefix of 8+ \
                    characters, or the 1-based position `tasqx show` prints." },
                "expected_rev": { "type": "integer", "description": "Remove only at this `_rev`." }
            },
            "required": ["ref", "annotation_id"]
        })),
    }
}

pub(in crate::mcp) const fn update_annotation() -> ToolSpec {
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
        // D165, D211
        description: "Correct one annotation's body in place, by id, id prefix or position: id, \
            timestamp and position are kept, and search stops finding the old text. `tasqx undo` \
            covers it. An omitted `expected_rev` pins the task's current `_rev`, as on \
            `tasqx_modify_task`.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "annotation_id": {
                        "type": "string",
                        // D211
                        "description": "Full id, unique prefix of 8+ characters, or the 1-based \
                            position `tasqx show` prints."
                    },
                    "body": { "type": "string", "description": "The corrected text; replaces the old body whole." },
                    "expected_rev": { "type": "integer", "description": "Guard on the task's `_rev`; supplied by the server when omitted." },
                    // D332
                    "replace_body": { "type": "boolean", "description": "true: replace the annotation with the start of itself. Without it such a body is refused, as probably a cut read." }
                },
                "required": ["ref", "annotation_id", "body"]
            })
        }),
    }
}

pub(in crate::mcp) const fn move_annotation() -> ToolSpec {
    ToolSpec {
        name: "tasqx_move_annotation",
        method: "annotation.move",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D211
        description: "Move one annotation to another task: id, body and timestamp \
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
