//! What `import` and `sync` say of a recurrence occurrence folded into another
//! copy of itself.

use serde_json::Value;

use crate::render::s;

/// D191: the dropped number is gone afterwards, so it is named, and so are the
/// two things the fold decided that no count shows: a copy the other store had
/// already moved on, and an edge dropped to avoid a cycle.
pub(super) fn fold_words(fold: &Value) -> String {
    let num = |key: &str| fold.get(key).and_then(Value::as_i64).unwrap_or(0);
    let (dropped, kept) = (num("dropped"), num("kept"));
    let from = match fold.get("spawned_from").and_then(Value::as_i64) {
        Some(n) => format!("#{n}"),
        None => "the same task".to_string(),
    };
    let mut text = format!(
        "occurrence #{dropped} duplicated #{kept} (both spawned from {from}); kept #{kept}"
    );
    let was = s(fold, "dropped_status");
    if matches!(was.as_str(), "active" | "done" | "cancelled") {
        text.push_str(&format!(
            "; #{dropped} was {was}, #{kept} is now {}",
            s(fold, "status")
        ));
    }
    let edges = dropped_edges(fold);
    if !edges.is_empty() {
        text.push_str(&format!(
            "; dropped its dependency on {} (it would close a cycle)",
            edges.join(", ")
        ));
    }
    text
}

fn dropped_edges(fold: &Value) -> Vec<String> {
    let edges = fold.get("dropped_dependencies").and_then(Value::as_array);
    let numbers = edges.into_iter().flatten().filter_map(Value::as_i64);
    numbers.map(|n| format!("#{n}")).collect()
}
