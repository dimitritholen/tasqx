//! The clock, the claims and the spend on a task.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::addenda::START_MEMORY_LIMIT;
use crate::mcp::schema::{lifecycle_rev_schema, ref_schema, with_correlation};
use crate::mcp::spec::{Prep, Present, ToolSpec};

pub(in crate::mcp) const fn start_timer() -> ToolSpec {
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
                        // D236
                        "description": "Claim it in the start's own transaction. Default false."
                    },
                    "lease": {
                        "type": "string",
                        "description": "With `claim`: how long, default 30m, at most 24h."
                    },
                    "actor": {
                        "type": "string",
                        // D140, D236
                        "description": "Who is asking for the clock; filled in with \
                            this connection's id when omitted. Starting while ANOTHER actor \
                            holds an active clock or a claim is a `conflict`, not a \
                            silent stop of their timer; pass `keep: true` to run both. Reconnecting? Pass a stable id."
                    },
                    "include_memory": {
                        "type": "boolean",
                        // D186
                        "description": format!(
                            "Add `task.brief`'s memory search, {START_MEMORY_LIMIT} hits. \
                             Default true; false answers the bare result."
                        )
                    }
                },
                "required": ["ref"]
            }))
        }),
    }
}

pub(in crate::mcp) const fn claim_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_claim_task",
        method: "task.claim",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D236
        description: "Lease a task so parallel agents skip it and cannot start, stop or \
            close it. Claim again to renew. The default holder is this connection, \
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

pub(in crate::mcp) const fn release_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_release_task",
        method: "task.release",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D236
        description: "Give up your claim.",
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

pub(in crate::mcp) const fn stop_timer() -> ToolSpec {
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
                    // D236
                    "actor": { "type": "string", "description": "Claim holder." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref"]
            })
        }),
    }
}

pub(in crate::mcp) const fn adjust_tracked() -> ToolSpec {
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

// D167. `token.add` was on `UNEXPOSED_METHODS` because the completion
// carries the self-report; a count that arrives AFTER completion had
// no door an agent could reach.
pub(in crate::mcp) const fn add_tokens() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_tokens",
        method: "token.add",
        write: true,
        // D375: `correct` replaces a count, as `adjust_tracked` does the time.
        destructive: true,
        idempotent: false,
        prep: Prep {
            pin_self_report: true,
            stamp_client: Some("tool"),
            ..Prep::NONE
        },
        present: Present::NONE,
        // D167, D50, D375
        description: "Record token spend on a task after the fact. Send the split counts, or \
            `total_tokens` alone when only one number is known — never both. Stored as a \
            self-report at confidence `medium`. Counts add up; `correct: true` replaces \
            your own earlier ones. Reuse `idempotency_key` on a retry.",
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
                    "idempotency_key": { "type": "string", "description": "The same key twice on one task banks once." },
                    "correct": { "type": "boolean", "description": "Replace all your own counts; send their total." },
                    "actor": { "type": "string", "description": "Who reported them." }
                },
                "required": ["ref"]
            })
        }),
    }
}
