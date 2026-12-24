//! What the terminal says about a self-reported token count and its correction
//! (D375): the echo of `tasqx tokens add`, the `history` row and the undo.

use serde_json::Value;

use crate::render::san;
use crate::render::token_figures;

/// The figures of `counts` added up, as one count reads.
fn figures<'a>(counts: impl IntoIterator<Item = &'a Value>) -> String {
    let counts: Vec<&Value> = counts.into_iter().collect();
    token_figures(|k| counts.iter().filter_map(|m| m[k].as_u64()).sum())
}

/// The figures of a list of counts: what a correction replaced, or an undo put
/// back.
pub(crate) fn figures_of(counts: &Value) -> String {
    figures(counts.as_array().into_iter().flatten())
}

/// `tasqx tokens add` (D167): what was recorded, on which task, graded how, and
/// for a correction what it replaced.
pub fn token_added(result: &Value) -> String {
    let m = &result["measurement"];
    let replaced = &result["replaced"];
    let corrected = replaced.as_array().is_some_and(|r| !r.is_empty());
    let (verb, was) = if corrected {
        ("Corrected", format!(" (was {})", figures_of(replaced)))
    } else {
        ("Recorded", String::new())
    };
    format!(
        "{verb} on #{}: {}{was} · {}, {} confidence\n",
        result["short_id"].as_i64().unwrap_or(0),
        figures([m]),
        san(m["source"].as_str().unwrap_or("?")),
        san(m["confidence"].as_str().unwrap_or("?")),
    )
}

/// The `history` row of a count: its figures, for a `token.correct` the old
/// ones first, and who reported it.
pub(crate) fn count_event(payload: &Value, arrow: &str) -> String {
    let was = match &payload["replaced"] {
        Value::Null => String::new(),
        replaced => format!("{} {arrow} ", figures_of(replaced)),
    };
    let by = payload["actor"]
        .as_str()
        .map_or_else(String::new, |a| format!(", by {}", san(a)));
    format!("{was}{}{by}", figures([payload]))
}
