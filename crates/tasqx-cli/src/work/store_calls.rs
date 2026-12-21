//! Store calls after a session: on a fresh connection, retried once, and said
//! when they did not happen.

use serde_json::Value;
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;

/// A new connection to the daemon `be` routes through; `false` when there is
/// none to make (in-process, or the daemon is gone).
pub(super) fn reconnect(be: &mut Backend) -> bool {
    let Some(socket) = be.remote_socket().map(str::to_string) else {
        return false;
    };
    match tasqx_core::daemon::try_connect(&socket) {
        Some(conn) => {
            *be = Backend::Remote { conn, socket };
            true
        }
        None => false,
    }
}

/// Whether a failed call says nothing about the task — the connection or
/// the store failed, or the store stayed busy past its timeout (#12) —
/// rather than refusing because of what the task is.
pub(super) fn not_done(e: &ApiError) -> bool {
    e.code == ErrorCode::Internal || e.is_retryable()
}

/// One after-session call. A refusal means the agent already stopped or
/// closed the task, and is fine. A call that fails on the connection is
/// retried once on a fresh one; a failure after that is said, naming `fix`.
pub(super) fn cleanup(be: &mut Backend, method: &str, params: &Value, fix: &str) -> Option<Value> {
    let lost = |r: &Result<Value, ApiError>| matches!(r, Err(e) if not_done(e));
    let mut result = be.call(method, params);
    if lost(&result) && reconnect(be) {
        result = be.call(method, params);
    }
    if let (true, Err(e)) = (lost(&result), &result) {
        eprintln!(
            "tasqx: warning: {method} did not happen ({}); run `{fix}`",
            e.message
        );
    }
    result.ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// #12: a store busy past its timeout is `conflict` now, not `internal`,
    /// and still a call that did not happen rather than a refusal.
    #[test]
    fn a_busy_store_is_a_call_that_did_not_happen_not_a_refusal() {
        let busy = ApiError::new(
            ErrorCode::Conflict,
            "the store is busy",
            Some(json!({ "retryable": true })),
        );
        assert!(not_done(&busy));
        assert!(not_done(&ApiError::internal("connection lost")));
        assert!(!not_done(&ApiError::conflict("task is closed")));
    }
}
