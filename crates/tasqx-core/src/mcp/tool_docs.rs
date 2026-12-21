//! The tools as the documentation generator reads them (#647).

use serde_json::{json, Map, Value};

use super::roster;

/// One action of a roster tool, as the documentation generator reads it.
pub struct ActionDoc {
    /// The value that picks it: the `action` (or `object`) string, the flag's
    /// name, or "" for the default.
    pub action: &'static str,
    /// The earlier tool it runs, and still answers to.
    pub legacy: &'static str,
    /// The JSON API method it routes to.
    pub method: &'static str,
    /// Whether it needs write scope.
    pub write: bool,
    /// Whether it can destroy information the store already holds.
    pub destructive: bool,
    /// Whether repeating it leaves the store where one call left it.
    pub idempotent: bool,
    /// The earlier tool's own `inputSchema`, whose property descriptions
    /// name the method's params one for one.
    pub legacy_schema: &'static Value,
}

/// One tool as a documentation generator has to read it (#647): everything
/// `tools/list` publishes about it, plus the actions and methods it routes to.
///
/// A borrowed view of the private tables, rather than those types made
/// public, so widening one does not silently widen the other.
pub struct ToolDoc {
    /// The tool name a host calls.
    pub name: &'static str,
    /// The argument that picks the action, when there is more than one.
    pub selector: Option<&'static str>,
    /// Every action, in schema order.
    pub actions: Vec<ActionDoc>,
    /// Whether it needs write scope.
    pub write: bool,
    /// The MCP `destructiveHint`, derived from the actions.
    pub destructive: bool,
    /// The MCP `idempotentHint`, derived from the actions.
    pub idempotent: bool,
    /// Whether `--tools core` lists it.
    pub core: bool,
    /// The description the model reads before choosing the tool.
    pub description: &'static str,
    /// The `inputSchema`, exactly as `tools/list` serves it.
    pub schema: &'static Value,
    facade: &'static roster::Facade,
}

impl ToolDoc {
    /// The action of this tool that reaches `method`, when one does.
    pub fn action_for(&self, method: &str) -> Option<&ActionDoc> {
        self.actions.iter().find(|a| a.method == method)
    }

    /// The method param argument `arg` feeds on `action`: itself, the name
    /// the action renames it to, or `None` for an argument the router reads
    /// (the action selector, `claim`) or a group (`set`, `tokens`) whose keys
    /// are the params.
    pub fn feeds(&self, action: &str, arg: &str) -> Option<&'static str> {
        let route = self.facade.routes.iter().find(|r| r.action == action)?;
        let schema_key = self.selector == Some(arg);
        let extra = self.facade.extra.iter().any(|(n, _, _)| *n == arg);
        if schema_key || extra {
            return None;
        }
        for a in route.args {
            match a {
                roster::Arg::Rename(from, to) if *from == arg => return Some(to),
                roster::Arg::Check(from) if *from == arg => return Some("check_id"),
                roster::Arg::StableId(from, to, _) if *from == arg => return Some(to),
                roster::Arg::Group(from, _) if *from == arg => return None,
                _ => {}
            }
        }
        let spec = roster::legacy(route.tool);
        crate::dispatch::PARAMS
            .iter()
            .find(|(m, _, _)| *m == spec.method)
            .and_then(|(_, keys, _)| keys.iter().find(|k| **k == arg).copied())
    }

    /// Whether `arg` is a group object (`set`, `tokens`) whose keys are params.
    pub fn is_group(&self, arg: &str) -> bool {
        self.facade.routes.iter().any(|r| {
            r.args
                .iter()
                .any(|a| matches!(a, roster::Arg::Group(from, _) if *from == arg))
        })
    }

    /// The `arguments` of a call to `action`, from that action's method
    /// params: each one renamed or grouped as the router maps it back, and
    /// the selector added.
    pub fn call_args(&self, action: &str, params: &Value) -> Value {
        let mut out = Map::new();
        let Some(route) = self.facade.routes.iter().find(|r| r.action == action) else {
            return json!({});
        };
        match self.facade.select {
            roster::Select::Key { key, .. } => {
                out.insert(key.to_string(), json!(action));
            }
            roster::Select::Flag(key) if !action.is_empty() => {
                out.insert(key.to_string(), json!(true));
            }
            _ => {}
        }
        for (k, v) in params.as_object().into_iter().flatten() {
            let mut placed = false;
            for a in route.args {
                match a {
                    roster::Arg::Rename(from, to) if to == k => {
                        out.insert((*from).to_string(), v.clone());
                        placed = true;
                    }
                    roster::Arg::StableId(from, to, _) if to == k => {
                        out.insert((*from).to_string(), v.clone());
                        placed = true;
                    }
                    roster::Arg::Check(from) if k == "check_id" || k == "position" => {
                        let as_str = v
                            .as_i64()
                            .map_or_else(|| v.clone(), |n| json!(n.to_string()));
                        out.insert((*from).to_string(), as_str);
                        placed = true;
                    }
                    roster::Arg::Group(from, keys) if keys.contains(&k.as_str()) => {
                        let group = out.entry((*from).to_string()).or_insert_with(|| json!({}));
                        group[k] = v.clone();
                        placed = true;
                    }
                    roster::Arg::Fixed(to, _) if to == k => placed = true,
                    _ => {}
                }
                if placed {
                    break;
                }
            }
            if !placed {
                out.insert(k.clone(), v.clone());
            }
        }
        Value::Object(out)
    }
}

/// Every tool, in `tools/list` order, for the documentation generator.
///
/// Same reason [`tool_roster`](super::tool_roster) is public, and the same guard shape: the MCP
/// reference page is generated from this, so a tool cannot ship undocumented
/// and a documented tool cannot outlive the server's roster.
pub fn tool_docs() -> Vec<ToolDoc> {
    roster::FACADES
        .iter()
        .map(|f| ToolDoc {
            name: f.name,
            selector: match f.select {
                roster::Select::One => None,
                roster::Select::Key { key, .. } | roster::Select::Flag(key) => Some(key),
            },
            actions: f
                .routes
                .iter()
                .map(|r| {
                    let s = roster::legacy(r.tool);
                    ActionDoc {
                        action: r.action,
                        legacy: s.name,
                        method: s.method,
                        write: s.write,
                        destructive: s.destructive,
                        idempotent: s.idempotent,
                        legacy_schema: &s.schema,
                    }
                })
                .collect(),
            write: f.write(),
            destructive: f.destructive(),
            idempotent: f.idempotent(),
            core: f.core,
            description: f.description,
            schema: roster::schema_of(f),
            facade: f,
        })
        .collect()
}
