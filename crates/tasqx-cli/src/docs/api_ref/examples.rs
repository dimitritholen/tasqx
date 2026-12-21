//! One worked call per method, and the answer it got.

use std::sync::LazyLock;

use serde_json::Value;

use crate::docs::fixtures;
use crate::docs::term::capabilities_snippet;

mod others;
mod tasks;

/// One worked call per method.
#[derive(Clone, Copy)]
pub(in crate::docs) struct Example {
    pub(super) method: &'static str,
    /// The request envelope, verbatim. For a captured row this is byte-for-byte
    /// the manifest's `stdin` column, and a test holds the two equal.
    pub(super) request: &'static str,
    /// The `docs-fixtures` row that captured the answer, or `""`.
    pub(super) fixture: &'static str,
    /// The hand-written answer, for a method whose real one cannot be
    /// captured. Empty whenever `fixture` is not.
    pub(super) response: &'static str,
    /// Why this method's answer cannot be a fixture. Empty for a captured one;
    /// rendered on the page beside the example, because a reader must never
    /// mistake an invented response for a reproducible one.
    pub(in crate::docs) why: &'static str,
}

/// One request/response pair per method.
///
/// Most of them name a `docs-fixtures` row: the request in `request` is
/// byte-for-byte the manifest's `stdin` column (a test holds the two equal),
/// and the response is what the binary printed for it on the pinned day.
///
/// The rest cannot be captured, each for a reason the manifest's own header
/// argues: a freshly minted v7 id whose low bits are random (`task.add`,
/// `annotation.add`, `check.add`, `memory.add`, `memory.import`, `token.add`,
/// `project.create`), a hit's `rank`, which moves with bm25's order and bm25
/// is computed through the platform's `log()` (`memory.search`,
/// `task.brief`), a response that is the whole store
/// (`store.export`), this machine's own paths (`core.capabilities`), or an
/// answer that depends on store state no fixture can pin (`event.revert`).
/// Those carry `why`, which the page prints beside the example.
pub(super) static EXAMPLES: LazyLock<Vec<Example>> =
    LazyLock::new(|| [tasks::TASKS, others::OTHERS].concat());

/// The `params` object of a method's example request, for the MCP page: the two
/// references show ONE call per method rather than two plausible ones.
pub(in crate::docs) fn example_params(method: &str) -> Value {
    serde_json::from_str::<Value>(example(method).request)
        .ok()
        .and_then(|v| v.get("params").cloned())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub(in crate::docs) fn example(method: &str) -> &'static Example {
    EXAMPLES
        .iter()
        .find(|e| e.method == method)
        .unwrap_or_else(|| panic!("no example for `{method}` in docs/api_ref/examples"))
}

/// The response an example shows, parsed.
///
/// One example has neither a fixture nor a literal: `core.capabilities` answers
/// with this machine's own store path, so the page renders the handshake this
/// build really emits with a plausible store substituted (D74), derived here
/// exactly as the section at the top of the page derives it.
pub(in crate::docs) fn response_json(ex: &Example) -> Value {
    let text = if ex.fixture.is_empty() && ex.response.is_empty() {
        capabilities_snippet()
    } else if ex.fixture.is_empty() {
        ex.response.to_string()
    } else {
        fixtures::screen(ex.fixture)
            .unwrap_or_else(|| {
                panic!(
                    "`{}` names fixture `{}`, which is not captured; add a row to \
                     crates/tasqx-cli/docs-fixtures/manifest.tsv and re-run \
                     scripts/docs-capture.sh",
                    ex.method, ex.fixture
                )
            })
            .to_string()
    };
    serde_json::from_str(text.trim())
        .unwrap_or_else(|e| panic!("`{}`'s example response is not JSON: {e}", ex.method))
}
