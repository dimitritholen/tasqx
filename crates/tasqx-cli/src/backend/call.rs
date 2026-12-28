//! One call to the store, in this process or through the daemon.

use serde_json::Value;
use tasqx_core::{daemon, dispatch, ApiError, Engine, ErrorCode};

/// Where a one-shot command's dispatch runs: in-process against a local
/// [`Engine`] (default / no daemon), or over the socket against a running
/// daemon (single writer). Both return the identical `result` value, so every
/// `run_*` renders the same regardless of transport.
pub(crate) enum Backend {
    Local(Engine),
    /// The socket is kept alongside the connection because it is the only
    /// honest answer to "where did this write go?" — `config store` reports it,
    /// and recomputing it later would re-resolve the flag/env and could name a
    /// different target than the one actually connected to.
    Remote {
        conn: daemon::Conn,
        socket: String,
    },
    /// A store that a test plays: slow, or one that does not answer.
    #[cfg(test)]
    Played(Played),
}

#[cfg(test)]
pub(crate) type Played = Box<dyn FnMut(&str, &Value) -> Result<Value, ApiError>>;

impl Backend {
    /// The socket this process is routing through, or `None` when it holds the
    /// store itself.
    pub(crate) fn remote_socket(&self) -> Option<&str> {
        match self {
            Backend::Local(_) => None,
            #[cfg(test)]
            Backend::Played(_) => None,
            Backend::Remote { socket, .. } => Some(socket.as_str()),
        }
    }
}

impl Backend {
    /// Route one method+params to the core dispatch, locally or via the daemon.
    pub(crate) fn call(&mut self, method: &str, params: &Value) -> Result<Value, ApiError> {
        match self {
            Backend::Local(engine) => dispatch(engine, method, params),
            #[cfg(test)]
            Backend::Played(answer) => answer(method, params),
            Backend::Remote { conn, .. } => {
                let mut env = conn
                    .request(method, params)
                    .map_err(|e| ApiError::internal(format!("daemon transport error: {e}")))?;
                if env.get("ok") == Some(&Value::Bool(true)) {
                    // Taken, not cloned: the envelope is owned and about to be
                    // dropped, and for `store.export` through a daemon the
                    // clone was a full copy of the entire store document.
                    Ok(env
                        .as_object_mut()
                        .and_then(|o| o.remove("result"))
                        .unwrap_or(Value::Null))
                } else {
                    Err(api_error_from_env(&env))
                }
            }
        }
    }
}

/// Reconstruct a typed [`ApiError`] from a daemon error-response envelope, so a
/// routed command yields the same exit code + message as the in-process path.
pub(crate) fn api_error_from_env(env: &Value) -> ApiError {
    let body = env.get("error");
    let code = match body.and_then(|b| b.get("code")).and_then(Value::as_str) {
        Some("not_found") => ErrorCode::NotFound,
        Some("conflict") => ErrorCode::Conflict,
        Some("unsupported_version") => ErrorCode::UnsupportedVersion,
        Some("internal") => ErrorCode::Internal,
        _ => ErrorCode::BadRequest,
    };
    let message = body
        .and_then(|b| b.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("daemon error")
        .to_string();
    let data = body.and_then(|b| b.get("data")).cloned();
    ApiError::new(code, message, data)
}
