//! How a task ends or comes back: complete, cancel, settle a proposal, reopen.

use std::sync::LazyLock;

use serde_json::json;

use crate::engine::Engine;
use crate::mcp::schema::{enum_of, lifecycle_rev_schema, ref_schema, with_correlation};
use crate::mcp::spec::{Prep, Present, ToolSpec};

pub(in crate::mcp) const fn complete_task() -> ToolSpec {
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

pub(in crate::mcp) const fn cancel_task() -> ToolSpec {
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

pub(in crate::mcp) const fn triage_task() -> ToolSpec {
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

pub(in crate::mcp) const fn reopen_task() -> ToolSpec {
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
