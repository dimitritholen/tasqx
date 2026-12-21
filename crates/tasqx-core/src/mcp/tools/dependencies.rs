//! The prerequisites of a task.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::schema::{lifecycle_rev_schema, ref_schema};
use crate::mcp::spec::{Prep, Present, ToolSpec};

pub(in crate::mcp) const fn add_dependency() -> ToolSpec {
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

pub(in crate::mcp) const fn remove_dependency() -> ToolSpec {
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
