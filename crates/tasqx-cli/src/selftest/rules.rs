//! Reads a tool list by one client's rules. This is not a JSON Schema
//! validator: apart from the form MCP gives a tool, it looks at which keywords
//! are used and not at their values.

use serde_json::{Map, Value};

use super::clients::{Client, Effect, Place, Source};

/// One thing a client does with one spot in one tool.
pub(super) struct Finding {
    pub tool: String,
    /// Dotted from the root of `inputSchema`, empty at the root itself.
    pub path: String,
    pub keyword: String,
    /// `None`: no source says.
    pub effect: Option<Effect>,
    pub note: String,
    pub source: Option<&'static Source>,
}

pub(super) fn read(client: &Client, tools: &[Value]) -> Vec<Finding> {
    let mut found = Vec::new();
    for (n, tool) in tools.iter().enumerate() {
        let name = tool["name"].as_str().filter(|name| !name.is_empty());
        let mut reading = Reading {
            client,
            tool: name.map_or_else(|| format!("tool {} of the list", n + 1), str::to_string),
            found: &mut found,
        };
        if name.is_none() {
            reading.malformed("", "name", "it has none");
        }
        match tool.get("inputSchema") {
            Some(schema) => reading.input(schema),
            None => reading.malformed("", "inputSchema", "it has none"),
        }
        if let Some(schema) = tool.get("outputSchema") {
            reading.form(schema, "outputSchema");
        }
    }
    found
}

/// One tool, read by one client's rules.
struct Reading<'r> {
    client: &'r Client,
    tool: String,
    found: &'r mut Vec<Finding>,
}

impl Reading<'_> {
    /// It breaks the form MCP gives a tool, so the client cannot use it.
    fn malformed(&mut self, path: &str, keyword: &str, wrong: &str) {
        let form = &self.client.form;
        self.rejects(
            path,
            keyword,
            format!("{wrong}, so {}", form.note),
            form.source,
        );
    }

    fn rejects(&mut self, path: &str, keyword: &str, note: String, source: &'static Source) {
        self.found.push(Finding {
            tool: self.tool.clone(),
            path: path.to_string(),
            keyword: keyword.to_string(),
            effect: Some(Effect::Rejects),
            note,
            source: Some(source),
        });
    }

    fn input(&mut self, schema: &Value) {
        self.form(schema, "");
        if let Some(source) = self.client.property_names {
            for (name, _) in entries(schema).filter(|(name, _)| !plain(name)) {
                self.rejects(name, "properties", BAD_NAME.to_string(), source);
            }
        }
        each_schema(schema, "", &mut |path, node| {
            for (key, value) in node {
                self.keyword(path, node, keyword_name(key, value));
            }
        });
    }

    /// What both of a tool's schemas have to be.
    fn form(&mut self, schema: &Value, path: &str) {
        if schema["type"] != "object" {
            self.malformed(path, "type", "the root is not \"object\"");
        }
        if schema.get("properties").is_some_and(|p| !p.is_object()) {
            self.malformed(path, "properties", "it is not an object");
        }
        if schema.get("required").is_some_and(|r| !strings(r)) {
            self.malformed(path, "required", "it is not a list of names");
        }
        for (name, sub) in entries(schema) {
            if sub.is_boolean() {
                self.boolean(join(path, name));
            } else if !sub.is_object() {
                self.malformed(&join(path, name), "properties", "it is not a schema");
            }
        }
        each_schema(schema, path, &mut |at, node| {
            if node.get("$ref").is_some_and(|r| dangles(schema, r)) {
                self.malformed(at, "$ref", "its target is not in the schema");
            }
        });
    }

    /// A property whose schema is `true` or `false`: valid JSON Schema, and
    /// clients differ on it.
    fn boolean(&mut self, path: String) {
        let rule = &self.client.boolean_property;
        self.found.push(Finding {
            tool: self.tool.clone(),
            path,
            keyword: "true or false".to_string(),
            effect: rule.effect,
            note: rule.note.to_string(),
            source: rule.source,
        });
    }

    /// The first of the client's rules that covers `keyword` in `node`.
    fn keyword(&mut self, path: &str, node: &Map<String, Value>, keyword: &str) {
        let object =
            node.get("type").is_some_and(|t| t == "object") && node.contains_key("properties");
        let rule = self.client.keywords.iter().find(|r| {
            (r.keywords.is_empty() || r.keywords.contains(&keyword))
                && match r.place {
                    Place::Anywhere => true,
                    Place::Root => path.is_empty(),
                    Place::ObjectWithProperties => object,
                }
        });
        self.found.push(Finding {
            tool: self.tool.clone(),
            path: path.to_string(),
            keyword: keyword.to_string(),
            effect: rule.map(|r| r.effect),
            note: rule
                .map_or("not covered by any source", |r| r.note)
                .to_string(),
            source: rule.map(|r| r.source),
        });
    }
}

const BAD_NAME: &str = "a name past 64 characters or outside A-Z a-z 0-9 _ . -, \
                        so the client leaves the tool out";

fn plain(name: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    (1..=64).contains(&name.len()) && name.bytes().all(allowed)
}

/// `type` with a list is its own keyword: some clients take a name only, and
/// some take a list only to say "or null".
fn keyword_name<'k>(key: &'k str, value: &Value) -> &'k str {
    match (key, value.as_array().map(Vec::as_slice)) {
        ("type", Some([Value::String(a), Value::String(b)])) if a == "null" || b == "null" => {
            "type (list with null)"
        }
        ("type", Some(_)) => "type (list)",
        _ => key,
    }
}

/// Visit `schema` and the schemas inside it, with the dotted path to each.
fn each_schema(schema: &Value, path: &str, visit: &mut dyn FnMut(&str, &Map<String, Value>)) {
    let Some(node) = schema.as_object() else {
        return;
    };
    visit(path, node);
    for (key, value) in node {
        match (key.as_str(), value) {
            ("properties" | "$defs" | "definitions", Value::Object(named)) => {
                for (name, sub) in named {
                    each_schema(sub, &join(path, name), visit);
                }
            }
            ("items" | "additionalProperties" | "not", _) => {
                each_schema(value, &join(path, key), visit);
            }
            ("anyOf" | "oneOf" | "allOf" | "prefixItems", Value::Array(all)) => {
                for (i, sub) in all.iter().enumerate() {
                    each_schema(sub, &join(path, &format!("{key}[{i}]")), visit);
                }
            }
            _ => {}
        }
    }
}

/// Whether a `$ref` names a place in `root` that is not there. Only `#` and
/// `#/...` without percent escapes are followed; any other is not judged.
fn dangles(root: &Value, reference: &Value) -> bool {
    let pointer = reference.as_str().and_then(|r| r.strip_prefix('#'));
    pointer.is_some_and(|p| {
        let followed = (p.is_empty() || p.starts_with('/')) && !p.contains('%');
        followed && root.pointer(p).is_none()
    })
}

fn entries(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    schema["properties"].as_object().into_iter().flatten()
}

fn strings(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|names| names.iter().all(Value::is_string))
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{path}.{name}")
    }
}
