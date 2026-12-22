//! What the reference says about a parameter no MCP schema describes.

use std::sync::LazyLock;

mod knowledge;
mod memory_files;
mod store;
mod work;

/// `(method, param, type, default, description)`. An empty default means there
/// is none to state.
type ParamDoc = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Parameters no MCP schema describes, because no tool reaches their method.
///
/// Two kinds of gap, and nothing else. Some methods are deliberately off
/// the tool surface (`mcp::unexposed_methods`), so their parameters have no
/// agent-facing description to render; and a few properties that ARE in a
/// schema carry no `description` of their own. Every other parameter comes
/// from the schema an agent already reads, and a row added here for one of
/// those would be a second description of a key that has one, which
/// `the_fallback_table_covers_only_what_no_schema_does` refuses.
pub(super) static PARAM_DOCS: LazyLock<Vec<ParamDoc>> = LazyLock::new(|| {
    [
        work::WORK,
        store::STORE,
        knowledge::KNOWLEDGE,
        memory_files::MEMORY_FILES,
    ]
    .concat()
});
