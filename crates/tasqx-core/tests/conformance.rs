//! The v1 API conformance suite — the contract of record DESIGN.md §11 names.
//!
//! # What this is, and what it deliberately is not
//!
//! Every other test file in this directory tests **behaviour**: a cycle is
//! refused, a cancelled blocker releases its dependents, an import that fails
//! writes nothing. Those are the rules. This file tests the **shape** — the
//! envelope, the `"tasqx":"1"` version string, the error codes, which keys each
//! method's `result` carries and which of them are optional.
//!
//! The distinction is the whole reason this file exists. Rename `unblocked` to
//! `unblocks` in `task.done` and every behaviour test in this crate still
//! passes: the cascade is still computed, still correct, still in the response.
//! What breaks is every client written against v1, silently, at run time. §11
//! declares the API stable and points at "the conformance test suite" as the
//! thing that makes that declaration mean something. Before this file there was
//! no such suite, so the declaration was a sentence in a document.
//!
//! So: an added key is additive and allowed by the freeze — but it must JOIN a
//! shape here, because a shape that quietly tolerates unknown keys cannot tell
//! an addition from a rename (a rename shows up as one key missing *and* one
//! key added, and only the closed check sees the second half). A removed or
//! renamed key is a **major-version** change: restore the name, or bump
//! `dispatch::API_VERSION` to `"2"` and rewrite this file against it.
//!
//! # Derived, not restated
//!
//! The method list is not typed out here. [`cases`] is checked for **set
//! equality** against `tasqx_core::PARAMS`, the same runtime table
//! `core.capabilities` publishes and the params gate enforces. A method added
//! to the API without a case turns this suite red on the floor test, not on a
//! number someone forgot to bump — guards in this repo have shipped green for
//! months because their list was hand-maintained and had quietly shrunk.
//!
//! The error-code set is read out of `src/error.rs`'s own `as_str` arms for the
//! same reason, and the MCP tool→method map is read out of `src/mcp/tools.rs` and
//! cross-checked against the live `tools/list`.
//!
//! # Scope: the JSON API only, and why that is a decision and not an oversight
//!
//! **This suite freezes the core JSON API (DESIGN.md §4). It does not freeze
//! the MCP tool layer (§7).** D7 separates them on purpose: MCP is a *host
//! integration*, versioned by the MCP protocol revision (`PROTOCOL_VERSION`,
//! currently `2025-11-25`), scope-filtered per process, and free to rename a
//! tool or reshape an `inputSchema` when the protocol or the host ecosystem
//! moves. The JSON API is versioned by `tasqx: "1"` and may not. Freezing both
//! in one file would hand MCP the API's immutability guarantee, which nobody
//! promised and which the protocol's own release cadence would break for us.
//!
//! The exclusion is made explicit rather than silent, by two tests that cover
//! its two halves. [`every_mcp_tool_routes_through_a_frozen_json_api_method`]
//! checks the routing table: every tool names a method this file freezes.
//! [`every_mcp_tool_hands_back_the_frozen_result_of_its_method`] checks what
//! actually comes back: each tool is driven through the real `tools/call` path
//! and its JSON block checked against the frozen shape. The second exists
//! because the first was once the whole argument, and a rename inserted between
//! `dispatch` and the wire sailed through it — a name map cannot see
//! post-processing, and `tools_call` does post-process (the `task.get` view).
//! So the *data* an MCP host receives is covered here even though the tool
//! wrapper is not; the day that stops being true, both halves say so. MCP's own
//! behaviour lives in `tests/mcp.rs`.
//!
//! # Where a shape stands
//!
//! `conformance/` has one module per API object, and one per half of the
//! contract that holds for all of them. A frozen result shape is one `const`
//! per case. They are `const` rather than inline literals because a nested
//! shape has to outlive the call, and rather than `static` because a `const`
//! may be read from another `const`'s initializer — which is what lets the
//! composed shapes name their parts instead of repeating them.

#[path = "conformance/case.rs"]
mod case;
#[path = "conformance/coverage.rs"]
mod coverage;
#[path = "conformance/documented.rs"]
mod documented;
#[path = "conformance/envelope.rs"]
mod envelope;
#[path = "conformance/errors.rs"]
mod errors;
#[path = "conformance/mcp_tools.rs"]
mod mcp_tools;
#[path = "conformance/memory.rs"]
mod memory;
#[path = "conformance/notes.rs"]
mod notes;
#[path = "conformance/projects.rs"]
mod projects;
#[path = "conformance/relations.rs"]
mod relations;
#[path = "conformance/reports.rs"]
mod reports;
#[path = "conformance/store.rs"]
mod store;
#[path = "conformance/task_parts.rs"]
mod task_parts;
#[path = "conformance/task_reads.rs"]
mod task_reads;
#[path = "conformance/task_rows.rs"]
mod task_rows;
#[path = "conformance/task_writes.rs"]
mod task_writes;
#[path = "conformance/vocabulary.rs"]
mod vocabulary;

use case::{case, plain_task, pr_on, rich_task, scrub_one, self_report, Case};
use memory::{
    R_MEMORY_ADD, R_MEMORY_GET, R_MEMORY_IMPORT, R_MEMORY_LIST, R_MEMORY_REFRESH, R_MEMORY_REMOVE,
    R_MEMORY_RULINGS, R_MEMORY_SEARCH, R_MEMORY_UPDATE,
};
use notes::{R_NOTE, R_NOTE_LIST, R_NOTE_PROMOTE, R_NOTE_READ, R_NOTE_REMOVE};
use projects::{
    R_PROJECT_ARCHIVE, R_PROJECT_CREATE, R_PROJECT_LIST, R_PROJECT_UNARCHIVE, R_PROJECT_USE,
};
use relations::{
    R_DEPENDENCY, R_DEPENDENCY_ADD, R_GRAPH_ORPHANS, R_GRAPH_QUERY, R_LINK_ADD, R_LINK_LIST,
    R_LINK_REMOVE,
};
use reports::{R_REPORT_OUTCOMES, R_REPORT_SUMMARY};
use serde_json::json;
use store::{
    R_CORE_CAPABILITIES, R_EVENT_LIST, R_EVENT_REVERT, R_OTLP_STATUS, R_REMINDER_FIRE,
    R_STORE_EXPORT, R_STORE_IMPORT,
};
use task_parts::{
    R_ANNOTATION_ADD, R_ANNOTATION_MOVE, R_ANNOTATION_REMOVE, R_ANNOTATION_UPDATE, R_CHECK_ADD,
    R_CHECK_REMOVE, R_CHECK_SET, R_GIT_EVENT, R_TAG_ADD, R_TAG_REMOVE, R_TOKENS_RECOMPUTE,
    R_TOKEN_ADD, R_TOKEN_REMOVE,
};
use task_reads::{
    R_TASK_BRIEF, R_TASK_GET, R_TASK_LIST, R_TASK_LIST_PROJECTED, R_TASK_NEXT, R_TASK_TRIAGE_LIST,
};
use task_writes::{
    R_TASK_ADD, R_TASK_ADJUST_TRACKED, R_TASK_CANCEL, R_TASK_CLAIM, R_TASK_DONE, R_TASK_MODIFY,
    R_TASK_RELEASE, R_TASK_REOPEN, R_TASK_START, R_TASK_STOP, R_TASK_TRIAGE,
};
use tasqx_core::Engine;

/// Every case. Set-compared against `PARAMS` by [`every_frozen_method_is_covered`],
/// so this list cannot fall behind the API without the suite saying so.
fn cases() -> Vec<Case> {
    vec![
        case(
            "project.create",
            "the first create claims the default",
            |_| json!({ "name": "work", "description": "the day job" }),
            R_PROJECT_CREATE,
        ),
        case(
            "project.list",
            "one live project",
            |e| {
                e.project_create(&json!({ "name": "work", "description": "the day job" }))
                    .expect("create");
                json!({ "include_archived": false })
            },
            R_PROJECT_LIST,
        ),
        case(
            "project.use",
            "moving the default off the project that claimed it",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("create");
                e.project_create(&json!({ "name": "home" }))
                    .expect("create");
                json!({ "name": "home" })
            },
            R_PROJECT_USE,
        ),
        case(
            "project.archive",
            "archiving the default clears it (D22)",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("create");
                json!({ "name": "work" })
            },
            R_PROJECT_ARCHIVE,
        ),
        case(
            "project.unarchive",
            "an archived project comes back (D215)",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("create");
                e.project_archive(&json!({ "name": "work" }))
                    .expect("archive");
                json!({ "name": "work" })
            },
            R_PROJECT_UNARCHIVE,
        ),
        case(
            "task.add",
            "every optional column filled, and an open look-alike so `similar` has a row",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("create");
                e.task_add(&json!({ "title": "ship the freeze", "project": "work" }))
                    .expect("seed a look-alike (D237)");
                json!({
                    "title": "ship the freeze",
                    "project": "work",
                    "priority": "H",
                    "due": "2026-07-20T17:00:00Z",
                    "scheduled": "2026-07-19T09:00:00Z",
                    "wait": "2026-07-18T09:00:00Z",
                    "estimate": "PT4H",
                    "tags": ["release", "api"],
                    "recurrence": "every 3 days",
                    "remind": "-1h",
                })
            },
            R_TASK_ADD,
        ),
        case(
            "task.add",
            "#621: a title carrying CLI inline sugar, so `warnings` is observed",
            |e| {
                e.task_add(&json!({ "title": "fix crash +bug due:friday" }))
                    .expect("seed a look-alike (D237)");
                json!({ "title": "fix crash +bug due:friday" })
            },
            R_TASK_ADD,
        ),
        case(
            "task.add",
            "D213: checks and depends_on created with the task",
            |e| {
                plain_task(e);
                json!({ "title": "a plain task", "checks": ["tests pass"], "depends_on": [1] })
            },
            R_TASK_ADD,
        ),
        case(
            "task.add",
            "D238: a proposal filed in triage, found while working on another task",
            |e| {
                plain_task(e);
                json!({ "title": "a plain task", "status": "triage", "discovered_from": 1 })
            },
            R_TASK_ADD,
        ),
        case(
            "task.next",
            "D213: the pick with its summary, and the resume rows",
            |e| {
                plain_task(e);
                plain_task(e);
                e.annotation_add(&json!({ "ref": 1, "body": "Opening note.\n\nMore." }))
                    .expect("annotate");
                e.annotation_add(&json!({ "ref": 2, "body": "Latest note" }))
                    .expect("annotate");
                e.task_start(&json!({ "ref": 2, "actor": "agent-a" }))
                    .expect("start");
                json!({ "resume": true })
            },
            R_TASK_NEXT,
        ),
        case(
            "task.list",
            "the default projection (no `fields`), with a blocked row",
            |e| {
                rich_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                    .expect("dep");
                json!({ "filter": "", "sort": ["-urgency"], "limit": 20 })
            },
            R_TASK_LIST,
        ),
        case(
            "task.list",
            "a window: `offset` past the first row, with `next_offset` still set",
            |e| {
                rich_task(e);
                plain_task(e);
                e.task_add(&json!({ "title": "third" })).expect("add");
                json!({ "sort": ["short_id"], "offset": 1, "limit": 1 })
            },
            R_TASK_LIST,
        ),
        case(
            "task.list",
            "`depends_on` projected, which is the only way it reaches a row",
            |e| {
                rich_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                    .expect("dep");
                json!({ "fields": ["short_id", "depends_on"] })
            },
            R_TASK_LIST_PROJECTED,
        ),
        case(
            "task.get",
            "a pending task with tags, a dependency, a CUT annotation, a scrubbed one, a check \
             and a measurement",
            |e| {
                rich_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dep");
                e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                    .expect("annotate");
                scrub_one(e, 1);
                pr_on(e, 1);
                // D138: marked, so `evidence` is observed non-null — an
                // optional key no fixture emits is documentation rather than a
                // frozen shape.
                let check = e
                    .check_add(&json!({ "ref": 1, "body": "the criterion" }))
                    .expect("check");
                e.check_set(&json!({
                    "ref": 1,
                    "check_id": check["check"]["id"],
                    "state": "passed",
                    "evidence": "proof"
                }))
                .expect("set");
                e.token_add(&self_report(1)).expect("token");
                // D148: a cap SHORTER than the note, so `body_bytes` and
                // `body_truncated` are actually observed. An optional key no
                // case ever produces is a line of documentation, not a frozen
                // shape — this suite says so itself.
                json!({ "ref": 1, "max_body_bytes": 3 })
            },
            R_TASK_GET,
        ),
        case(
            "task.get",
            "#150: `explain: true` adds the urgency_breakdown the default read omits",
            |e| {
                rich_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dep");
                e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                    .expect("annotate");
                scrub_one(e, 1);
                pr_on(e, 1);
                // D138: `checks` is on every `task.get`, so every case that
                // freezes that shape has to emit a row — the suite refuses to
                // freeze a row shape no fixture produces.
                e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                    .expect("check");
                e.token_add(&self_report(1)).expect("token");
                json!({ "ref": 1, "explain": true })
            },
            R_TASK_GET,
        ),
        case(
            "task.get",
            "an active task, so `active_since` is pinned on its non-null branch",
            |e| {
                plain_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dep");
                e.task_start(&json!({ "ref": 1 })).expect("start");
                e.annotation_add(&json!({ "ref": 1, "body": "still going" }))
                    .expect("annotate");
                scrub_one(e, 1);
                pr_on(e, 1);
                e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                    .expect("check");
                e.token_add(&self_report(1)).expect("token");
                json!({ "ref": 1 })
            },
            R_TASK_GET,
        ),
        case(
            "task.start",
            "pending -> active, auto-stopping another running task (#75)",
            |e| {
                plain_task(e);
                plain_task(e);
                // One holder for both, named, so the MCP path (which stamps
                // its connection's actor on a call naming none) auto-stops
                // #2 exactly as the direct call does: D6 is per holder (D236).
                e.task_start(&json!({ "ref": 2, "actor": "conformance" }))
                    .expect("start #2 first");
                json!({ "ref": 1, "keep": false, "client": "conformance", "actor": "conformance" })
            },
            R_TASK_START,
        ),
        case(
            "task.stop",
            "active -> pending, the interval folded into tracked time",
            |e| {
                plain_task(e);
                e.task_start(&json!({ "ref": 1 })).expect("start");
                json!({ "ref": 1 })
            },
            R_TASK_STOP,
        ),
        case(
            "task.claim",
            "a fresh claim with a named lease (D236)",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "lease": "1h", "actor": "agent-1" })
            },
            R_TASK_CLAIM,
        ),
        case(
            "task.release",
            "the holder gives its claim up (D236)",
            |e| {
                plain_task(e);
                e.task_claim(&json!({ "ref": 1, "actor": "agent-1" }))
                    .expect("claim");
                json!({ "ref": 1, "actor": "agent-1" })
            },
            R_TASK_RELEASE,
        ),
        case(
            "task.adjust_tracked",
            "a negative correction on a done task (D166)",
            |e| {
                plain_task(e);
                e.task_modify(&json!({ "ref": 1, "set": { "tracked": "3h" } }))
                    .expect("tracked");
                e.task_done(&json!({ "ref": 1 })).expect("done");
                json!({ "ref": 1, "delta": "-2h25m", "reason": "idle gap" })
            },
            R_TASK_ADJUST_TRACKED,
        ),
        case(
            "task.done",
            "a recurring completion: `spawned` present, `tokens_hint` present (D50)",
            |e| {
                e.task_add(&json!({
                    "title": "water the plants",
                    "due": "2026-07-20T17:00:00Z",
                    "recurrence": "every 3 days",
                }))
                .expect("add");
                json!({ "ref": 1 })
            },
            R_TASK_DONE,
        ),
        case(
            "task.done",
            "a self-reported completion: neither optional key appears",
            |e| {
                plain_task(e);
                json!({
                    "ref": 1,
                    "tool": "claude-code",
                    "model": "opus",
                    "input_tokens": 100,
                    "output_tokens": 20,
                    "cache_read_tokens": 0,
                    "cache_creation_tokens": 0,
                    "session_id": "s-1",
                    "client": "conformance",
                })
            },
            R_TASK_DONE,
        ),
        case(
            "task.done",
            "D150: a completion forced past an open blocker, so `forced` and `blocked_by` are \
             observed — an optional key no fixture emits is documentation rather than a frozen \
             shape",
            |e| {
                plain_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dep");
                json!({ "ref": 1, "force": true })
            },
            R_TASK_DONE,
        ),
        case(
            "task.modify",
            "a `set` under an expected_rev that matches",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "set": { "priority": "M" }, "expected_rev": 1 })
            },
            R_TASK_MODIFY,
        ),
        case(
            "task.modify",
            "#621: a `set` title carrying CLI inline sugar, so `warnings` is observed",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "set": { "title": "fix it !H est:2h" } })
            },
            R_TASK_MODIFY,
        ),
        case(
            "task.cancel",
            "cancelling a blocker releases its dependents (D11)",
            |e| {
                plain_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                    .expect("dep");
                json!({ "ref": 1 })
            },
            R_TASK_CANCEL,
        ),
        case(
            "task.reopen",
            "done -> pending, with a dependent that goes back to blocked",
            |e| {
                plain_task(e);
                e.task_add(&json!({ "title": "dependent" })).expect("add");
                e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                    .expect("dep");
                e.task_done(&json!({ "ref": 1 })).expect("done");
                json!({ "ref": 1 })
            },
            R_TASK_REOPEN,
        ),
        case(
            "task.triage",
            "a proposal marked a duplicate: cancelled, notes moved, linked (D238)",
            |e| {
                plain_task(e);
                e.task_add(&json!({ "title": "again", "status": "triage" }))
                    .expect("add");
                json!({ "ref": 2, "action": "duplicate", "of": 1 })
            },
            R_TASK_TRIAGE,
        ),
        case(
            "task.triage_list",
            "the inbox, one page of two: a proposal with its client and origin (D238)",
            |e| {
                plain_task(e);
                e.task_add(&json!({ "title": "found", "status": "triage",
                                    "discovered_from": 1, "client": "agent 1" }))
                    .expect("add");
                e.task_add(&json!({ "title": "again", "status": "triage" }))
                    .expect("add");
                json!({ "limit": 1 })
            },
            R_TASK_TRIAGE_LIST,
        ),
        case(
            "tag.add",
            "the response carries the task's FULL tag set",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "tags": ["blocking"] })
            },
            R_TAG_ADD,
        ),
        case(
            "tag.remove",
            "the full set plus what came off (D52)",
            |e| {
                e.task_add(&json!({ "title": "tagged", "tags": ["a", "b"] }))
                    .expect("add");
                json!({ "ref": 1, "tags": ["a"] })
            },
            R_TAG_REMOVE,
        ),
        case(
            "annotation.add",
            "the note comes back with its id and timestamp",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "body": "a note worth keeping" })
            },
            R_ANNOTATION_ADD,
        ),
        case(
            "annotation.remove",
            "the answer names the id and when it went — never the scrubbed body (D113)",
            |e| {
                plain_task(e);
                let added = e
                    .annotation_add(&json!({ "ref": 1, "body": "a secret pasted by mistake" }))
                    .expect("add");
                json!({ "ref": 1, "annotation_id": added["annotation"]["id"] })
            },
            R_ANNOTATION_REMOVE,
        ),
        case(
            "annotation.update",
            "the corrected note comes back under its own id and timestamp (D165)",
            |e| {
                plain_task(e);
                let added = e
                    .annotation_add(&json!({ "ref": 1, "body": "a wrong sentence" }))
                    .expect("add");
                json!({
                    "ref": 1,
                    "annotation_id": added["annotation"]["id"],
                    "body": "the right sentence",
                })
            },
            R_ANNOTATION_UPDATE,
        ),
        case(
            "annotation.move",
            "the note comes back under its own id, with the task it now sits on (D211)",
            |e| {
                plain_task(e);
                e.task_add(&json!({ "title": "the right task" }))
                    .expect("second task");
                let added = e
                    .annotation_add(&json!({ "ref": 1, "body": "written on the wrong task" }))
                    .expect("add");
                json!({ "ref": 1, "annotation_id": added["annotation"]["id"], "to": 2 })
            },
            R_ANNOTATION_MOVE,
        ),
        case(
            "token.add",
            "one self-report measurement",
            |e| {
                plain_task(e);
                self_report(1)
            },
            R_TOKEN_ADD,
        ),
        case(
            "token.remove",
            "an existing self-report measurement, by id",
            |e| {
                plain_task(e);
                let added = e.token_add(&self_report(1)).expect("measurement");
                json!({ "measurement_id": added["measurement"]["id"] })
            },
            R_TOKEN_REMOVE,
        ),
        case(
            "tokens.recompute",
            "the safe default (dry_run) over one stored log-parse row",
            |e| {
                plain_task(e);
                e.task_done(&json!({ "ref": 1 })).expect("done");
                e.token_add(&json!({
                    "ref": 1,
                    "tool": "claude-code",
                    "source": "log-parse",
                    "input_tokens": 10,
                    "output_tokens": 5,
                    "cache_read_tokens": 0,
                    "cache_creation_tokens": 0,
                    "confidence": "low",
                }))
                .expect("log-parse row");
                json!({})
            },
            R_TOKENS_RECOMPUTE,
        ),
        case(
            "dependency.add",
            "the edge, the full dependency list, and the derived blocked flag",
            |e| {
                plain_task(e);
                plain_task(e);
                json!({ "ref": 2, "depends_on": 1 })
            },
            R_DEPENDENCY_ADD,
        ),
        case(
            "dependency.remove",
            "the same shape as add, so a client reads one answer",
            |e| {
                plain_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
                    .expect("dep");
                json!({ "ref": 2, "depends_on": 1 })
            },
            R_DEPENDENCY,
        ),
        case(
            "link.add",
            "a fresh link between a task and a memory doc, with metadata",
            |e| {
                plain_task(e);
                let doc = e
                    .memory_add(&json!({ "title": "the ruling", "body": "links are D160" }))
                    .expect("doc");
                json!({
                    "from": 1,
                    "to": format!("memory:{}", doc["id"].as_str().expect("id")),
                    "relation": "references",
                    "metadata": { "why": "the design note" },
                })
            },
            R_LINK_ADD,
        ),
        case(
            "link.remove",
            "an existing link, by its own id",
            |e| {
                plain_task(e);
                plain_task(e);
                let link = e
                    .link_add(&json!({ "from": 1, "to": 2, "relation": "references" }))
                    .expect("link");
                json!({ "id": link["id"] })
            },
            R_LINK_REMOVE,
        ),
        case(
            "link.list",
            "one node's links, from both directions",
            |e| {
                plain_task(e);
                plain_task(e);
                e.link_add(&json!({ "from": 1, "to": 2, "relation": "references" }))
                    .expect("link");
                json!({ "ref": 1, "limit": 10, "offset": 0 })
            },
            R_LINK_LIST,
        ),
        case(
            "graph.query",
            "a task root reaching a dependency, a note, its project and a linked doc",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("project");
                e.task_add(&json!({
                    "title": "the root task",
                    "project": "work",
                    "priority": "H",
                    "tags": ["alpha"],
                }))
                .expect("task");
                e.task_add(
                    &json!({ "title": "the blocker", "project": "work", "tags": ["alpha"] }),
                )
                .expect("task");
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dependency");
                e.annotation_add(&json!({ "ref": 1, "body": "the opening note" }))
                    .expect("note");
                let doc = e
                    .memory_add(&json!({
                        "title": "the root task",
                        "body": "the ruling behind it",
                        "project": "work",
                    }))
                    .expect("doc");
                e.link_add(&json!({
                    "from": 1,
                    "to": format!("memory:{}", doc["id"].as_str().expect("id")),
                    "relation": "references",
                }))
                .expect("link");
                // Every optional param at once, so the frozen shape is pinned
                // on the answer a client that sends all of them receives — an
                // inferred edge included, which is the only way `confidence`
                // is seen on its non-null branch.
                json!({
                    "root": 1,
                    "depth": 2,
                    "node_types": ["task", "memory", "annotation", "project"],
                    "relation_types": [
                        "depends_on", "has_annotation", "belongs_to_project",
                        "references", "search_match", "shared_tag",
                    ],
                    "project": "work",
                    "status": "pending",
                    "tags": ["alpha"],
                    "modified_after": "2000-01-01T00:00:00Z",
                    "modified_before": "2099-01-01T00:00:00Z",
                    "include_inferred": true,
                    "max_nodes": 100,
                    "max_edges": 100,
                })
            },
            R_GRAPH_QUERY,
        ),
        // The whole-store mode: `root` is null and `select` is a string, the
        // two fields a walk fills the other way round.
        case(
            "graph.query",
            "select blocked: the open tasks with an unmet blocker, root null",
            |e| {
                plain_task(e);
                plain_task(e);
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dependency");
                json!({ "root": null, "select": "blocked" })
            },
            R_GRAPH_QUERY,
        ),
        case(
            "graph.query",
            "select orphans: the nodes no edge touches, root left out",
            |e| {
                plain_task(e);
                json!({ "select": "orphans" })
            },
            R_GRAPH_ORPHANS,
        ),
        case(
            "memory.add",
            "one doc, beside a look-alike so `similar` has a row",
            |e| {
                e.memory_add(&json!({ "title": "the freeze", "body": "v1 is stable" }))
                    .expect("seed a look-alike (D237)");
                e.memory_search(&json!({ "query": "index the look-alike" }))
                    .expect("a search stores its vector");
                json!({ "title": "the freeze", "body": "v1 is stable", "source": "DESIGN.md" })
            },
            R_MEMORY_ADD,
        ),
        // #101: the conditional `hint` has no other fixture — it appears only
        // on the add that carries its scope PAST `STANDING_SOFT_CAP`, so the
        // setup has to fill the scope first. Without this case the key is a
        // line of documentation nothing type-checks.
        case(
            "memory.add",
            "a standing doc that crosses the soft cap, so the consolidation `hint` appears",
            |e| {
                for i in 0..tasqx_core::engine::STANDING_SOFT_CAP {
                    e.memory_add(&json!({
                        "title": format!("ruling {i}"),
                        "body": "one line",
                        "standing": true,
                    }))
                    .expect("seed a standing doc");
                }
                e.memory_add(&json!({ "title": "one too many", "body": "the line over the cap" }))
                    .expect("seed a look-alike (D237)");
                e.memory_search(&json!({ "query": "index the look-alike" }))
                    .expect("a search stores its vector");
                json!({ "title": "one too many", "body": "the line over the cap", "standing": true })
            },
            R_MEMORY_ADD,
        ),
        case(
            "memory.search",
            "a hit across docs and annotations",
            |e| {
                e.memory_add(&json!({
                    "title": "the freeze",
                    "body": "conformance is the contract of record",
                    "source": "DESIGN.md",
                }))
                .expect("doc");
                json!({ "query": "conformance", "limit": 10, "scope": "all", "raw": false })
            },
            R_MEMORY_SEARCH,
        ),
        case(
            "memory.search",
            "the meaning list alone, which runs no expression (D196)",
            |e| {
                e.memory_add(&json!({
                    "title": "incident log",
                    "body": "login errors after the SSO change",
                }))
                .expect("doc");
                json!({ "query": "authentication problems", "mode": "semantic", "min_similarity": 0.3 })
            },
            R_MEMORY_SEARCH,
        ),
        case(
            "memory.get",
            "one doc, whole — the body a search hit only excerpts",
            |e| {
                let added = e
                    .memory_add(&json!({
                        "title": "the freeze",
                        "body": "conformance is the contract of record",
                        "source": "DESIGN.md",
                    }))
                    .expect("doc");
                json!({ "id": added["id"] })
            },
            R_MEMORY_GET,
        ),
        case(
            "memory.get",
            "D305: a slice from an offset, cut, so every marker is observed",
            |e| {
                let added = e
                    .memory_add(&json!({ "title": "long", "body": "abcdefghij" }))
                    .expect("doc");
                json!({ "id": added["id"], "body_offset": 2, "max_body_bytes": 3 })
            },
            R_MEMORY_GET,
        ),
        case(
            "memory.remove",
            "an existing doc, by id",
            |e| {
                let added = e
                    .memory_add(&json!({ "title": "throwaway", "body": "gone soon" }))
                    .expect("doc");
                json!({ "id": added["id"] })
            },
            R_MEMORY_REMOVE,
        ),
        case(
            "memory.import",
            "a two-doc batch, one replacing by source and one without",
            |e| {
                // #972: a replace, so `replaced_docs` carries a row to check.
                e.memory_add(&json!({ "title": "old", "body": "zero", "source": "a.md" }))
                    .expect("doc");
                json!({ "docs": [
                    { "title": "one", "body": "first", "source": "a.md" },
                    { "title": "two", "body": "second" },
                ]})
            },
            R_MEMORY_IMPORT,
        ),
        case(
            "memory.refresh",
            "one doc whose file was edited, one whose file is gone, one untouched",
            |e| {
                // A dir per CALL, not per process: several tests walk
                // `cases()` and they run on parallel threads, so one setup
                // clearing a shared directory would delete the files another
                // had just written.
                static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "tasqx-conformance-refresh-{}-{seq}",
                    std::process::id()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).expect("scratch dir");
                let write = |name: &str, text: &str| {
                    let path = dir.join(name);
                    std::fs::write(&path, text).expect("write a doc file");
                    path
                };
                let edited = write("edited.md", "# edited\n\nbefore");
                let doomed = write("doomed.md", "# doomed\n\nstill here");
                let steady = write("steady.md", "# steady\n\nunchanged");
                // No `origin_mtime`/`origin_size`, so every doc takes the byte
                // compare rather than the metadata fast filter — the arm that
                // has to be right, and the one a second-granularity mtime
                // cannot make flaky.
                let doc = |title: &str, body: &str, path: &std::path::Path| {
                    json!({
                        "title": title,
                        "body": body,
                        "source": format!("docs/{}", path.file_name().unwrap().to_string_lossy()),
                        "origin_path": path.to_string_lossy(),
                    })
                };
                e.memory_import(&json!({ "docs": [
                    doc("edited", "# edited\n\nbefore", &edited),
                    doc("doomed", "# doomed\n\nstill here", &doomed),
                    doc("steady", "# steady\n\nunchanged", &steady),
                ]}))
                .expect("import three docs off real files");
                std::fs::write(&edited, "# edited\n\nafter").expect("edit one");
                std::fs::remove_file(&doomed).expect("delete one");
                json!({})
            },
            R_MEMORY_REFRESH,
        ),
        case(
            "memory.rulings",
            "one project ruling, for a directory named after the project",
            |e| {
                e.project_create(&json!({ "name": "home" }))
                    .expect("project");
                e.memory_add(&json!({
                    "title": "Standing ruling",
                    "body": "Quarterly key rotation.",
                    "project": "home",
                    "standing": true
                }))
                .expect("standing doc");
                json!({ "workdir": "/no/such/home", "max_bytes": 1000 })
            },
            R_MEMORY_RULINGS,
        ),
        case(
            "memory.list",
            "a page of docs, newest-modified first",
            |e| {
                e.memory_add(&json!({ "title": "one", "body": "first" }))
                    .expect("doc");
                json!({ "limit": 10, "offset": 0 })
            },
            R_MEMORY_LIST,
        ),
        case(
            "memory.update",
            "an existing doc, correcting its body in place",
            |e| {
                let added = e
                    .memory_add(&json!({ "title": "the freeze", "body": "v1 is stable" }))
                    .expect("doc");
                json!({ "id": added["id"], "body": "v1 is stable, corrected" })
            },
            R_MEMORY_UPDATE,
        ),
        case(
            "note.add",
            "a note with a link, filed under a project",
            |e| {
                e.project_create(&json!({ "name": "home" }))
                    .expect("project");
                json!({ "body": "read https://example.com", "project": "home" })
            },
            R_NOTE,
        ),
        case(
            "note.list",
            "every status, searched and filtered to links",
            |e| {
                e.note_add(&json!({ "body": "see https://example.com" }))
                    .expect("note");
                // A cap shorter than the body, so D148's pair is observed.
                json!({ "status": "all", "links": true, "query": "example", "limit": 10, "offset": 0, "max_body_bytes": 3 })
            },
            R_NOTE_LIST,
        ),
        case(
            "note.get",
            "one note by short id",
            |e| {
                e.note_add(&json!({ "body": "find me" })).expect("note");
                json!({ "id": 1, "max_body_bytes": 3 })
            },
            R_NOTE_READ,
        ),
        case(
            "note.update",
            "a note archived and corrected at its rev",
            |e| {
                e.note_add(&json!({ "body": "draft" })).expect("note");
                json!({ "id": 1, "body": "better", "status": "archived", "expected_rev": 0 })
            },
            R_NOTE,
        ),
        case(
            "note.remove",
            "a note, by short id",
            |e| {
                e.note_add(&json!({ "body": "gone soon" })).expect("note");
                json!({ "id": 1, "expected_rev": 0 })
            },
            R_NOTE_REMOVE,
        ),
        case(
            "note.promote",
            "a note filed as a task",
            |e| {
                e.note_add(&json!({ "body": "ship it\nwith detail" }))
                    .expect("note");
                json!({ "id": 1, "to": "task", "expected_rev": 0 })
            },
            R_NOTE_PROMOTE,
        ),
        case(
            "note.promote",
            "a note filed as a memory doc under a given title",
            |e| {
                e.note_add(&json!({ "body": "a lesson" })).expect("note");
                json!({ "id": 1, "to": "memory", "title": "Lesson" })
            },
            R_NOTE_PROMOTE,
        ),
        case(
            "report.summary",
            "grouped by project, with three metrics selected",
            |e| {
                rich_task(e);
                json!({
                    "group_by": "project",
                    "filter": "",
                    "metrics": ["count", "est_total", "overdue"],
                    "all": false,
                })
            },
            R_REPORT_SUMMARY,
        ),
        case(
            "check.add",
            "a task gaining its first acceptance criterion",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "body": "the notes name every breaking change" })
            },
            R_CHECK_ADD,
        ),
        case(
            "check.set",
            "one criterion marked passed, with its citation",
            |e| {
                plain_task(e);
                let added = e
                    .check_add(&json!({ "ref": 1, "body": "the suite is green" }))
                    .expect("check");
                json!({
                    "ref": 1,
                    "check_id": added["check"]["id"],
                    "state": "passed",
                    "evidence": "cargo test --workspace: 0 failed"
                })
            },
            R_CHECK_SET,
        ),
        case(
            "git.event",
            "a merged PR on a task with no checks, which completes it",
            |e| {
                plain_task(e);
                json!({
                    "event": "merged", "branch": "task/1-x",
                    "pr": "https://github.com/o/r/pull/7", "sha": "abc1234"
                })
            },
            R_GIT_EVENT,
        ),
        case(
            "check.remove",
            "a criterion that was the wrong thing to ask",
            |e| {
                plain_task(e);
                let added = e
                    .check_add(&json!({ "ref": 1, "body": "wrong criterion" }))
                    .expect("check");
                json!({ "ref": 1, "check_id": added["check"]["id"] })
            },
            R_CHECK_REMOVE,
        ),
        case(
            "task.brief",
            "a task with an annotated prerequisite, a dependent, and a memory doc it matches",
            |e| {
                rich_task(e);
                plain_task(e);
                // #1 briefed: #2 is its prerequisite and #3 is what it
                // releases, so BOTH neighbourhood arrays carry a row and both
                // frozen row shapes are actually checked.
                e.task_add(&json!({ "title": "waits on the brief's subject" }))
                    .expect("dependent");
                e.dependency_add(&json!({ "ref": 1, "depends_on": 2 }))
                    .expect("dependency");
                e.dependency_add(&json!({ "ref": 3, "depends_on": 1 }))
                    .expect("dependent edge");
                e.annotation_add(&json!({ "ref": 2, "body": "decided: the envelope is frozen" }))
                    .expect("the prerequisite's conclusion");
                // #657: shares "freeze" with the derived query so this is a
                // GENUINE doc hit — it used to reach `hits` only through the
                // subject's own annotation below matching too (the exact
                // self-echo #607 found), which the brief now excludes.
                e.memory_add(&json!({
                    "title": "Envelope rules",
                    "body": "Every request carries a tasqx version and a method; the freeze holds across releases."
                }))
                .expect("doc");
                // The task half's row shapes are frozen too, so #1 needs a
                // row in every array `task.get` answers with, and the search
                // needs a hit — a row shape no fixture produces is unchecked.
                // The cap is shorter than the note so D148's markers show.
                // D220: two notes and a page of one, so the task half's
                // `annotations_next_offset` is observed as a number on the
                // brief and not only as `task.get`'s.
                e.annotation_add(&json!({ "ref": 1, "body": "an older note" }))
                    .expect("annotate the subject");
                e.annotation_add(&json!({ "ref": 1, "body": "shipping the freeze today" }))
                    .expect("annotate the subject");
                // D170's `last_time` is present only on a recurrence spawn, so
                // #1 is made one — through `store.import`, the door that writes
                // `spawned_from` directly — naming #2 as its predecessor.
                // Before the scrub: an import replaces the annotations
                // wholesale and would take the tombstone with it.
                let mut doc = e.store_export(&json!({})).expect("export to edit");
                let tasks = doc["tasks"].as_array_mut().expect("tasks");
                let predecessor =
                    tasks.iter().find(|t| t["short_id"] == 2).expect("#2")["id"].clone();
                let subject = tasks.iter_mut().find(|t| t["short_id"] == 1).expect("#1");
                subject["spawned_from"] = predecessor;
                e.store_import(&doc).expect("re-import as a spawn");
                scrub_one(e, 1);
                pr_on(e, 1);
                e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                    .expect("check");
                e.token_add(&self_report(1)).expect("token");
                // D248: an unscoped standing ruling, so `rulings: true`
                // answers a `rulings_section` string.
                e.memory_add(&json!({
                    "title": "Standing ruling",
                    "body": "Quarterly key rotation.",
                    "standing": true
                }))
                .expect("standing doc");
                json!({ "ref": 1, "max_body_bytes": 3, "annotations_limit": 1, "rulings": true })
            },
            R_TASK_BRIEF,
        ),
        case(
            "report.outcomes",
            "a completion that came back, a completion that stayed done, and abandoned work",
            |e| {
                rich_task(e);
                plain_task(e);
                // #1 is completed, reopened and completed again: rework, and
                // the case that proves scope is the CLOSING rather than the
                // current status — a task scoped by status would be `pending`
                // between the two and absent from the report entirely.
                e.task_done(&json!({ "ref": 1 })).expect("done");
                e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
                // Completed WITH a self-report, so `cost` carries real
                // buckets and the optional `confidence` is actually observed —
                // an optional key no fixture emits is documentation rather
                // than a frozen shape.
                // D139: a budget small enough that the self-report below blows
                // it, so `overrun.refs` carries a row and its frozen shape is
                // actually checked rather than merely declared.
                e.task_modify(&json!({ "ref": 1, "set": { "budget_tokens": 10 } }))
                    .expect("budget");
                // D138: left open through the completion, so `unproven.refs`
                // carries a row rather than freezing a shape no fixture emits.
                e.check_add(&json!({ "ref": 1, "body": "nobody proved this" }))
                    .expect("check");
                e.task_done(&json!({
                    "ref": 1,
                    "tool": "claude-code",
                    "input_tokens": 120,
                    "output_tokens": 40,
                    "cache_read_tokens": 9_000,
                    "cache_creation_tokens": 250,
                }))
                .expect("done again");
                // #2 is started and then dropped, so `abandonment` has both a
                // ref and a nonzero `tracked_total` to freeze.
                e.task_start(&json!({ "ref": 2 })).expect("start");
                e.task_cancel(&json!({ "ref": 2 })).expect("cancel");
                json!({ "group_by": "project", "filter": "" })
            },
            R_REPORT_OUTCOMES,
        ),
        case(
            "store.export",
            "a document carrying a done task, an active task, a project, a doc and a check",
            |e| {
                rich_task(e);
                e.check_add(&json!({ "ref": 1, "body": "the criterion" }))
                    .expect("check");
                plain_task(e);
                e.task_start(&json!({ "ref": 2 })).expect("start");
                e.task_stop(&json!({ "ref": 2 })).expect("stop");
                // Both tasks are annotated, not just one: the row shape below
                // `annotations` is checked per row, so a task without one would
                // leave that row's nested keys unexamined. Task 2's note lands
                // BEFORE its completion, so the completion pins it (D165) and
                // the optional `delivered_annotation_id` is observed present.
                e.annotation_add(&json!({ "ref": 2, "body": "and another" }))
                    .expect("annotate");
                e.task_done(&json!({ "ref": 2 })).expect("done");
                e.task_start(&json!({ "ref": 1 })).expect("start");
                e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
                    .expect("annotate");
                // D138, and for the annotations' reason one relation over: the
                // row shape under `checks` is checked PER ROW, so a task
                // without one leaves that row's nested keys unexamined.
                e.check_add(&json!({ "ref": 2, "body": "a second criterion" }))
                    .expect("check");
                pr_on(e, 1);
                pr_on(e, 2);
                let doc = e
                    .memory_add(&json!({ "title": "kept", "body": "knowledge", "source": "x.md" }))
                    .expect("doc");
                // D181: `links` is an array like `tasks` and `docs`, so its row
                // shape below is checked PER ROW — a document carrying none
                // would leave every key under it unexamined, which is how the
                // conditional `tokens` key went unfrozen for so long.
                e.link_add(&json!({
                    "from": 1,
                    "to": format!("memory:{}", doc["id"].as_str().expect("doc id")),
                    "relation": "references",
                }))
                .expect("link");
                // A start/stop inside one test run banks zero seconds — both
                // timestamps land in the same second — and `tracked_seconds` is
                // omitted when it is zero, so the export above would carry the
                // key on no task at all. It is set here the way a restore sets
                // it: through `store.import`, which is the only door that
                // writes banked time directly and is exactly the path D42's key
                // exists for.
                let mut doc = e.store_export(&json!({})).expect("export to edit");
                let task = doc["tasks"]
                    .as_array_mut()
                    .expect("the export carries tasks")
                    .iter_mut()
                    .find(|t| t["short_id"] == 2)
                    .expect("the completed task is in the export");
                task["tracked_seconds"] = json!(3600);
                // D170's conditional key, set the same way: #2 recorded as a
                // spawn of #1, so `spawned_from` appears on an exported row.
                let predecessor = doc["tasks"]
                    .as_array()
                    .expect("tasks")
                    .iter()
                    .find(|t| t["short_id"] == 1)
                    .expect("#1")["id"]
                    .clone();
                let task = doc["tasks"]
                    .as_array_mut()
                    .expect("tasks")
                    .iter_mut()
                    .find(|t| t["short_id"] == 2)
                    .expect("#2");
                task["spawned_from"] = predecessor;
                e.store_import(&doc).expect("re-import with banked time");
                // D166's `tracked_adjustment_seconds` is conditional on the
                // same rule; a correction on the done task makes it appear.
                e.task_adjust_tracked(&json!({ "ref": 2, "delta": "-10m", "reason": "idle gap" }))
                    .expect("adjust");
                // A measurement, because `tokens` is a THIRD conditional export
                // key beside `tracked_seconds` and `active_since`, and this
                // fixture seeded no measurement at all — so the key appeared on
                // no exported row, and its absence from the frozen shape above
                // was invisible: renaming `out["tokens"]` in export/task_rows.rs left
                // this entire suite green (review finding).
                //
                // AFTER the re-import above, not before, and the order is the
                // point. Seeded earlier, the measurement rides along in the
                // document that gets edited and fed back through `store.import`
                // — and `IMPORT_TASK_KEYS` is a closed gate, so a renamed export
                // key would blow up in that helper with a message about an
                // unknown import field, several steps before the shape check
                // ever ran. Red either way, but a red run that names the wrong
                // thing sends the next reader to the wrong file.
                e.token_add(&self_report(1)).expect("measure");
                // D236's conditional pair: a claimed open task — by the shell,
                // whose anonymous clock #1 runs on.
                e.task_claim(&json!({ "ref": 1 })).expect("claim");
                // D241: a note, so the `notes` row shape is checked.
                e.note_add(&json!({ "body": "an idea" })).expect("note");
                json!({})
            },
            R_STORE_EXPORT,
        ),
        case(
            "store.import",
            "a real export document, round-tripped into a fresh store",
            |_| {
                // Built from an export rather than by hand: the import gate is
                // closed (`IMPORT_TASK_KEYS`), so a hand-written payload would
                // freeze this file's idea of a task document instead of the
                // engine's.
                let source = Engine::open_in_memory().expect("source store");
                rich_task(&source);
                let doc = source
                    .memory_add(&json!({ "title": "kept", "body": "knowledge" }))
                    .expect("doc");
                // D181: so the document carries a `links` section and
                // `links_imported` counts something rather than freezing the
                // key over a path nothing walked.
                source
                    .link_add(&json!({
                        "from": 1,
                        "to": format!("memory:{}", doc["id"].as_str().expect("doc id")),
                        "relation": "references",
                    }))
                    .expect("link");
                source.store_export(&json!({})).expect("export")
            },
            R_STORE_IMPORT,
        ),
        case(
            "event.list",
            "the audit log, newest first",
            |e| {
                plain_task(e);
                json!({ "limit": 50 })
            },
            R_EVENT_LIST,
        ),
        case(
            "event.list",
            "in append order (`order: \"append\"`, D256)",
            |e| {
                plain_task(e);
                json!({ "ref": 1, "order": "append" })
            },
            R_EVENT_LIST,
        ),
        case(
            "event.revert",
            "undoing the newest event, a `tag.remove` (D54)",
            |e| {
                e.task_add(&json!({ "title": "tagged", "tags": ["a"] }))
                    .expect("add");
                e.tag_remove(&json!({ "ref": 1, "tags": ["a"] }))
                    .expect("untag");
                json!({})
            },
            R_EVENT_REVERT,
        ),
        case(
            "reminder.fire",
            "a first fire, so `fired` is true",
            |e| {
                e.task_add(&json!({
                    "title": "ripe",
                    "due": "2026-07-20T17:00:00Z",
                    "remind": "-1h",
                }))
                .expect("add");
                json!({ "ref": 1, "at": "2026-07-20T16:00:00Z" })
            },
            R_REMINDER_FIRE,
        ),
        case(
            "core.capabilities",
            "the feature-detection read every client starts with",
            |e| {
                e.project_create(&json!({ "name": "work" }))
                    .expect("create");
                json!({})
            },
            R_CORE_CAPABILITIES,
        ),
        case(
            "otlp.status",
            "an empty buffer, so `last_seen` exercises its null arm (#222)",
            |_| json!({}),
            R_OTLP_STATUS,
        ),
    ]
}
