//! The schema fragments several tools share, so one argument is described once.

use serde_json::{json, Map, Value};

use super::limits::ANNOTATION_BODY_CAP;
use crate::engine::Engine;

/// Render a Rust list of accepted string values as a JSON-Schema `enum` array.
///
/// Every closed value set in these schemas goes through here rather than being
/// retyped as a JSON literal. The schemas are the *only* thing an agent sees
/// before choosing an argument: a value the engine accepts but the schema omits
/// is an option the agent will never try, and a value the schema advertises but
/// the engine rejects is a call that always fails. Both used to be possible with
/// nothing going red, because the JSON enums were hand-copies of Rust lists that
/// nothing compared them against.
pub(super) fn enum_of(values: impl IntoIterator<Item = &'static str>) -> Value {
    Value::Array(values.into_iter().map(|v| json!(v)).collect())
}

/// The one sentence describing what a date field takes, for every date field.
///
/// `due`, `scheduled` and `wait` all resolve through `datetime::parse_when`
/// (D33), so three separate descriptions would be three chances to advertise
/// three different grammars for one parser — and the first version did exactly
/// that, claiming RFC3339 only, which is the narrowest of the spellings the tool
/// prints in its own parse error.
pub(super) const WHEN_GRAMMAR: &str = "Date grammar: \"tomorrow\", \"friday\", \"2026-07-20\", \
    \"in 3 days\", \"eom\", \"2026-07-20T17:00\" (a day and a bare clock are this machine's; an offset or Z is honoured).";

/// A date field's schema: what *this* field does, then the grammar every date
/// field shares.
///
/// The grammar stays in one place for D33's reason, and the effect clause is
/// per field for the opposite one. [`WHEN_GRAMMAR`] alone fits `due`,
/// `scheduled` and `wait` equally well, so three identical descriptions left an
/// agent no way to choose between them: an MCP client set `scheduled` to a
/// four-week review date meaning "check back then" and parked the work in
/// `backlog`, invisible to `@working` until that date, and found out only by
/// reading `status` back out of the response.
pub(super) fn when_schema(effect: &str) -> Value {
    json!({ "type": "string", "description": format!("{effect} {WHEN_GRAMMAR}") })
}

/// The `max_body_bytes` property, identical on `tasqx_get_task` and
/// `tasqx_brief_task` (D148).
///
/// One function for [`WHEN_GRAMMAR`]'s reason: the two tools take the same
/// argument with the same meaning and the same default, and two hand-copies of
/// that sentence are two chances to advertise two different rules for one
/// parameter — which is how `annotations_limit`'s description came to describe
/// a budget exemption the server had stopped honouring.
pub(super) fn max_body_bytes_schema() -> Value {
    json!({
        "type": "integer",
        "minimum": 0,
        // D148
        "description": format!(
            "Cap each annotation body at this many BYTES in the response; default \
             {ANNOTATION_BODY_CAP}. A longer body is cut on a character boundary and marked \
             with its real size and the call that reads it whole; the store is never \
             capped."
        )
    })
}

/// The optional `expected_rev` the lifecycle tools forward (#638). Unlike
/// `tasqx_modify_task`, nothing pins it when omitted: these verbs ran
/// unconditionally before it existed, and an agent's start must not start
/// failing because a note landed in between. Type only, no description: it
/// is the board's guard, not an agent's, and `tasqx_complete_task` sits at
/// D155's per-tool byte cap; the API page describes it (`PARAM_DOCS`).
pub(super) fn lifecycle_rev_schema() -> Value {
    json!({ "type": "integer" })
}

/// Schema fragment for a `ref` argument: a short_id or a full UUID.
///
/// One `type`, a string, because some function-calling hosts refuse a `type`
/// array (D292). Nothing is lost: the
/// engine reads `"609"` as short_id 609, and still takes a JSON number.
pub(super) fn ref_schema() -> Value {
    json!({
        "type": "string",
        "description": "Task short_id or full UUID, e.g. \"609\"."
    })
}

/// The `properties` of `tasqx_modify_task`'s `set`, one per field
/// `task.modify` accepts, rendered from the engine's own list (D30) so a
/// client is told every key rather than two examples (D292).
pub(super) fn modifiable_fields_schema() -> Value {
    let props: Map<String, Value> = Engine::MODIFIABLE_FIELDS
        .iter()
        .map(|f| {
            let ty = if *f == "budget_tokens" {
                "integer"
            } else {
                "string"
            };
            ((*f).to_string(), json!({ "type": ty }))
        })
        .collect();
    Value::Object(props)
}

/// Add the #12 correlation properties to a lifecycle tool's schema.
///
/// One function, not two hand-typed copies, because `tasqx_start_timer` and
/// `tasqx_complete_task` must describe the same three params identically
/// (D30). They are deliberately agent-visible: the schema-equality test
/// requires schema properties == PARAMS, and that is intended — an agent that
/// knows its own session id or transcript path SHOULD pass them, and `client`
/// is filled in server-side from the MCP handshake when omitted.
pub(super) fn with_correlation(mut schema: Value) -> Value {
    let props = schema["properties"]
        .as_object_mut()
        .expect("tool schemas declare properties");
    props.insert(
        "session_id".to_string(),
        json!({
            "type": "string",
            "description": "Your agent-session id, recorded on this task's event for \
                token attribution."
        }),
    );
    props.insert(
        "transcript_path".to_string(),
        json!({
            "type": "string",
            "description": "Absolute path to your session transcript, recorded on the \
                same event."
        }),
    );
    props.insert(
        "client".to_string(),
        json!({
            "type": "string",
            "description": "Calling tool as \"<name> <version>\". Filled in from the \
                MCP handshake when omitted."
        }),
    );
    schema
}
