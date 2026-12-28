//! The objects: one page per thing the JSON API hands back.
//!
//! # Nothing on these pages is retyped
//!
//! | What | Where it comes from |
//! |---|---|
//! | every field row | the `tasqx_core::response_docs` groups [`OBJECTS`] names, the same rows the API pages render |
//! | the example object | a slice of one method's example, captured, or typed with its reason |
//! | the operations | every method whose namespace is the object's, or whose response shape carries one of its groups or a group it is `linked` to ([`objects_of`]) |
//! | each operation's command and tool | the API pages' own `verbs_for` and `tool_for` |
//!
//! [`objects_of`] is also what an API page reads to link a method back to its
//! objects, so the two directions are one function and cannot disagree.
//!
//! # Which page owns a field
//!
//! A field belongs to the object it DESCRIBES, not to the object it is nested
//! in. `checks` sits on a task and is documented on Check; `depends_on`,
//! `blocks`, `blocked` and `unmet_blockers` on Dependency; `annotations` and
//! `annotations_removed` on Annotation; `tokens` on Measurement. A field is
//! identified by where it sits, a key at one path of one method's response, so
//! `id` on a task and `id` on a check are two fields on two pages. The keys
//! that page a list describe the response, not the thing, and are on no page.

use serde_json::Value;

use super::api_ref::{
    action_phrase, example, form_for, group_of, response_json, tool_for, verbs_for,
};
use super::pages::{Branch, Leaf};
use super::params::{field_head, field_list};
use super::parts::{code_link, describe, h2, note, opening, p, split_sentence};
use super::{grid, json};
use crate::html::esc;

mod objects;
mod rows;
mod task;
#[cfg(test)]
mod tests;

use objects::{Object, OBJECTS};
use rows::{field_rows, same_group, FieldRow};

/// Every object's page.
pub(super) fn branches() -> Vec<Branch> {
    let pages = OBJECTS
        .iter()
        .map(|o| Leaf {
            id: o.id.to_string(),
            label: o.name.to_string(),
            title: o.name.to_string(),
            body: body(o),
        })
        .collect();
    vec![Branch {
        heading: None,
        pages,
    }]
}

/// Every object with its first sentence, for the page they hang off.
pub(super) fn index() -> String {
    let rows: Vec<Vec<String>> = OBJECTS
        .iter()
        .map(|o| {
            let name = format!("<a href=\"#{}\">{}</a>", o.id, esc(o.name));
            vec![name, split_sentence(o.lead).0.to_string()]
        })
        .collect();
    grid::table(&["Object", "What it is"], &rows)
}

/// The objects a method acts on or answers with, in [`OBJECTS`] order: by
/// namespace, by a group the page owns, or by a group the page is only
/// `linked` to. `task.brief`'s memory hits link the Memory page without their
/// search rows becoming document fields.
pub(super) fn objects_of(method: &str) -> Vec<&'static Object> {
    let shape = tasqx_core::response_docs::result_shape(method);
    let carries = |o: &Object| {
        let mut groups = o.groups.iter().map(|(_, _, g)| g).chain(o.linked);
        groups.any(|g| shape.iter().any(|(_, sent)| same_group(sent, g)))
    };
    OBJECTS
        .iter()
        .filter(|o| o.namespaces.contains(&group_of(method)) || carries(o))
        .collect()
}

fn body(o: &Object) -> String {
    // The id the heading had when a page held several of these blocks.
    let anchor = format!("<span id=\"h-{}-fields\"></span>", o.id);
    let mut out = opening(o.lead);
    out.push_str(&h2(&format!("{}-fields", o.id), "Fields"));
    out.push_str(&anchor);
    out.push_str(&fields(o));
    out.push_str(&h2(&format!("{}-example", o.id), "Example"));
    out.push_str(&example_html(o));
    if o.id == "obj-task" {
        out.push_str(&task::lifecycle());
        out.push_str(&task::urgency());
    }
    out.push_str(&h2(&format!("{}-ops", o.id), "Operations"));
    out.push_str(&operations(o));
    out
}

fn fields(o: &Object) -> String {
    field_rows(o)
        .chunk_by(|a, b| a.caption == b.caption)
        .map(|rows| {
            let caption = match rows[0].caption {
                "" => String::new(),
                text => format!("<h3>{}</h3>", esc(text)),
            };
            let cells: Vec<(String, String)> = rows.iter().map(field_cells).collect();
            format!("{caption}{}", field_list(&cells))
        })
        .collect()
}

/// A labelled row is one contract of a field that differs by response; the
/// label names those responses and links them.
fn field_cells(r: &FieldRow) -> (String, String) {
    let links: Vec<String> = r
        .contexts
        .iter()
        .map(|m| code_link(&format!("api-{m}"), m))
        .collect();
    let label = if links.is_empty() {
        String::new()
    } else {
        format!(" In {}.", links.join(", "))
    };
    (
        field_head(&r.name, r.field),
        format!("{}{label}", describe(r.field.desc)),
    )
}

/// The object as a real response carries it, sliced out of the example on
/// `method`'s page.
fn example_value(o: &Object) -> Value {
    let (method, pointer, keys) = o.example;
    let whole = response_json(example(method));
    let mut v = whole["result"]
        .pointer(pointer)
        .cloned()
        .unwrap_or_else(|| panic!("`{method}`'s example has nothing at `result{pointer}`"));
    if let (Value::Object(map), false) = (&mut v, keys.is_empty()) {
        map.retain(|k, _| keys.contains(&k.as_str()));
    }
    v
}

fn example_html(o: &Object) -> String {
    let (method, pointer, _) = o.example;
    let at = match pointer {
        "" => String::new(),
        pointer => format!(", at <code>result{}</code>", esc(pointer)),
    };
    let from = p(&format!(
        "From {}{at}.",
        code_link(&format!("api-{method}"), method)
    ));
    let why = match example(method).why {
        "" => String::new(),
        why => note(&format!(
            "This answer is written by hand: {}",
            describe(why)
        )),
    };
    let json = json::out(&example_value(o));
    format!("{from}<div class=\"term\">{json}</div>{why}")
}

fn operations(o: &Object) -> String {
    let rows: Vec<Vec<String>> = tasqx_core::PARAMS
        .iter()
        .map(|(method, ..)| *method)
        .filter(|method| objects_of(method).iter().any(|x| x.id == o.id))
        .map(operation)
        .collect();
    let above = p(
        "Every method that acts on this object or answers with it, and the command and \
         the tool that reach it.",
    );
    format!(
        "{above}{}",
        grid::table(&["Method", "Command", "MCP tool"], &rows)
    )
}

fn operation(method: &str) -> Vec<String> {
    let verbs: Vec<String> = verbs_for(method)
        .iter()
        .map(|v| code_link(&format!("cli-{v}"), form_for(v, method).0))
        .collect();
    let tool = tool_for(method).map_or(String::new(), |(t, a)| {
        let link = code_link(&format!("mcp-{}", t.name), t.name);
        format!("{link}{}", action_phrase(t, a))
    });
    let or_none = |s: String| if s.is_empty() { "none".to_string() } else { s };
    vec![
        code_link(&format!("api-{method}"), method),
        or_none(verbs.join(", ")),
        or_none(tool),
    ]
}
