//! `tasqx api`: one JSON envelope in on stdin, one out on stdout.

use std::io::{IsTerminal, Read};
use std::process::exit;

use serde_json::{json, Value};
use tasqx_core::handle_envelope;

use crate::backend::{api_error_from_env, open_engine};
use crate::emit;

use super::ambient_socket::note_ambient_socket_if_unused;

/// #228.6: typed bare on a terminal, `tasqx api` used to sit with no prompt
/// and no output — the process was waiting on `read_to_string`, but nothing
/// on screen said so, so it read exactly like a hang. Every other
/// terminal-sensitive verb says so (`dashboard`'s refusal, `config edit`'s
/// "needs an interactive terminal"); this is the same courtesy for the one
/// verb whose own `--help` EXAMPLE is a heredoc.
const API_TTY_HINT: &str =
    "reading one JSON request envelope from stdin; Ctrl-D to send, Ctrl-C to quit";

/// Testable seam for the tty check below: a pure function of the one fact
/// that decides it, the way `dashboard_refusal` takes its terminal facts as
/// plain booleans rather than reading `is_terminal()` itself.
fn api_stdin_hint(stdin_is_tty: bool) -> Option<&'static str> {
    stdin_is_tty.then_some(API_TTY_HINT)
}

/// The stdio one-shot transport.
///
/// Reads the envelope BEFORE opening the store, on purpose: opening the
/// store first meant a store-open failure fired before the request had even
/// been read, so the one response shape a multiplexed caller most needs to
/// correlate — the one that fires when the whole store is unreachable — was
/// also the one that could never carry the request `id`.
pub(crate) fn run_api() {
    note_ambient_socket_if_unused("api");

    if let Some(hint) = api_stdin_hint(std::io::stdin().is_terminal()) {
        eprintln!("{hint}");
    }

    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        let env = json!({
            "tasqx": "1", "ok": false,
            "error": { "code": "bad_request", "message": "could not read stdin" }
        });
        emit(&format!("{env}\n"));
        exit(2);
    }

    let engine = match open_engine() {
        Ok(e) => e,
        Err(e) => {
            let id = tasqx_core::dispatch::peek_envelope_id(&input);
            let env = tasqx_core::dispatch::error_envelope(id, &e);
            emit(&format!("{env}\n"));
            exit(e.exit_code());
        }
    };

    let response = handle_envelope(&engine, &input);
    // The manual (`tasqx manual json-api`) promises "exit codes mirror the
    // error model: 0 ok, 2 bad_request, 4 not_found, 5 conflict" — the same
    // mapping every CLI verb already applies to its `ApiError`. Before this,
    // `run_api` printed the envelope and fell off the end, so the process's
    // own exit code stayed 0 regardless of `ok`, and a `set -e` wrapper or a
    // `tasqx api ... || rollback` around a refused write saw success (#169).
    // `api_error_from_env` is the same reconstruction the daemon-routed path
    // already uses to turn an error envelope back into an `ApiError`, so this
    // reuses it rather than re-deriving the code->exit table a second time.
    let code = if response.get("ok") == Some(&Value::Bool(true)) {
        0
    } else {
        api_error_from_env(&response).exit_code()
    };
    emit(&format!(
        "{}\n",
        serde_json::to_string(&response).unwrap_or_default()
    ));
    exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #228.6: `tasqx api` on a bare terminal used to give no prompt and no
    /// output while it blocked on `read_to_string` — indistinguishable from a
    /// hang. Piped stdin (the documented, scripted usage) must stay exactly
    /// as quiet as before: the hint is for the interactive case only.
    #[test]
    fn the_stdin_hint_fires_only_on_a_real_terminal() {
        assert_eq!(api_stdin_hint(false), None, "piped stdin must stay silent");
        assert_eq!(api_stdin_hint(true), Some(API_TTY_HINT));
    }
}
