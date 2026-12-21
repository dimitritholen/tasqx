//! The revision guard of the writes that remove a part of a task.

use super::*;

impl Engine {
    /// The task `p` names, to remove a check or an annotation from (D329).
    ///
    /// `expected_rev` is the task's, as on `annotation.update`, and optional.
    /// It is compared on `tx`, the transaction that removes: a client that
    /// showed its reader the row cannot erase what was written there since.
    pub(super) fn task_to_remove_from(&self, tx: &Connection, p: &Value) -> Result<Task, ApiError> {
        let expected_rev = opt_i64(p, "expected_rev")?;
        let task = self.resolve_ref_on(tx, p)?;
        super::task::guard_rev(expected_rev, &task)?;
        Ok(task)
    }
}
