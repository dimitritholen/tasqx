//! Creating a task and changing its fields or its tags.

use std::sync::LazyLock;

use serde_json::json;

use crate::mcp::schema::{enum_of, modifiable_fields_schema, ref_schema, when_schema};
use crate::mcp::spec::{Prep, Present, RevPin, ToolSpec};
use crate::types::Priority;

pub(in crate::mcp) const fn add_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_add_task",
        method: "task.add",
        write: true,
        destructive: false,
        idempotent: false,
        prep: Prep {
            add_status: true,
            stamp_client: Some("client"),
            ..Prep::NONE
        },
        present: Present {
            created_rulings: true,
            ..Present::NONE
        },
        // D238, D213, D237
        description: "Create a task. Returns short_id, urgency and status — `backlog` \
            while `scheduled` or `wait` is in the future, outside `@working`; `triage` for \
            a proposal — plus the stored title, due, tags and resolved `scheduled`, \
            to check a parsed date. CLI sugar in the title adds a `warnings` \
            entry. `checks` and `depends_on` are created in the same transaction \
            and echoed back, checks with ids. `similar`: up to three open look-alikes.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Stored verbatim: CLI sugar (`+tag`, `due:`, `!prio`) \
                            is not parsed; use the fields below."
                    },
                    "project": { "type": "string" },
                    "priority": {
                        "type": "string",
                        "enum": enum_of(Priority::ALL.map(Priority::as_str)),
                        "description": "Priority: H (high), M (medium), or L (low)."
                    },
                    // Every date field names the SAME grammar, because they all
                    // run through `datetime::parse_when` (D33). Advertising
                    // RFC3339 alone was a schema narrower than the engine: an
                    // agent would never send `tomorrow`, which works. What the
                    // grammar cannot say is which field to reach for, so each
                    // one now leads with its own effect — see `when_schema`.
                    "due": when_schema(
                        "The deadline; drives urgency and anchors relative reminders, and \
                         never hides the task."
                    ),
                    "scheduled": when_schema(
                        "When you intend to start; a future value holds the task in \
                         `backlog` until it arrives."
                    ),
                    "wait": when_schema(
                        "Hides the task until then, in `backlog` like `scheduled` but \
                         meaning \"not my problem yet\"."
                    ),
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "checks": {
                        "type": "array",
                        "items": { "type": "string" },
                        // D213
                        "description": "Acceptance criteria, created open with the task."
                    },
                    "depends_on": {
                        "type": "array",
                        "items": { "type": "string" },
                        // D213
                        "description": "Short_ids or UUIDs this task waits on. An \
                            unknown one refuses the whole add."
                    },
                    "estimate": { "type": "string", "description": "Duration: \"4h\", \"90m\", \"1h30m\", \"2d\", \"1w\", or ISO-8601 \"PT4H\"." },
                    "recurrence": {
                        "type": "string",
                        // D2
                        "description": "Recurrence rule: \"daily\", \"every 3 days\", \"every monday\", \"weekly on mon,wed\", \"monthly on day 15\", \"monthly on the last friday\"."
                    },
                    "remind": {
                        "type": "string",
                        "description": "Reminder: a signed offset from `due` (\"-1h\", \"-30m\", \"-2d\", \"+15m\") or an absolute date in the `due` grammar."
                    },
                    "budget_tokens": {
                        "type": "integer",
                        // D139
                        "description": "Token budget: a size gauge over FRESH tokens — \
                            input, output, cache creation, never cache reads. It STOPS \
                            NOTHING; a blown budget signals a task too big to hand over \
                            whole. `tasqx_get_task` reports `over` against it."
                    },
                    "status": {
                        "type": "string",
                        "enum": ["pending", "triage"],
                        // D238
                        "description": "triage: a proposal, outside @working."
                    },
                    "discovered_from": { "type": "string" },
                    // D291
                    "annotation": { "type": "string", "description": "The task's first note, in the same transaction." },
                    "client": { "type": "string" }
                },
                "required": ["title"]
            })
        }),
    }
}

pub(in crate::mcp) const fn modify_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_modify_task",
        method: "task.modify",
        write: true,
        destructive: true,
        idempotent: false,
        prep: Prep {
            pin_rev: Some(RevPin::Task),
            ..Prep::NONE
        },
        present: Present::NONE,
        // D75
        description: "Change fields on a task via a `set` map. Returns `{short_id, _rev, \
            set}`, where `set` echoes the RESOLVED value stored for each field named. \
            Optimistic concurrency is ON: when `expected_rev` is omitted this server pins \
            the task's current `_rev`, so a concurrent edit is a `conflict` naming both \
            revs rather than a silent overwrite, and there is no way to opt out. On \
            `conflict`, re-read the task, re-apply, retry.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "set": {
                        "type": "object",
                        "description": "Field → new value, e.g. {\"priority\":\"M\",\"due\":\"2026-07-22T17:00:00+02:00\"}; null clears a field.",
                        "properties": modifiable_fields_schema()
                    },
                    "expected_rev": { "type": "integer", "description": "Optimistic-concurrency guard. Supplied by the server from the task's current `_rev` when omitted; pass it to pin a rev you read earlier. There is no last-writer-wins mode." },
                    // D236
                    "actor": { "type": "string", "description": "Claim holder." },
                    "force_claim": { "type": "boolean", "description": "Override another holder's claim." }
                },
                "required": ["ref", "set"]
            })
        }),
    }
}

pub(in crate::mcp) const fn tag_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_tag_task",
        method: "tag.add",
        write: true,
        destructive: false,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Add one or more tags to a task. Tags are stored lowercase; one containing whitespace is refused. Returns the resulting tag set.",
        schema: LazyLock::new(|| json!({
            "type": "object",
            "properties": {
                "ref": ref_schema(),
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["ref", "tags"]
        })),
    }
}

pub(in crate::mcp) const fn untag_task() -> ToolSpec {
    ToolSpec {
        name: "tasqx_untag_task",
        method: "tag.remove",
        write: true,
        destructive: true,
        idempotent: true,
        prep: Prep::NONE,
        present: Present::NONE,
        description: "Remove one or more tags from a task. Returns the resulting tag set. \
            A tag the task does not carry is `not_found` and removes NONE of the tags \
            named — all or nothing, so a typo can never answer ok.",
        schema: LazyLock::new(|| {
            json!({
                "type": "object",
                "properties": {
                    "ref": ref_schema(),
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["ref", "tags"]
            })
        }),
    }
}
