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
/// for a correction what it replaced and what it could not.
pub fn token_added(result: &Value) -> String {
    let m = &result["measurement"];
    let replaced = &result["replaced"];
    let corrected = replaced.as_array().is_some_and(|r| !r.is_empty());
    let (verb, was) = if corrected {
        ("Corrected", format!(" (was {})", figures_of(replaced)))
    } else {
        ("Recorded", String::new())
    };
    let mut out = format!(
        "{verb} on #{}: {}{was} · {}, {} confidence\n",
        result["short_id"].as_i64().unwrap_or(0),
        figures([m]),
        san(m["source"].as_str().unwrap_or("?")),
        san(m["confidence"].as_str().unwrap_or("?")),
    );
    for left in result["holder_unknown"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "Still counted: {}, as nothing says who reported it. If it is wrong, take it away \
             with `tasqx api`: token.remove, measurement_id {}\n",
            figures([left]),
            san(left["id"].as_str().unwrap_or("?")),
        ));
    }
    out
}

/// The `history` row of a count: its figures, for a `token.correct` the old
/// ones first, and who reported it.
pub(crate) fn count_event(payload: &Value, arrow: &str) -> String {
    let count = payload.get("removed").unwrap_or(payload);
    let was = match &payload["replaced"] {
        Value::Null => String::new(),
        replaced => format!("{} {arrow} ", figures_of(replaced)),
    };
    let by = payload["actor"]
        .as_str()
        .map_or_else(String::new, |a| format!(", by {}", san(a)));
    format!("{was}{}{by}", figures([count]))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// It is still in the total, so a correction that left one says which.
    #[test]
    fn a_correction_names_the_count_it_could_not_replace() {
        let count = |id: &str, n: i64| json!({ "id": id, "total_tokens": n, "source": "self-report", "confidence": "medium" });
        let mut result = json!({
            "short_id": 1, "measurement": count("new", 90), "replaced": [count("old", 100)],
        });
        assert_eq!(super::token_added(&result).lines().count(), 1);
        result["holder_unknown"] = json!([count("nobodys", 4_200)]);
        let said = super::token_added(&result);
        let left = said.lines().nth(1).expect("a second line");
        assert!(left.contains("4200") && left.contains("nobodys"), "{said}");
    }
}
