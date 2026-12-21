//! A call to a roster tool, rewritten into the earlier tool's: which action it
//! picks, and where each argument goes.

use serde_json::{json, Map, Value};

use super::{schema_of, Arg, Facade, Route, Select};

/// What [`Facade::resolve`] hands back: the route, the earlier tool's
/// arguments, and the fields whose `null` was read as padding where a `null`
/// can mean "clear" ([`Facade::drop_unsent`]).
pub(in crate::mcp) type Resolved = (&'static Route, Map<String, Value>, Vec<String>);

/// The `set` fields `clear` can name: every modifiable field that has an
/// unset state. A title is never cleared (D13), and a status is moved, not
/// cleared.
pub(in crate::mcp) const CLEARABLE: &[&str] = &[
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "budget_tokens",
    "tracked",
];

/// The shortest string [`Arg::StableId`] takes: the annotation prefix floor.
const MIN_STABLE_ID: usize = 8;

impl Facade {
    /// Pick the action for `args` and rewrite them into the earlier tool's.
    pub(in crate::mcp) fn resolve(&self, mut args: Map<String, Value>) -> Result<Resolved, String> {
        let wanted: String = match self.select {
            Select::One => String::new(),
            Select::Flag(key) => match args.remove(key) {
                None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
                Some(Value::Bool(true)) => key.to_string(),
                Some(other) => {
                    return Err(format!("`{key}` is a boolean, got {other}"));
                }
            },
            Select::Key { key, default } => match args.remove(key) {
                Some(Value::String(s)) => s,
                None | Some(Value::Null) => match default {
                    Some(d) => d.to_string(),
                    None => {
                        return Err(format!(
                            "`{}` needs `{key}`: one of {}",
                            self.name,
                            self.action_names()
                        ))
                    }
                },
                Some(other) => return Err(format!("`{key}` is a string, got {other}")),
            },
        };
        let route = self
            .routes
            .iter()
            .find(|r| r.action == wanted)
            .ok_or_else(|| {
                format!(
                    "`{}` has no {} `{wanted}`; it takes one of {}",
                    self.name,
                    self.select_key().unwrap_or("action"),
                    self.action_names()
                )
            })?;
        let padding = self.drop_unsent(route, &mut args);
        for arg in route.args {
            Self::map_arg(arg, &mut args)?;
        }
        Ok((route, args, padding))
    }

    /// Drop each listed property sent as `null`. The schemas are not OpenAI
    /// strict ones; a host that converts them (every key required, optional
    /// ones nullable) sends `null` for each key a call does not use, and that
    /// is what is read here (D325). An unlisted key stays, so a misspelling is
    /// still refused.
    ///
    /// A `null` that clears is kept in one place: the object [`Arg::Clear`]
    /// writes into, unless it names every property the schema lists. The nulls
    /// dropped from such an object are returned, because its caller may have
    /// meant them as clears and the answer has to say they were not.
    fn drop_unsent(&self, route: &Route, args: &mut Map<String, Value>) -> Vec<String> {
        let props = &schema_of(self)["properties"];
        let nulls_clear_in = |key: &str| {
            route
                .args
                .iter()
                .any(|a| matches!(a, Arg::Clear(_, into) if *into == key))
        };
        let mut padding = Vec::new();
        args.retain(|k, v| !v.is_null() || props.get(k).is_none());
        for (key, value) in args.iter_mut() {
            let inner_props = &props[key.as_str()]["properties"];
            let Some(inner) = value.as_object_mut().filter(|_| inner_props.is_object()) else {
                continue;
            };
            let clearing = nulls_clear_in(key);
            if clearing && !names_every(inner_props, inner) {
                continue;
            }
            inner.retain(|k, v| {
                let drop = v.is_null() && inner_props.get(k).is_some();
                if drop && clearing {
                    padding.push(k.clone());
                }
                !drop
            });
        }
        padding
    }

    fn map_arg(arg: &Arg, args: &mut Map<String, Value>) -> Result<(), String> {
        match arg {
            Arg::Rename(from, to) => {
                if let Some(v) = args.remove(*from) {
                    args.insert((*to).to_string(), v);
                }
            }
            Arg::Check(from) => match args.remove(*from) {
                Some(Value::Number(n)) => {
                    args.insert("position".to_string(), Value::Number(n));
                }
                Some(Value::String(s))
                    if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) =>
                {
                    let n: i64 = s
                        .parse()
                        .map_err(|_| format!("`{from}` position {s} is out of range"))?;
                    args.insert("position".to_string(), json!(n));
                }
                Some(v) => {
                    args.insert("check_id".to_string(), v);
                }
                None => {}
            },
            Arg::Group(from, keys) => match args.remove(*from) {
                Some(Value::Object(inner)) => {
                    for (k, v) in inner {
                        if !keys.contains(&k.as_str()) {
                            return Err(format!("`{from}` takes {}, not `{k}`", keys.join(", ")));
                        }
                        args.insert(k, v);
                    }
                }
                None | Some(Value::Null) => {}
                Some(other) => return Err(format!("`{from}` is an object, got {other}")),
            },
            Arg::Fixed(to, value) => {
                args.insert((*to).to_string(), json!(value));
            }
            Arg::StableId(from, to, refused) => {
                if let Some(k) = refused.iter().find(|k| args.contains_key(**k)) {
                    return Err(format!(
                        "`{k}` is not taken here: pass `{from}`, the stable id from tasqx_get_task"
                    ));
                }
                match args.remove(*from) {
                    Some(Value::String(s))
                        if s.len() >= MIN_STABLE_ID && !s.bytes().all(|c| c.is_ascii_digit()) =>
                    {
                        args.insert((*to).to_string(), Value::String(s));
                    }
                    Some(other) => {
                        return Err(format!(
                            "`{from}` must be the stable id from tasqx_get_task, not a position \
                             ({other}): a position shifts once a row is removed, so a retry would \
                             remove a different one"
                        ))
                    }
                    None => {}
                }
            }
            Arg::Clear(from, into) => match args.remove(*from) {
                Some(Value::Array(names)) => {
                    let target = args.entry((*into).to_string()).or_insert_with(|| json!({}));
                    let Some(fields) = target.as_object_mut() else {
                        return Err(format!("`{into}` is an object"));
                    };
                    for name in names {
                        let Some(name) = name.as_str().filter(|n| CLEARABLE.contains(n)) else {
                            return Err(format!(
                                "`{from}` names fields to clear: {}, not {name}",
                                CLEARABLE.join(", ")
                            ));
                        };
                        if fields.contains_key(name) {
                            return Err(format!(
                                "`{name}` is in both `{into}` and `{from}`; send it in one"
                            ));
                        }
                        fields.insert(name.to_string(), Value::Null);
                    }
                }
                None | Some(Value::Null) => {}
                Some(other) => return Err(format!("`{from}` is an array of names, got {other}")),
            },
            Arg::EmptyClears(key) => {
                if args.get(*key) == Some(&json!("")) {
                    args.insert((*key).to_string(), Value::Null);
                }
            }
            Arg::Unlisted(_) => {}
        }
        Ok(())
    }
}

/// Whether `args` holds every key of the schema `properties`.
fn names_every(properties: &Value, args: &Map<String, Value>) -> bool {
    properties
        .as_object()
        .is_some_and(|p| p.keys().all(|k| args.contains_key(k)))
}
