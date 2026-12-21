//! The tool table, and what `tools/list` publishes from it.

use serde_json::{json, Value};

use super::{roster, spec::ToolSpec, tools, Profile, Scope};

/// The full §7 tool surface. Each entry maps 1:1 onto a core dispatch method;
/// the tool `arguments` object is passed straight through as the method params
/// (argument names are identical to the core param names by design), except for
/// the arguments listed in [`TRANSPORT_ONLY_ARGS`], which this server reads and
/// consumes.
pub(super) fn tool_specs() -> &'static [ToolSpec] {
    &TOOL_SPECS
}

/// Built once per process. The table is a pure function of compile-time
/// constants — every runtime `format!` in it renders a `const` list — and it
/// was being rebuilt, nineteen `json!` schemas and their strings, on every
/// tools/call and tools/list, then linear-searched and dropped.
static TOOL_SPECS: [ToolSpec; 43] = [
    // ---- reads -------------------------------------------------------------
    tools::list_tasks(),
    tools::get_task(),
    tools::brief_task(),
    tools::next(),
    tools::summary(),
    tools::outcomes(),
    tools::list_projects(),
    tools::search_memory(),
    tools::list_memory(),
    tools::get_memory(),
    // ---- writes ------------------------------------------------------------
    tools::add_task(),
    tools::modify_task(),
    tools::complete_task(),
    tools::cancel_task(),
    tools::triage_task(),
    tools::reopen_task(),
    tools::start_timer(),
    tools::claim_task(),
    tools::release_task(),
    tools::stop_timer(),
    tools::adjust_tracked(),
    tools::tag_task(),
    tools::untag_task(),
    tools::add_check(),
    tools::set_check(),
    tools::remove_check(),
    tools::annotate_task(),
    tools::add_tokens(),
    tools::remove_annotation(),
    tools::update_annotation(),
    tools::move_annotation(),
    tools::add_dependency(),
    tools::remove_dependency(),
    tools::add_memory(),
    tools::update_memory(),
    tools::remove_memory(),
    // ---- D241: quick-capture notes -----------------------------------------
    tools::add_note(),
    tools::list_notes(),
    tools::get_note(),
    tools::update_note(),
    tools::remove_note(),
    tools::promote_note(),
    // ---- projects ----------------------------------------------------------
    tools::create_project(),
];

/// The tool roster as `(name, is_write)` pairs, in `tools/list` order.
///
/// Public for the doc-drift guards, not for callers: the HTML guide and the
/// wiki's AI Agents page both restate this roster, and each binds itself to
/// this list — a tool added to the roster without reaching those surfaces
/// (or a tool they name that no longer exists) fails their tests instead of
/// shipping as a quiet disagreement between the server and its documentation.
pub fn tool_roster() -> Vec<(&'static str, bool)> {
    roster::FACADES
        .iter()
        .map(|f| (f.name, f.write()))
        .collect()
}

/// The 43 earlier tool names (D291): callable for one release, listed only
/// under `--legacy-tools`.
pub fn legacy_tool_names() -> Vec<&'static str> {
    tool_specs().iter().map(|s| s.name).collect()
}

/// One `tools/list` entry.
fn tool_entry(
    name: &str,
    description: &str,
    schema: &Value,
    (write, destructive, idempotent): (bool, bool, bool),
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": {
            "title": name,
            "readOnlyHint": !write,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": false
        }
    })
}

/// Serialize the tool registry into the `tools/list` array shape, including
/// read/write behavior hints so the host can apply its confirmation policy.
///
/// Scope-filtered: a read-only session advertises only the read tools, so a
/// read-only agent is never shown a write tool it would always be refused.
///
/// The roster as this session lists it: the scope drops the writes, the
/// profile narrows to the core tools, and `legacy` adds the earlier names
/// the roster does not keep, each marked deprecated (D291).
pub(super) fn tools_list(scope: Scope, profile: Profile, legacy: bool) -> Vec<Value> {
    let mut out: Vec<Value> = roster::FACADES
        .iter()
        .filter(|f| !f.write() || scope.allows_write())
        .filter(|f| profile == Profile::Full || f.core)
        .map(|f| {
            let schema = match (legacy, tool_specs().iter().find(|s| s.name == f.name)) {
                (true, Some(earlier)) => &with_earlier_keys(roster::schema_of(f), &earlier.schema),
                _ => roster::schema_of(f),
            };
            tool_entry(
                f.name,
                f.description,
                schema,
                (f.write(), f.destructive(), f.idempotent()),
            )
        })
        .collect();
    if legacy {
        for s in tool_specs()
            .iter()
            .filter(|s| !s.write || scope.allows_write())
            .filter(|s| roster::find(s.name).is_none())
        {
            let description = match roster::replacement(s.name) {
                Some((tool, how)) => format!("Deprecated: use `{tool}`{how}. {}", s.description),
                None => s.description.to_string(),
            };
            out.push(tool_entry(
                s.name,
                &description,
                &s.schema,
                (s.write, s.destructive, s.idempotent),
            ));
        }
    }
    out
}

/// D291: a roster tool that kept an earlier tool's name, listed under
/// `--legacy-tools` with the earlier keys it no longer lists at the top level
/// (`add_task`'s `estimate`, `complete_task`'s token counts). The calls were
/// always understood; a client written against the earlier listing now sees
/// them advertised again.
fn with_earlier_keys(schema: &Value, earlier: &Value) -> Value {
    let mut merged = schema.clone();
    if let (Some(props), Some(old)) = (
        merged["properties"].as_object_mut(),
        earlier["properties"].as_object(),
    ) {
        for (key, prop) in old {
            props.entry(key.clone()).or_insert_with(|| prop.clone());
        }
    }
    merged
}
