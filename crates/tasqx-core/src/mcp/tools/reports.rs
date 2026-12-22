//! The two reports.

use std::sync::LazyLock;

use serde_json::json;

use crate::engine::{OUTCOME_METRICS, SUMMARY_GROUP_BY, SUMMARY_METRICS};
use crate::mcp::schema::enum_of;
use crate::mcp::spec::{Prep, Present, ToolSpec};

pub(in crate::mcp) const fn summary() -> ToolSpec {
    ToolSpec {
        name: "tasqx_summary",
        method: "report.summary",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Aggregate report grouped by project, status or priority. Pure read.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "group_by": {
                        "type": "string",
                        "enum": enum_of(SUMMARY_GROUP_BY),
                        "description": format!("Grouping axis. Optional; defaults to {}.", SUMMARY_GROUP_BY[0])
                    },
                    "filter": { "type": "string", "description": "Optional filter DSL to scope the report." },
                    "all": {
                        "type": "boolean",
                        // D24
                        "description": "Count cancelled tasks too. By default a report with no status term skips cancelled only — done work always counts."
                    },
                    "metrics": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "enum": enum_of(SUMMARY_METRICS)
                        },
                        "description": "Extra columns per group. Omit and each group carries \
                             only `count`: every other metric is opt-in here, unlike \
                             `tasqx report`."
                    },
                    "since": {
                        "type": "string",
                        // D97
                        "description": "Window `tracked_total` and the token buckets to spend at or after this instant, not the task's lifetime total — a different axis from `filter`'s `completed.*` terms."
                    },
                    "until": {
                        "type": "string",
                        "description": "The other end of `since`: excludes anything at or after this instant. Together they window WHEN the spend happened."
                    }
                }
            })
        }),
    }
}

// Read-scoped on purpose (D137), for the reason `tasqx_search_memory`
// is: an agent with no write access should still be able to see its own
// record. A retrospective that can cite the project's rework rate is
// answering from evidence rather than from its memory of the session,
// which is the failure mode `docs/guides/self-improving-agent.md`
// already names.
pub(in crate::mcp) const fn outcomes() -> ToolSpec {
    ToolSpec {
        name: "tasqx_outcomes",
        method: "report.outcomes",
        write: false,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "How the work went rather than what it cost: rework, estimate \
            calibration, token cost, unannotated completions, started-then-cancelled \
            work, `forced` (overrode blockers), `unbriefed`. \
            Every rate carries the `n` it was computed over. Scope is tasks that CLOSED; \
            `tasqx_summary` reads work in flight.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "group_by": {
                        "type": "string",
                        "enum": enum_of(SUMMARY_GROUP_BY),
                        "description": format!("Grouping axis. Optional; defaults to {}.", SUMMARY_GROUP_BY[0])
                    },
                    "filter": { "type": "string", "description": "Optional filter DSL to scope the report — `tasqx_list_tasks`' grammar." },
                    "metrics": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "enum": enum_of(OUTCOME_METRICS)
                        },
                        "description": "Which metrics to emit. Omit for ALL of them; naming \
                             none does not mean a bare count here."
                    },
                    "since": {
                        "type": "string",
                        "description": "Only count tasks that closed at or after this instant. \
                             `since`/`until` window WHEN THE TASK CLOSED, not when spend \
                             happened."
                    },
                    "until": {
                        "type": "string",
                        "description": "The other end of `since`: excludes tasks that closed at or after this instant."
                    }
                }
            })
        }),
    }
}
