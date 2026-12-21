//! From a `ref` param to the task it names.

use super::*;

impl Engine {
    /// Resolve a `ref` param (short_id integer, or a string that is either a
    /// numeric short_id or a full UUID) to the loaded task.
    pub(super) fn resolve_ref(&self, p: &Value) -> Result<Task, ApiError> {
        self.resolve_ref_on(&self.conn, p)
    }

    /// Resolve a `ref` against the caller's connection view. Mutations pass
    /// their IMMEDIATE transaction so validation and the eventual write share
    /// one serialized snapshot.
    pub(super) fn resolve_ref_on(&self, conn: &Connection, p: &Value) -> Result<Task, ApiError> {
        self.resolve_ref_value_on(conn, ref_param(p)?)
    }

    /// Resolve any JSON ref value (int short_id, numeric string, or UUID string)
    /// to a task. Shared by `resolve_ref` and the dependency handlers.
    pub(super) fn resolve_ref_value(&self, r: &Value) -> Result<Task, ApiError> {
        self.resolve_ref_value_on(&self.conn, r)
    }

    pub(super) fn resolve_ref_value_on(
        &self,
        conn: &Connection,
        r: &Value,
    ) -> Result<Task, ApiError> {
        // Numeric ref => short_id.
        if let Some(n) = r.as_i64() {
            return self.task_by_short_on(conn, n);
        }
        if let Some(s) = r.as_str() {
            if let Ok(n) = s.parse::<i64>() {
                return self.task_by_short_on(conn, n);
            }
            if Uuid::parse_str(s).is_ok() {
                return self.task_by_id_on(conn, s);
            }
            return Err(ApiError::bad_request(format!(
                "ref is neither short_id nor UUID: {s} — expected a short_id \
                 like 42, or a UUID"
            )));
        }
        Err(ApiError::bad_request("ref must be an integer or string"))
    }

    pub(super) fn task_by_short_on(
        &self,
        conn: &Connection,
        short_id: i64,
    ) -> Result<Task, ApiError> {
        conn.query_row(
            &format!("SELECT {TASK_COLS} FROM tasks WHERE short_id = ?1"),
            params![short_id],
            map_task_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => ApiError::not_found(
                format!("no task with short_id {short_id}"),
                Some(json!({ "short_id": short_id })),
            ),
            other => other.into(),
        })
    }

    pub(super) fn task_by_id_on(&self, conn: &Connection, id: &str) -> Result<Task, ApiError> {
        conn.query_row(
            &format!("SELECT {TASK_COLS} FROM tasks WHERE id = ?1"),
            params![id],
            map_task_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                ApiError::not_found(format!("no task with id {id}"), Some(json!({ "id": id })))
            }
            other => other.into(),
        })
    }
}

pub(super) fn ref_param(p: &Value) -> Result<&Value, ApiError> {
    p.get("ref")
        .ok_or_else(|| ApiError::bad_request("missing required field: ref"))
}
