//! `tools/call`: which tool and action a call names, the scope fence, and the
//! path every call runs: prepare, dispatch, present.

use serde_json::{json, Map, Value};

use super::{
    answer::tool_error, listing::tool_specs, prepare::PreparedCall, roster, spec::ToolSpec,
    McpServer,
};
use crate::dispatch::dispatch;

impl McpServer<'_> {
    /// Execute a `tools/call`. A call that names no tool, or a tool this server
    /// does not have, is a protocol error: `Err` carries the `-32602` message
    /// (D309, the spec's own example). Everything else is a CallToolResult:
    /// bad arguments, scope denials, and core `ApiError`s all surface as
    /// `isError: true` text results the model can read and recover from.
    pub(super) fn tools_call(&self, params: &Value) -> Result<Value, String> {
        let name = match params.get("name").and_then(Value::as_str) {
            Some(n) => n,
            None => return Err("Invalid params: tools/call is missing the tool `name`".into()),
        };
        // The CallToolRequest schema takes `arguments` as an object or not at
        // all, for roster and legacy names alike; an explicit `null` is
        // neither.
        if !matches!(params.get("arguments"), None | Some(Value::Object(_))) {
            return Err("Invalid params: tools/call `arguments` must be an object".into());
        }

        // D291: a roster tool picks its action and rewrites the arguments
        // into the earlier tool's, then runs exactly that tool's path below.
        if let Some(facade) = roster::find(name) {
            let args = match params.get("arguments") {
                Some(Value::Object(m)) => m.clone(),
                _ => Map::new(),
            };
            let (route, args, padding) = match facade.resolve(args) {
                Ok(resolved) => resolved,
                Err(msg) => return Ok(tool_error("bad_request", msg)),
            };
            let spec = roster::legacy(route.tool);
            if let Some(refusal) = self.scope_refusal(name, route.action, spec) {
                return Ok(refusal);
            }
            let answer = self.call_spec(spec, &json!({ "arguments": args }), padding);
            return Ok(in_roster_terms(route, answer));
        }

        let specs = tool_specs();
        let spec = match specs.iter().find(|s| s.name == name) {
            Some(s) => s,
            None => return Err(format!("Unknown tool: {name}")),
        };
        if let Some(refusal) = self.scope_refusal(name, "", spec) {
            return Ok(refusal);
        }
        Ok(self.call_spec(spec, params, Vec::new()))
    }

    /// Scope fence: a write under a read-only scope is refused before the
    /// engine is ever touched (no mutation happens), per action (D291).
    fn scope_refusal(&self, name: &str, action: &str, spec: &ToolSpec) -> Option<Value> {
        if !spec.write || self.scope.allows_write() {
            return None;
        }
        let what = if action.is_empty() {
            format!("tool `{name}`")
        } else {
            format!("tool `{name}` action `{action}`")
        };
        Some(tool_error(
            "bad_request",
            format!(
                "{what} requires write scope, but this MCP server is running \
                 read-only. This cannot be changed from a tool call: the operator must \
                 relaunch the server as `tasqx mcp serve --scope write`."
            ),
        ))
    }

    /// Run one earlier tool's path: its argument rewrites, the dispatch of
    /// its method, and its presentation. `padding` names the `null`s a roster
    /// `set` sent beside every other field (D325).
    fn call_spec(&self, spec: &ToolSpec, params: &Value, padding: Vec<String>) -> Value {
        // A refusal here is a refusal BEFORE dispatch: an argument this
        // transport owns and cannot read is not a question the engine can be
        // asked, and answering it anyway would mean running the call to hand
        // back a response in a shape the caller did not ask for.
        let prepared = match self.prepare_args(spec, params) {
            Ok(prepared) => PreparedCall {
                padding,
                ..prepared
            },
            Err(refusal) => return refusal,
        };

        let caller = self.caller(&prepared.args);
        let outcome = crate::storage::as_actor(Some(caller), || {
            dispatch(self.engine, spec.method, &prepared.args)
        });
        self.present(spec, &prepared, outcome)
    }
}

/// The engine's check refusals name the earlier keys (`check_id`,
/// `position`); through a roster action they name the key that action takes
/// instead, since it refuses the earlier ones (D291).
fn in_roster_terms(route: &roster::Route, mut result: Value) -> Value {
    const EARLIER: &str = "name one by `check_id` or by `position`";
    const NEITHER: &str = "name the check by exactly one of `check_id` or `position` (1-based, \
                           in the order task.get lists them)";
    let ours = route.args.iter().find_map(|a| match a {
        roster::Arg::StableId(from, "check_id", _) => Some((
            from,
            format!("name one by its `{from}`"),
            format!("name the check by its `{from}`, as `tasqx_get_task` lists it"),
        )),
        roster::Arg::Check(from) => Some((
            from,
            format!("name one by `{from}`"),
            format!(
                "name the check in `{from}`: its id, or its 1-based position in the order \
                 `tasqx_get_task` lists them"
            ),
        )),
        _ => None,
    });
    let Some((key, listed, neither)) = ours else {
        return result;
    };
    // Only a refused argument is reworded key by key: a `not_found` quotes the
    // task's own check bodies, which are not this server's words to change.
    let bad_argument =
        result.pointer("/structuredContent/error/code") == Some(&json!("bad_request"));
    let key = format!("`{key}`");
    let swap = |v: &mut Value| {
        let Some(text) = v.as_str() else { return };
        let mut text = text.replace(EARLIER, &listed);
        if bad_argument {
            text = text
                .replace(NEITHER, &neither)
                .replace("`check_id`", &key)
                .replace("`position`", &key)
                .replace("as task.get lists", "as `tasqx_get_task` lists");
        }
        *v = json!(text);
    };
    for block in result["content"].as_array_mut().into_iter().flatten() {
        swap(&mut block["text"]);
    }
    if let Some(msg) = result.pointer_mut("/structuredContent/error/message") {
        swap(msg);
    }
    result
}
