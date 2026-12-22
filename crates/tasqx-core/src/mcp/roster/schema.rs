//! The `inputSchema` of each roster tool, merged from the schemas of the
//! earlier tools it routes to.

use std::sync::LazyLock;

use serde_json::{json, Map, Value};

use super::{legacy, Arg, Facade, Route, Select, FACADES};

/// Shorter descriptions every roster tool uses for these shared properties,
/// unless its own `props` says otherwise. The contract is the same; the
/// reasoning lives under the D-number (D155), which only the comment names (D367).
const COMMON: &[(&str, &str)] = &[
    ("session_id", "Your session id, for token attribution."),
    (
        "transcript_path",
        "Absolute path to your session transcript, likewise.",
    ),
    // D151
    (
        "include_json",
        "Also send the JSON block. Default false: read the view.",
    ),
    // D164
    (
        "view",
        "\"card\": a box card for a person. Default \"markdown\".",
    ),
    // D154
    (
        "include_rank",
        "Add each hit's `rank` (LOWER is better) and `score`.",
    ),
    // D250
    (
        "include_unscoped",
        "Widen `project` to docs with no project.",
    ),
    // D236
    ("actor", "Actor ID. Defaults to this connection."),
    // D236
    ("force_claim", "Override another holder's claim."),
    // D148
    (
        "max_body_bytes",
        "Cap each body, default 16384; the store is never cut.",
    ),
    (
        "annotations_limit",
        "Newest annotations, default 20, cut to the budget `include_json` also spends.",
    ),
    (
        "annotations_offset",
        "Skip from the newest; pass `annotations_next_offset`.",
    ),
];

impl Facade {
    /// The `inputSchema`: the union of the actions' properties, renamed as
    /// the args map them, each one used by only some actions saying which.
    fn build_schema(&self) -> Value {
        let mut props: Map<String, Value> = Map::new();
        let mut used: Vec<(String, Vec<&'static str>)> = Vec::new();
        let mut required_by_all: Option<Vec<String>> = None;
        if let Select::Key { key, default } = self.select {
            let desc = match default {
                Some(d) => format!("What to do; default {d}."),
                None => "What to do.".to_string(),
            };
            props.insert(
                key.to_string(),
                json!({
                    "type": "string",
                    "enum": self.routes.iter().map(|r| r.action).collect::<Vec<_>>(),
                    "description": desc,
                }),
            );
        }
        for route in self.routes {
            let spec = legacy(route.tool);
            let schema = &*spec.schema;
            let mut mine: Vec<String> = Vec::new();
            let empty = Map::new();
            let legacy_props = schema["properties"].as_object().unwrap_or(&empty);
            for (name, prop) in legacy_props {
                let Some((as_name, as_prop)) = Self::listed_as(route, name, prop) else {
                    continue;
                };
                match props.get_mut(&as_name) {
                    Some(existing) => merge_prop(existing, &as_prop),
                    None => {
                        props.insert(as_name.clone(), as_prop);
                    }
                }
                if !mine.contains(&as_name) {
                    mine.push(as_name.clone());
                }
                match used.iter_mut().find(|(n, _)| *n == as_name) {
                    Some((_, acts)) => acts.push(route.action),
                    None => used.push((as_name, vec![route.action])),
                }
            }
            let req: Vec<String> = schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|r| Self::listed_as(route, r, &json!({})).map(|(n, _)| n))
                .collect();
            required_by_all = Some(match required_by_all {
                None => req,
                Some(prev) => prev.into_iter().filter(|r| req.contains(r)).collect(),
            });
        }
        for (name, ty, desc) in self.extra {
            let mut prop = json!({ "type": ty, "description": desc });
            if *ty == "array" {
                prop["items"] = json!({ "type": "string" });
            }
            props.insert((*name).to_string(), prop);
        }
        for (name, desc) in COMMON.iter().chain(self.props) {
            if let Some(p) = props.get_mut(*name) {
                p["description"] = json!(desc);
            }
        }
        // Say which actions use a property only some of them take.
        if matches!(self.select, Select::Key { .. }) && self.routes.len() > 1 {
            for (name, acts) in &used {
                if acts.len() < self.routes.len() {
                    let mut acts = acts.clone();
                    acts.dedup();
                    if let Some(p) = props.get_mut(name) {
                        let d = p["description"].as_str().unwrap_or("").trim_end();
                        let joined = acts.join(", ");
                        p["description"] = json!(if d.is_empty() {
                            format!("({joined})")
                        } else {
                            format!("{d} ({joined})")
                        });
                    }
                }
            }
        }
        let mut required: Vec<String> = Vec::new();
        if let Select::Key { key, default: None } = self.select {
            required.push(key.to_string());
        }
        required.extend(required_by_all.unwrap_or_default());
        json!({ "type": "object", "properties": props, "required": required })
    }

    /// The name and schema the earlier property `name` is listed under on
    /// this route, or `None` when the route does not list it.
    fn listed_as(route: &Route, name: &str, prop: &Value) -> Option<(String, Value)> {
        for arg in route.args {
            match arg {
                Arg::Rename(from, to) if *to == name => {
                    return Some(((*from).to_string(), prop.clone()))
                }
                Arg::Check(from) if name == "check_id" => {
                    return Some((
                        (*from).to_string(),
                        json!({ "type": "string", "description": "The check id or 1-based position." }),
                    ))
                }
                Arg::Check(_) if name == "position" => return None,
                Arg::StableId(from, to, _) if *to == name => {
                    return Some((
                        (*from).to_string(),
                        json!({ "type": "string", "description": "The stable id from `tasqx_get_task`; a position is refused." }),
                    ))
                }
                Arg::StableId(_, _, refused) if refused.contains(&name) => return None,
                Arg::Group(from, keys) if keys.contains(&name) => {
                    let mut p = prop.clone();
                    if let Some(o) = p.as_object_mut() {
                        o.remove("description");
                    }
                    return Some((
                        (*from).to_string(),
                        json!({
                            "type": "object",
                            "description": "",
                            "properties": { name: p },
                        }),
                    ));
                }
                Arg::Fixed(to, _) if *to == name => return None,
                Arg::Unlisted(keys) if keys.contains(&name) => return None,
                _ => {}
            }
        }
        Some((name.to_string(), prop.clone()))
    }
}

/// Merge a second action's schema for one property into the first's: the
/// union of `enum` lists, and of a grouped object's `properties`.
fn merge_prop(existing: &mut Value, other: &Value) {
    if let (Some(a), Some(b)) = (
        existing
            .get_mut("properties")
            .and_then(Value::as_object_mut),
        other.get("properties").and_then(Value::as_object),
    ) {
        for (k, v) in b {
            a.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    union_enum(existing, other);
    if let (Some(a), Some(b)) = (existing.get_mut("items"), other.get("items")) {
        union_enum(a, b);
    }
}

fn union_enum(a: &mut Value, b: &Value) {
    if let (Some(Value::Array(x)), Some(Value::Array(y))) = (a.get_mut("enum"), b.get("enum")) {
        for v in y {
            if !x.contains(v) {
                x.push(v.clone());
            }
        }
    }
}

/// Built once, in [`FACADES`] order.
pub(in crate::mcp) static SCHEMAS: LazyLock<Vec<Value>> =
    LazyLock::new(|| FACADES.iter().map(Facade::build_schema).collect());

pub(in crate::mcp) fn schema_of(f: &Facade) -> &'static Value {
    let i = FACADES
        .iter()
        .position(|x| x.name == f.name)
        .expect("a roster facade");
    &SCHEMAS[i]
}
