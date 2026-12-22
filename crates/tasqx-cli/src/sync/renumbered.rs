//! The tasks a sync gave another number on this machine (D177), and the record
//! of the last time one did. The number may be all a person wrote down and a
//! sync can run with nobody watching, so what it said stays readable.

use std::path::Path;

use serde_json::{json, Value};
use tasqx_core::ApiError;

use super::state::{state_path, write_state, State};

/// The last sync that renumbered something: when, and every task it moved, as
/// `{id, from, to, title}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renumbered {
    pub(crate) at: String,
    pub(crate) tasks: Vec<Value>,
}

impl Renumbered {
    /// The record of `tasks`, stamped now; `None` when nothing moved.
    pub(super) fn now(tasks: Vec<Value>) -> Option<Renumbered> {
        let at = crate::clock::now().to_string();
        (!tasks.is_empty()).then_some(Renumbered { at, tasks })
    }

    /// The record in a state file. One that does not read as a record is none:
    /// it is not worth the connection the rest of the file holds.
    pub(super) fn read(state: &Value) -> Option<Renumbered> {
        let tasks = state.get("renumbered")?.as_array()?.clone();
        let at = state.get("renumbered_at")?.as_str()?.to_string();
        (!tasks.is_empty()).then_some(Renumbered { at, tasks })
    }

    /// Put the record into `out`, an object: the state file and the answer of
    /// `sync --status` spell it the same way, and neither has the two keys
    /// when nothing was ever renumbered.
    pub(super) fn put(record: Option<&Renumbered>, out: &mut Value) {
        if let Some(r) = record {
            out["renumbered"] = json!(r.tasks);
            out["renumbered_at"] = json!(r.at);
        }
    }
}

/// The answer of a sync that ended in `error`. The merges before it stay, and
/// had renumbered `tasks`: the next sync finds those known and says nothing, so
/// they are recorded now and the error says where to read them. An error can
/// name a snapshot's version, the connector's word, so its text is cleaned.
pub(super) fn after_failure(
    store: &Path,
    before: State,
    tasks: Vec<Value>,
    error: ApiError,
) -> ApiError {
    let message = crate::render::san(&error.message);
    let error = ApiError { message, ..error };
    let count = tasks.len();
    let Some(renumbered) = Renumbered::now(tasks) else {
        return error;
    };
    let state = State {
        renumbered: Some(renumbered),
        ..before
    };
    let which = match write_state(&state_path(store), &state) {
        Ok(()) => "`tasqx sync --status` names them".to_string(),
        Err(e) => format!("which could not be recorded ({})", e.message),
    };
    let tasks = if count == 1 {
        "1 task".to_string()
    } else {
        format!("{count} tasks")
    };
    let message = format!(
        "{}. What was merged before that gave {tasks} another number here: {which}",
        error.message
    );
    ApiError { message, ..error }
}

#[cfg(test)]
mod tests {
    use super::super::state::read_state;
    use super::super::tests::scratch;
    use super::*;

    #[test]
    fn a_failed_sync_records_what_it_renumbered_and_leaves_the_last_sync() {
        let store = scratch("renumbered-failed").join("tasks.db");
        let before = State {
            connector: "dir".into(),
            version: Some("v0".into()),
            synced_at: Some("2026-09-27T10:00:00Z".into()),
            renumbered: None,
        };
        write_state(&state_path(&store), &before).unwrap();
        let dropped = || ApiError::internal("the link dropped");

        let quiet = after_failure(&store, before.clone(), Vec::new(), dropped());
        assert_eq!(quiet.message, "the link dropped");
        assert_eq!(
            read_state(&state_path(&store)).unwrap(),
            Some(before.clone())
        );

        let moved = vec![json!({"id": "t", "from": 1, "to": 2, "title": "Theirs"})];
        let said = after_failure(&store, before.clone(), moved.clone(), dropped());
        assert!(
            said.message.starts_with("the link dropped. ")
                && said.message.contains("gave 1 task another number here")
                && said.message.contains("tasqx sync --status"),
            "{said}"
        );
        let after = read_state(&state_path(&store)).unwrap().unwrap();
        assert_eq!(
            (after.version, after.synced_at),
            (before.version, before.synced_at)
        );
        assert_eq!(after.renumbered.unwrap().tasks, moved);
    }
}
