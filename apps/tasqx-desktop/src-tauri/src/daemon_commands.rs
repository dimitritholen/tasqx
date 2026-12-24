//! The `daemon_*` commands: the frontend's side of the connection.

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::address::socket_from_env;
use crate::connection::{close_connection, connect, reserve, send, Daemon};
use crate::events::Webview;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInfo {
    /// The address actually used, after defaulting.
    socket: String,
    /// The daemon runs as the user of this app (D383).
    same_user: bool,
}

/// `$TASQX_SOCK` if non-empty, else the platform default.
#[tauri::command]
pub(crate) fn daemon_default_socket() -> String {
    socket_from_env(std::env::var("TASQX_SOCK").ok().as_deref())
}

/// Drop any live connection and answer the attempt a `daemon_connect` may
/// claim. A plain command, so it runs on the main thread in order with
/// `daemon_disconnect` and every other reservation: the order of the
/// requests, not of the opens, decides which connect wins.
#[tauri::command]
pub(crate) fn daemon_reserve(daemon: State<'_, Arc<Daemon>>) -> u64 {
    reserve(&daemon)
}

/// Open the connection `attempt` reserved, and start its reader and writer
/// threads; every event it emits carries `attempt`. Answers `connect
/// superseded` once a later reservation or a disconnect has overtaken it.
/// `async`: Tauri runs a plain command on the main thread, and the open can
/// wait seconds for a busy pipe.
#[tauri::command(async)]
pub(crate) fn daemon_connect(
    app: AppHandle,
    daemon: State<'_, Arc<Daemon>>,
    socket: Option<String>,
    attempt: u64,
) -> Result<ConnectInfo, String> {
    let socket = match socket {
        Some(s) if !s.is_empty() => s,
        _ => daemon_default_socket(),
    };
    let same_user = connect(&daemon, Webview { app, attempt }, attempt, &socket)?;
    Ok(ConnectInfo { socket, same_user })
}

/// Queue one newline-terminated frame. Deliberately not `async`: an async
/// command runs on a thread pool, which could reorder frames the client sends
/// without waiting; the writer thread does the blocking part.
#[tauri::command]
pub(crate) fn daemon_send(daemon: State<'_, Arc<Daemon>>, line: String) -> Result<(), String> {
    send(&daemon, line)
}

#[tauri::command]
pub(crate) fn daemon_disconnect(daemon: State<'_, Arc<Daemon>>) -> Result<(), String> {
    close_connection(&daemon);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names that `Connected` in src/api/transport.ts reads.
    #[test]
    fn a_connect_answers_the_page_in_its_own_names() {
        let info = ConnectInfo {
            socket: "s".to_string(),
            same_user: true,
        };
        assert_eq!(
            serde_json::to_value(info).unwrap(),
            serde_json::json!({ "socket": "s", "sameUser": true })
        );
    }
}
