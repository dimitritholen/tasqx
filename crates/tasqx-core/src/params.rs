//! Typed extraction of JSON params (D32): every params value the engine reads
//! comes through here.

use serde_json::Value;

use crate::error::ApiError;

// ---- typed params extraction ------------------------------------------------
//
// D32. Every params value the engine reads comes through this layer, and the
// rule it enforces is one line: a PRESENT value of the WRONG TYPE is a
// `bad_request`; an ABSENT value keeps its default.
//
// The shape it replaces was `p.get(key).and_then(Value::as_i64)` — an accessor
// that answers `None` for "not given" and "given as the wrong type" alike, so
// every caller's `.unwrap_or(default)` silently swallowed the second case. That
// is not a lint about tidiness: `expected_rev: "1"` skipped the optimistic
// concurrency guard entirely and the stale write landed, which is a lost update
// caused by a guard failing OPEN. A stringified number is exactly what a
// JavaScript client sends, so the protection evaporated for the callers most
// likely to be relying on it.
//
// `null` counts as ABSENT, not as a type error: it is how a JS client spells
// "no value", and treating it as a mistake would refuse requests that work today.

/// Human name for the JSON type of `v`, for use in an error message.
pub(crate) fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_f64() => "a fractional number",
        Value::Number(_) => "an integer",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// The one error this layer raises: names the param, the type received, the
/// type expected, and the way out.
fn wrong_type(key: &str, expected: &str, got: &Value) -> ApiError {
    ApiError::bad_request(format!(
        "`{key}` must be {expected}, but {} was given ({got}) — send {expected} or omit `{key}`",
        type_of(got)
    ))
}

/// Look up `key`, mapping both "missing" and "null" to `None`.
fn present<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

/// Refuse a params object missing any of `keys` — absent, null or `""` —
/// naming EVERY missing one in a single error rather than the first (D167).
/// Presence only: each field's own reader still checks its type and value.
pub(crate) fn require_all(p: &Value, keys: &[&str]) -> Result<(), ApiError> {
    let missing: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|k| present(p, k).is_none_or(|v| v.as_str() == Some("")))
        .collect();
    match missing.as_slice() {
        [] => Ok(()),
        [one] => Err(ApiError::bad_request(format!(
            "missing or empty required field: {one}"
        ))),
        many => Err(ApiError::bad_request(format!(
            "missing or empty required fields: {}",
            many.join(", ")
        ))),
    }
}

/// Extract a required string field from a params object.
pub(crate) fn req_str(p: &Value, key: &str) -> Result<String, ApiError> {
    req_str_value(key, present(p, key))
}

/// **The one rule for a required string**, wherever one is written: absent,
/// null, `""` and whitespace-only are all refused; anything else is accepted
/// and **stored verbatim**.
///
/// D36. This exists as a function taking a `Value` rather than a params object
/// because `task.modify` reads its fields out of a `set` map and so could not
/// call [`req_str`] — which is exactly how it ended up with a *different* rule,
/// accepting an empty title that `task.add` and `store.import` refuse and
/// producing a store that exported cleanly and then failed its own import
/// (D12). Every door now shares this body: there is no second place to forget.
///
/// **On trimming:** trim is the emptiness *test*, never a normalisation. The
/// accepted value keeps its padding, because trimming at the write door would
/// make `store.import` rewrite the titles of a store that already holds padded
/// rows — and then D12's byte-identical round trip fails on exactly the legacy
/// data D28 promises will survive. Strictness is for values arriving; bytes
/// already on disk are read back as they are.
pub(crate) fn req_str_value(key: &str, v: Option<&Value>) -> Result<String, ApiError> {
    // An empty string is "missing" rather than a type error: it is the shape
    // `use "$UNSET"` produces, and D23 already fixed that wording in place.
    // Stated HERE rather than inherited from `opt_str`, which since D35 hands
    // back the `""` the caller actually sent.
    let s = match v {
        None => {
            return Err(ApiError::bad_request(format!(
                "missing or empty required field: {key}"
            )))
        }
        Some(v) => v.as_str().ok_or_else(|| wrong_type(key, "a string", v))?,
    };
    if s.is_empty() {
        return Err(ApiError::bad_request(format!(
            "missing or empty required field: {key}"
        )));
    }
    // D23 ruled this for a project name — `init " "` minted a row that printed
    // blank and could never be re-selected. A blank title is that same failure
    // one noun over, so it gets the same answer rather than a second opinion.
    if s.trim().is_empty() {
        return Err(ApiError::bad_request(format!(
            "{key} cannot be blank: got {s:?} — a {key} needs at least one non-whitespace character"
        )));
    }
    Ok(s.to_string())
}

/// [`req_str`] for a **lookup** door — a name the caller is matching against
/// rows that already exist, not one being written. `""` is still refused (it is
/// the `use "$UNSET"` shape and names nothing), but a whitespace-only string is
/// handed to the lookup, which answers `not_found` truthfully.
///
/// D36's strictness is a WRITE rule, and this is the D28 line it stops at: a
/// store written before D23 can hold a project whose name is whitespace, and
/// refusing the string here would make that project impossible to select or
/// archive — the one-way door D21 and D23 both exist to remove, rebuilt by the
/// very check meant to prevent it. Deliberately a separate function so the
/// exception is named and reasoned rather than an argument someone flips.
pub(crate) fn req_str_lookup(p: &Value, key: &str) -> Result<String, ApiError> {
    match opt_str(p, key)? {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(ApiError::bad_request(format!(
            "missing or empty required field: {key}"
        ))),
    }
}

fn opt_as<'a, T>(
    p: &'a Value,
    key: &str,
    expected: &str,
    extract: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, ApiError> {
    match present(p, key) {
        None => Ok(None),
        Some(v) => extract(v)
            .map(Some)
            .ok_or_else(|| wrong_type(key, expected, v)),
    }
}

/// Extract an optional string field. A non-string is refused; an empty string
/// is handed back as the **present** value it is.
///
/// D35: this used to answer `None` for `""`, so every optional string param in
/// the engine could not tell "not supplied" from "supplied as empty" — the same
/// conflation D32 removed for types, surviving for emptiness. The caller
/// decides: a closed vocabulary refuses it (D34), a parser refuses it (D13's
/// "`--due \"\"` is a bad date"), and the one param for which empty is a real
/// value — `filter`, where D27 ruled no filter means no filtering — keeps it.
pub(crate) fn opt_str(p: &Value, key: &str) -> Result<Option<String>, ApiError> {
    opt_as(p, key, "a string", |v| v.as_str().map(str::to_string))
}

/// The refusal every caller that has no meaning for an empty string raises:
/// names the param and the way out, and never pretends the value was absent.
pub(crate) fn empty_string(key: &str) -> ApiError {
    ApiError::bad_request(format!(
        "`{key}` was given as an empty string — send a value or omit `{key}`"
    ))
}

/// [`opt_str`] for a param whose empty spelling means nothing: `""` is refused
/// rather than silently reinterpreted as absent (D35).
pub(crate) fn opt_str_nonempty(p: &Value, key: &str) -> Result<Option<String>, ApiError> {
    match opt_str(p, key)? {
        Some(s) if s.is_empty() => Err(empty_string(key)),
        other => Ok(other),
    }
}

/// Extract an optional integer field.
pub(crate) fn opt_i64(p: &Value, key: &str) -> Result<Option<i64>, ApiError> {
    opt_as(p, key, "an integer", Value::as_i64)
}

/// Extract a required integer field.
pub(crate) fn req_i64(p: &Value, key: &str) -> Result<i64, ApiError> {
    opt_i64(p, key)?.ok_or_else(|| ApiError::bad_request(format!("missing required field: {key}")))
}

/// Extract an optional non-negative integer field. A negative or fractional
/// number is refused here rather than dropped: `limit: -1` used to mean "no
/// limit", i.e. the opposite of what it says.
pub(crate) fn opt_u64(p: &Value, key: &str) -> Result<Option<u64>, ApiError> {
    match present(p, key) {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| match v.as_i64() {
            // "but an integer was given (-1)" would name the right type and
            // still not say what is wrong with it.
            Some(n) => ApiError::bad_request(format!(
                "`{key}` must be a non-negative integer, but {n} was given — send 0 or more, or omit `{key}`"
            )),
            None => wrong_type(key, "a non-negative integer", v),
        }),
    }
}

/// Extract an optional boolean field. `"true"` is a string, not a truth.
pub(crate) fn opt_bool(p: &Value, key: &str) -> Result<Option<bool>, ApiError> {
    opt_as(p, key, "a boolean", Value::as_bool)
}

/// Extract an optional array field, borrowed so the caller can inspect entries.
pub(crate) fn opt_array<'a>(p: &'a Value, key: &str) -> Result<Option<&'a Vec<Value>>, ApiError> {
    opt_as(p, key, "an array", Value::as_array)
}

/// Extract a required array field.
pub(crate) fn req_array<'a>(p: &'a Value, key: &str) -> Result<&'a Vec<Value>, ApiError> {
    opt_array(p, key)?
        .ok_or_else(|| ApiError::bad_request(format!("missing required field: {key} (an array)")))
}

/// Extract a required object field.
pub(crate) fn req_object<'a>(
    p: &'a Value,
    key: &str,
) -> Result<&'a serde_json::Map<String, Value>, ApiError> {
    match present(p, key) {
        None => Err(ApiError::bad_request(format!(
            "missing required field: {key} (an object)"
        ))),
        Some(v) => v.as_object().ok_or_else(|| wrong_type(key, "an object", v)),
    }
}

/// Extract an optional array-of-strings field (absent => empty vec).
///
/// All three of its old silent drops are now refusals, and both callers get the
/// same strictness: `tag.add` used to reject a non-array while `task.add` took
/// one and stored no tags at all, so the same mistake had two answers.
pub(crate) fn opt_str_array(p: &Value, key: &str) -> Result<Vec<String>, ApiError> {
    let Some(arr) = opt_array(p, key)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let Some(s) = v.as_str() else {
            return Err(ApiError::bad_request(format!(
                "`{key}` entry {v} must be a string, but {} was given",
                type_of(v)
            )));
        };
        if s.is_empty() {
            return Err(ApiError::bad_request(format!(
                "`{key}` contains an empty string — drop the entry rather than sending \"\""
            )));
        }
        out.push(s.to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// D32's drift guard, and the reason this is one decision rather than a
    /// fourteenth fix: every hole in the family had the same *syntax*, so the
    /// syntax is what gets banned. A keyed read chained straight into a raw
    /// `serde_json` accessor answers `None` for "absent" and "wrong type"
    /// alike, and the caller's `.unwrap_or(default)` then swallows the second
    /// case — which is how `expected_rev: "1"` skipped the concurrency guard.
    ///
    /// Derived from the source rather than from a list of params (D30): it bans
    /// the shape, so a param added tomorrow to a file already scanned is covered
    /// the day it is written.
    #[test]
    fn no_engine_param_is_read_with_a_raw_json_accessor() {
        // `engine` is a directory module: the handlers live in its submodules,
        // and scanning only `engine.rs` — which is what this did — left seven
        // eighths of the engine unguarded behind a doc claiming the opposite.
        // `sample_ids` in engine/tokens.rs sat in that blind spot, reading
        // `.get("sample_ids").and_then(Value::as_array)`, so a present-but-
        // wrong-typed value was banked as an absent one at `ok: true`.

        let holes = raw_accessor_holes(crate::engine_sources::read());
        assert!(
            holes.is_empty(),
            "the engine reads a param with a raw accessor, which cannot tell an absent value \
             from a wrong-typed one — route it through params' typed layer (opt_i64, opt_bool, \
             opt_u64, opt_str, opt_str_array, opt_array, req_*) instead:\n  {}",
            holes.join("\n  ")
        );
    }

    /// The raw-accessor reads [`no_engine_param_is_read_with_a_raw_json_accessor`]
    /// bans, found in any engine roster.
    fn raw_accessor_holes(sources: Vec<(String, String)>) -> Vec<String> {
        // The standalone test modules read responses, not params.
        let mut holes = Vec::new();
        for (file, source) in crate::engine_sources::production_of(sources) {
            // Read through the shared lexer: the prose in these files *quotes*
            // the banned shape when explaining why it is banned, so comments,
            // test-only items and every literal but a one-line string are blanked.
            let code = crate::rust_source::production_code(&source);
            // Collapse whitespace so a chain split across lines reads as one.
            let flat: String = code.chars().filter(|c| !c.is_whitespace()).collect();

            for (i, _) in flat.match_indices(".get(\"") {
                let rest = &flat[i + ".get(".len()..];
                let Some(close) = rest.find(')') else {
                    continue;
                };
                let (key, after) = (&rest[..close], &rest[close + 1..]);
                if after.starts_with(".and_then(") || after.starts_with(".as_") {
                    holes.push(format!(
                        "{file}: .get({key}){}",
                        &after[..after.len().min(24)]
                    ));
                }
            }
        }
        holes
    }

    /// Task #95: on the shared mutation fixture the guard flags the real
    /// `pub async fn offender`'s raw read and none of the decoys'.
    #[test]
    fn the_raw_accessor_guard_flags_only_the_real_read_in_the_shared_fixture() {
        assert_eq!(
            raw_accessor_holes(crate::engine_sources::guard_fixture_roster()),
            [
                "engine.rs: .get(\"real_key\").and_then(Value::as_str)",
                "engine.rs: .get(\"review_key\").and_then(Value::as_str)",
                "engine.rs: .get(\"spaced\u{fffd}key\").and_then(Value::as_str)",
                "engine.rs: .get(\"raw_one_line\").and_then(Value::as_str)",
                "engine.rs: .get(\"paren\u{fffd}key\").and_then(Value::as_str)",
                "engine.rs: .get(\"after_literal\").and_then(Value::as_u64)",
            ]
        );
    }

    /// A test reading a response with a raw accessor is not an engine param
    /// read: the standalone test modules stay out of the guard.
    #[test]
    fn a_test_module_raw_accessor_is_not_an_engine_param_read() {
        let root = crate::engine_sources::fixture(
            "params",
            &[
                ("engine.rs", "#[cfg(test)]\nmod tests;\n"),
                (
                    "engine/tests.rs",
                    "fn t() { r.get(\"short_id\").and_then(Value::as_i64); }\n",
                ),
            ],
        );
        let holes = raw_accessor_holes(crate::engine_sources::read_from(&root));
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            holes.is_empty(),
            "a test module was read as engine code: {holes:?}"
        );
    }

    /// The layer's whole contract in one test: PRESENT + wrong type is refused
    /// and the message names the param; ABSENT (missing or `null`) is absent.
    #[test]
    fn a_present_wrong_type_is_refused_and_an_absent_one_is_not() {
        let bad = json!({ "n": "1", "b": "true", "s": 5, "u": -1, "a": "x", "f": 2.5 });
        for (key, err) in [
            ("n", opt_i64(&bad, "n").err()),
            ("b", opt_bool(&bad, "b").err()),
            ("s", opt_str(&bad, "s").err()),
            ("u", opt_u64(&bad, "u").err()),
            ("a", opt_str_array(&bad, "a").err()),
            ("f", opt_i64(&bad, "f").err()),
        ] {
            let e = err.unwrap_or_else(|| panic!("`{key}` of the wrong type must be refused"));
            assert!(
                e.message.contains(key),
                "message must name `{key}`: {}",
                e.message
            );
        }

        for absent in [
            json!({}),
            json!({ "n": null, "b": null, "s": null, "a": null }),
        ] {
            assert_eq!(opt_i64(&absent, "n").unwrap(), None);
            assert_eq!(opt_bool(&absent, "b").unwrap(), None);
            assert_eq!(opt_str(&absent, "s").unwrap(), None);
            assert_eq!(opt_u64(&absent, "u").unwrap(), None);
            assert_eq!(opt_str_array(&absent, "a").unwrap(), Vec::<String>::new());
        }

        // Right-typed values still arrive intact.
        let good = json!({ "n": -3, "b": true, "s": "hi", "u": 7, "a": ["x", "y"] });
        assert_eq!(opt_i64(&good, "n").unwrap(), Some(-3));
        assert_eq!(opt_bool(&good, "b").unwrap(), Some(true));
        assert_eq!(opt_str(&good, "s").unwrap(), Some("hi".to_string()));
        assert_eq!(opt_u64(&good, "u").unwrap(), Some(7));
        assert_eq!(
            opt_str_array(&good, "a").unwrap(),
            vec!["x".to_string(), "y".to_string()]
        );
    }

    /// D35, at the layer itself: an EMPTY string is a PRESENT value, exactly as
    /// D32 ruled for a wrong-typed one. The layer hands it back; refusing it is
    /// the caller's decision, and the three answers the tool used to give for
    /// `""` (the filter DSL refused, `opt_str_array` skipped, `opt_str`
    /// absented) are now one rule with one recorded exception.
    #[test]
    fn an_empty_string_is_present_not_absent() {
        let empty = json!({ "s": "" });
        assert_eq!(opt_str(&empty, "s").unwrap(), Some(String::new()));
        // The caller that has no meaning for it says so, naming the param.
        let err = opt_str_nonempty(&empty, "s").expect_err("`\"\"` must not pass as a value");
        assert_eq!(err.code, crate::ErrorCode::BadRequest);
        assert!(
            err.message.contains('s'),
            "must name the param: {}",
            err.message
        );
        // Absent still means absent through both doors — no optional param
        // became required.
        assert_eq!(opt_str_nonempty(&json!({}), "s").unwrap(), None);
        assert_eq!(opt_str_nonempty(&json!({ "s": null }), "s").unwrap(), None);
        // A required field keeps D23's wording, now stated rather than inherited.
        assert!(req_str(&empty, "s")
            .unwrap_err()
            .message
            .contains("missing or empty"));
        // The element-level form of the same rule, already in force.
        assert!(opt_str_array(&json!({ "a": ["x", ""] }), "a")
            .unwrap_err()
            .message
            .contains("empty string"));
    }
}
