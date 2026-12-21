//! Fitting what a write echoes back to the response budget (D332).

use serde_json::{json, Value};

use super::budget::{api_call, failed_note, json_size, plain};
use super::limits::RESPONSE_BUDGET_BYTES;

/// The key of the hint on a padded `set` (D325), never left out of an echo.
pub(super) const NULLS_HINT: &str = "nulls_hint";

/// A write's answer within `room` bytes. What does not fit is left out whole,
/// the largest field first, and never shortened: a shortened body reads like
/// the stored one, and written back it would replace it. `response_cut` names
/// each field left out and the call that returns it, and says that the write
/// landed, or an agent repeats it.
pub(super) fn fit_echo(method: &str, mut echo: Value, room: usize) -> Value {
    if json_size(&echo) <= room {
        return echo;
    }
    let back = read_back(method, &echo);
    let mut left_out: Vec<String> = Vec::new();
    while json_size(&echo) > room {
        let Some(at) = largest_field(&echo) else {
            break;
        };
        let (parent, key) = at.rsplit_once('/').unwrap_or_default();
        let taken = echo
            .pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .and_then(|o| o.remove(key));
        let Some(taken) = taken else { break };
        left_out.push(format!(
            "`{}` ({})",
            at[1..].replace('/', "."),
            described(key, &taken)
        ));
        echo["response_cut"] = json!(format!(
            "The call succeeded and the store is whole. Left out of this answer to fit the \
             {RESPONSE_BUDGET_BYTES}-byte response budget: {}. {back}",
            left_out.join(", ")
        ));
    }
    echo
}

/// The JSON pointer of the largest string or list in `v`, looking into objects
/// and never into a list.
fn largest_field(v: &Value) -> Option<String> {
    fn walk(v: &Value, at: &str, best: &mut Option<(usize, String)>) {
        for (key, field) in v.as_object().into_iter().flatten() {
            let at = format!("{at}/{key}");
            if field.is_object() {
                walk(field, &at, best);
            } else if (field.is_string() || field.is_array())
                && !["response_cut", NULLS_HINT].contains(&key.as_str())
            {
                let size = json_size(field);
                if best.as_ref().is_none_or(|(most, _)| size > *most) {
                    *best = Some((size, at));
                }
            }
        }
    }
    let mut best = None;
    walk(v, "", &mut best);
    best.map(|(_, at)| at)
}

/// What a left-out field held: a list's length and its failed checks, or a
/// text's bytes. The read of a completed task has no `unblocked`, so that
/// one says what the read shows instead.
fn described(key: &str, field: &Value) -> String {
    match field {
        Value::Array(rows) if key == "unblocked" => format!(
            "{} tasks can start now; the task's `blocks` lists them among the ones that still wait",
            rows.len()
        ),
        Value::Array(rows) => format!("{} entries{}", rows.len(), failed_note(field)),
        _ => format!("{} bytes", field.as_str().map_or(0, str::len)),
    }
}

/// The ids `method` wrote and took from, as its answer `echo` holds them, each
/// with the call that reads it whole.
fn read_back(method: &str, echo: &Value) -> String {
    let read = |what: &str, method: &str, key: &str, id: &Value| {
        let call = api_call(method, &json!({ key: id }));
        (!id.is_null()).then(|| format!("To read {what} `{}`, {call}.", plain(id)))
    };
    let task = |what: &str, id: &Value| read(what, "task.get", "ref", id);
    let note = |what: &str, id: &Value| read(what, "note.get", "id", id);
    let doc = |what: &str, id: &Value| read(what, "memory.get", "id", id);
    let reads = match method {
        "annotation.move" => vec![
            task("the annotation on its new task", &echo["to"]["short_id"]),
            task("the task it came from,", &echo["short_id"]),
        ],
        "note.promote" => vec![
            task("the new task", &echo["task"]["short_id"]),
            doc("the new doc", &echo["doc"]["id"]),
            note("the note it came from,", &echo["note"]["id"]),
        ],
        "note.add" | "note.update" => vec![note("note", &echo["id"])],
        "memory.add" | "memory.update" => vec![doc("doc", &echo["id"])],
        "project.create" => {
            let all = api_call("project.list", &json!({}));
            vec![Some(format!("To read it, {all}."))]
        }
        _ => vec![task(
            "task",
            echo.pointer("/task/short_id").unwrap_or(&echo["short_id"]),
        )],
    };
    reads.into_iter().flatten().collect::<Vec<_>>().join(" ")
}
