//! JSON as the reference pages show it: indented, one colour per kind of token.
//!
//! Written out rather than pulled in, because a highlighter is a dependency for
//! four kinds of token. Every string goes through [`esc`], so nothing a value
//! carries can become markup.

use serde_json::Value;

use crate::html::esc;

#[cfg(test)]
mod tests;

/// An answer under a command.
pub(super) fn out(v: &Value) -> String {
    format!(
        "<pre class=\"out json line\"><code>{}</code></pre>",
        html(v, 0)
    )
}

/// A string key or value as a JSON token, quotes included, made safe for HTML.
///
/// serde_json does the JSON escaping, so every control character becomes an
/// escape sequence before [`esc`] runs: `esc` drops raw control bytes, and a
/// hand-rolled escaper that missed one showed a value the API never sent.
fn string(s: &str) -> String {
    esc(&serde_json::to_string(s).expect("a str always serializes"))
}

pub(super) fn html(v: &Value, depth: usize) -> String {
    match v {
        Value::Null => "<span class=\"j-b\">null</span>".to_string(),
        Value::Bool(b) => format!("<span class=\"j-b\">{b}</span>"),
        Value::Number(n) => format!("<span class=\"j-n\">{n}</span>"),
        Value::String(s) => format!("<span class=\"j-s\">{}</span>", string(s)),
        Value::Array(items) => {
            let rows = items.iter().map(|i| html(i, depth + 1)).collect();
            nested(["[", "]"], rows, depth)
        }
        Value::Object(map) => {
            let row = |(k, v): (&String, &Value)| {
                format!(
                    "<span class=\"j-k\">{}</span>: {}",
                    string(k),
                    html(v, depth + 1)
                )
            };
            nested(["{", "}"], map.iter().map(row).collect(), depth)
        }
    }
}

/// The rows of an array or an object, each on a line of its own.
fn nested([open, close]: [&str; 2], rows: Vec<String>, depth: usize) -> String {
    if rows.is_empty() {
        return format!("{open}{close}");
    }
    let pad = "  ".repeat(depth + 1);
    let end = "  ".repeat(depth);
    format!(
        "{open}\n{pad}{}\n{end}{close}",
        rows.join(&format!(",\n{pad}"))
    )
}
