//! Acceptance checks.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::schema::{enum_of, lifecycle_rev_schema, ref_schema};
use crate::mcp::spec::{Prep, Present, ToolSpec};

// D138. Write-scoped; `check_add` is append-only so it is not
// destructive, while `set` overwrites a state and `remove` drops a row.
pub(in crate::mcp) const fn add_check() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_check",
        method: "check.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep::NONE,
        present: Present::NONE,
        // D138
        description: "Add an acceptance criterion to a task — one thing that must be true \
            for it to count as done. tasqx NEVER RUNS a check: it is a claim you \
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

pub(in crate::mcp) const fn set_check() -> ToolSpec {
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

pub(in crate::mcp) const fn remove_check() -> ToolSpec {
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
                    "expected_rev": { "type": "integer", "description": "Remove only at this `_rev`." }
                },
                "required": ["ref"]
            })
        }),
    }
}
