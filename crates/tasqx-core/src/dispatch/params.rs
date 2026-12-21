//! The gate in front of every method: a params object may carry only the keys
//! its method reads.

use serde_json::Value;

use super::PARAMS;
use crate::error::ApiError;

/// Refuse a params object carrying a key the method does not read.
///
/// Runs at `dispatch`, the one seam every surface shares, rather than in each
/// handler — the D31 move: a contract kept by *remembering to check* becomes a
/// contract a method cannot be reached without honouring.
pub(super) fn check_params(method: &str, params: &Value) -> Result<(), ApiError> {
    // An unknown method is the match's error to raise, with its own wording.
    let Some((_, accepted, document)) = PARAMS.iter().find(|(m, _, _)| *m == method) else {
        return Ok(());
    };
    let obj = match params {
        // `null` and an omitted `params` are both "no params" (handle_envelope
        // already substitutes `{}` for the latter).
        Value::Null => return Ok(()),
        Value::Object(o) => o,
        other => {
            return Err(ApiError::bad_request(format!(
                "`params` must be an object, but {other} was given — send {{ … }} or omit it"
            )))
        }
    };
    if *document {
        return Ok(());
    }
    let unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !accepted.contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    // Naming the accepted set is the whole point: the caller mistyped a name,
    // so the fix is one glance away only if the right names are in the error.
    let accepted_list = if accepted.is_empty() {
        "no params".to_string()
    } else {
        accepted.join(", ")
    };
    let (label, names) = if unknown.len() == 1 {
        ("unknown params key", format!("`{}`", unknown[0]))
    } else {
        (
            "unknown params keys",
            unknown
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    Err(ApiError::bad_request(format!(
        "{label} {names} for {method} (accepted: {accepted_list}) — check the spelling or drop it; \
         it was silently ignored before, which meant the answer looked fine and was not"
    )))
}
