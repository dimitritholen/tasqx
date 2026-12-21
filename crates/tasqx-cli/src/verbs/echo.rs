//! One API call and its rendering, and the task a write reads back to echo.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, CmdOutcome};

/// The task a write just touched, as `task.get` reads it back (D126): the
/// echo is a card, and D56 froze the write results without the facts a card
/// draws. `None` when the read fails; every caller then renders from the
/// write's own result rather than erroring, since the write succeeded.
pub(crate) fn read_back(be: &mut Backend, result: &Value) -> Option<Value> {
    result
        .get("short_id")
        .and_then(Value::as_i64)
        .and_then(|sid| be.call("task.get", &json!({ "ref": sid })).ok())
}

pub(super) fn read_back_or_self(be: &mut Backend, result: &Value) -> Value {
    read_back(be, result).unwrap_or_else(|| result.clone())
}

pub(crate) fn echo_write(
    be: &mut Backend,
    method: &str,
    params: &Value,
    render: impl FnOnce(&mut Backend, &Value, &Value, jiff::Timestamp) -> String,
) -> CmdOutcome {
    let result = be.call(method, params)?;
    let task = read_back_or_self(be, &result);
    let text = render(be, &result, &task, crate::clock::now());
    Ok((result, text))
}

pub(crate) fn run_call(
    be: &mut Backend,
    ctx: &Ctx,
    method: &str,
    params: &Value,
    render: fn(&Ctx, &Value) -> String,
) -> CmdOutcome {
    let result = be.call(method, params)?;
    let text = render(ctx, &result);
    Ok((result, text))
}

/// The titles of the other tasks a write moved (auto-stopped, released,
/// re-blocked), for the lines under its card. A task that cannot be read
/// prints its id alone.
pub(crate) fn titles_of(be: &mut Backend, ids: &[i64]) -> render::Titles {
    ids.iter()
        .filter_map(|&n| {
            let t = be.call("task.get", &json!({ "ref": n })).ok()?;
            Some((n, t.get("title")?.as_str()?.to_string()))
        })
        .collect()
}

/// The short ids in one array field of a write's result.
pub(crate) fn ids_in(result: &Value, key: &str, inner: Option<&str>) -> Vec<i64> {
    result
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| match inner {
                    Some(k) => v.get(k).and_then(Value::as_i64),
                    None => v.as_i64(),
                })
                .collect()
        })
        .unwrap_or_default()
}
