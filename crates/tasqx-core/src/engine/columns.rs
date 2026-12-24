//! The gates a task column's value passes, and reading or writing one column.

use super::*;

/// Shift an optional RFC3339 instant by `delta` whole seconds, preserving
/// `None`. Used to advance a recurring instance's secondary date fields
/// (scheduled/wait) by the same amount the anchor moved.
pub(super) fn shift_ts(opt: Option<&str>, delta: i64) -> Option<String> {
    opt.and_then(parse_ts)
        .and_then(|t| jiff::Timestamp::from_second(t.as_second() + delta).ok())
        .map(|t| t.to_string())
}

/// Coerce a JSON value to a SQL string-or-null, rejecting non-string/non-null.
pub(super) fn nullable_string(v: &Value, field: &str) -> Result<Value, ApiError> {
    if v.is_null() {
        Ok(Value::Null)
    } else if let Some(s) = v.as_str() {
        Ok(Value::String(s.to_string()))
    } else {
        Err(ApiError::bad_request(format!(
            "{field} must be a string or null"
        )))
    }
}

/// Read an optional date-shaped param, validated and normalized to RFC3339.
///
/// The CLI parses dates before it calls, so it can fail without a round-trip and
/// with its own nicer message — but it is not the only caller. The JSON API, MCP
/// and `store.import` land straight in the engine, and while validation lived
/// only in the CLI they stored strings the CLI rejects (`due whenever`), which
/// every reader downstream then read back as garbage. This is the gate they all
/// pass — `store.import` via [`import_field`], which only re-labels the error.
/// It delegates to [`datetime::parse_when`] rather than restating the grammar,
/// so the rule stays in exactly one place.
///
/// Normalizing on the import path is safe for D12's byte-identical round trip
/// only because an export writes the canonical form and [`datetime::parse_when`]
/// short-circuits on it; `the_date_gate_leaves_an_export_import_round_trip_byte_identical`
/// is what holds that true.
pub(super) fn opt_when(p: &Value, field: &str, now: Timestamp) -> Result<Option<String>, ApiError> {
    // D35, and D13 on the engine surface: `due: ""` used to read as "no due date
    // given", so a shell variable that expanded to nothing wrote null over a
    // field it meant to set. `opt_str_nonempty` rather than letting
    // `parse_when` say "empty date expression", so the message names the field.
    match opt_str_nonempty(p, field)? {
        Some(s) => Ok(Some(datetime::parse_when(&s, now)?)),
        None => Ok(None),
    }
}

/// [`opt_when`] for a bound that is compared with stamps: a day is where that
/// day begins, or ends, on this machine (D377).
pub(super) fn opt_moment(
    p: &Value,
    field: &str,
    now: Timestamp,
) -> Result<Option<Timestamp>, ApiError> {
    opt_str_nonempty(p, field)?
        .map(|s| datetime::parse_moment(&s, now))
        .transpose()
}

/// [`opt_when`] for a `set` entry: `null` still clears the column (`--clear`,
/// D13) and only a present string is parsed.
pub(super) fn nullable_when(v: &Value, field: &str, now: Timestamp) -> Result<Value, ApiError> {
    match nullable_string(v, field)? {
        Value::String(s) => Ok(Value::String(datetime::parse_when(&s, now)?)),
        cleared => Ok(cleared),
    }
}

/// [`nullable_when`] for `estimate`, which is a duration rather than an instant.
pub(super) fn nullable_duration(v: &Value, field: &str) -> Result<Value, ApiError> {
    match nullable_string(v, field)? {
        Value::String(s) => Ok(Value::String(datetime::parse_duration(&s)?)),
        cleared => Ok(cleared),
    }
}

/// Apply a single whitelisted column update inside a transaction.
pub(super) fn update_column(
    tx: &rusqlite::Transaction,
    id: &str,
    col: &str,
    val: &Value,
) -> Result<(), ApiError> {
    let sql = format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2");
    match val {
        Value::Null => tx.execute(&sql, params![Option::<String>::None, id])?,
        Value::String(s) => tx.execute(&sql, params![s, id])?,
        // D139's `budget_tokens` is the first modifiable column that is not
        // text. The arm is narrow on purpose — an integer, nothing else — so
        // the refusal below still catches an object or array reaching a column
        // update, which is what it was written for.
        Value::Number(n) if n.is_i64() => tx.execute(&sql, params![n.as_i64(), id])?,
        _ => return Err(ApiError::internal("non-scalar column update")),
    };
    Ok(())
}

/// One column of a task row as JSON, for the before-values `task.modify`
/// records (D215). `col` is a name this crate wrote, never caller text.
pub(super) fn column_json(
    tx: &rusqlite::Transaction,
    id: &str,
    col: &str,
) -> Result<Value, ApiError> {
    use rusqlite::types::Value as Sql;
    let v: Sql = tx.query_row(
        &format!("SELECT {col} FROM tasks WHERE id = ?1"),
        params![id],
        |r| r.get(0),
    )?;
    Ok(match v {
        Sql::Integer(n) => json!(n),
        Sql::Text(s) => json!(s),
        _ => Value::Null,
    })
}
