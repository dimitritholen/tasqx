//! Listing and creating projects.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::spec::{Prep, Present, ToolSpec};

pub(in crate::mcp) const fn list_projects() -> ToolSpec {
    ToolSpec {
        name: "tasqx_list_projects",
        method: "project.list",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        // D325
        description: "List projects by name, paged like `tasqx_list_tasks`. Excludes \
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

pub(in crate::mcp) const fn create_project() -> ToolSpec {
    ToolSpec {
        name: "tasqx_create_project",
        method: "project.create",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        // D22
        description: "Create a project. Returns its id and name. It does NOT become the \
            default project — MCP exposes no `project.use` — so pass `project` \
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
