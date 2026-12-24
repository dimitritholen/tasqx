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
//! same reason, and the MCP tool→method map is read out of `src/mcp/tools/` and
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

use tasqx_scratch as _;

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

use case::Case;

/// Every case. Set-compared against `PARAMS` by [`every_frozen_method_is_covered`],
/// so this list cannot fall behind the API without the suite saying so.
fn cases() -> Vec<Case> {
    [
        projects::CASES,
        task_writes::CASES,
        task_reads::CASES,
        task_parts::CASES,
        relations::CASES,
        memory::CASES,
        notes::CASES,
        reports::CASES,
        store::CASES,
    ]
    .into_iter()
    .flatten()
    .copied()
    .collect()
}
