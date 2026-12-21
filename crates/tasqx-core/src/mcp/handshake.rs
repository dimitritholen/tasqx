//! The `initialize` handshake: the protocol revisions this server speaks and
//! what it answers.

use serde_json::{json, Value};

use super::McpServer;

/// MCP protocol revision this server implements by default (the `initialize`
/// handshake reports it when it cannot honor the client's request): the
/// newest revision that has a handshake (D309).
pub const PROTOCOL_VERSION: &str = "2025-11-25";

/// Protocol revisions this server can speak. On `initialize` the server echoes
/// the client's requested `protocolVersion` when it appears here (negotiation),
/// otherwise it falls back to [`PROTOCOL_VERSION`]. Newest first.
///
/// D309: every one of them opens with `initialize`. The spec's current
/// revision, 2026-07-28, drops the handshake for per-request `_meta` and
/// `server/discover`, so it cannot be negotiated here; a client that speaks it
/// probes with `server/discover`, gets `-32601`, and falls back to these.
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Server identity reported in `initialize` → `serverInfo.name`.
const SERVER_NAME: &str = "tasqx";

impl McpServer<'_> {
    pub(super) fn initialize_result(&self, params: &Value) -> Value {
        // #12: remember who is talking. clientInfo arrives exactly once, here,
        // and each MCP client spawns its own `tasqx mcp serve` process, so the
        // field is per-session by construction. `fill_identity_and_caps`
        // injects it into task.start/task.done calls; it is never persisted on
        // its own — per-task attribution belongs in those events, not in memory.
        if let Some(info) = params.get("clientInfo") {
            *self.client_info.borrow_mut() = Some(info.clone());
        }
        // Negotiate: if the client asked for a revision we speak, echo it back;
        // otherwise report our own supported default (spec-compliant either way).
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = requested
            .and_then(|r| SUPPORTED_PROTOCOL_VERSIONS.iter().find(|v| **v == r))
            .copied()
            .unwrap_or(PROTOCOL_VERSION);
        self.protocol.set(version);
        self.initialized.set(true);
        self.client_roots.set(
            params["capabilities"]
                .get("roots")
                .is_some_and(Value::is_object),
        );
        // D252: the standing rulings (D157) first and the whole string
        // bounded, then D141's scope-aware text. A packing failure falls back
        // to D141's text alone: the handshake never fails on account of
        // rulings. D314: no freshness line, because the sweep that writes it
        // runs after this reply, on `notifications/initialized`.
        let instructions = self.packed_instructions(None);
        json!({
            "protocolVersion": version,
            // D306: `prompts` carries the same string for a host that drops
            // `instructions`.
            "capabilities": { "tools": {}, "prompts": {} },
            "serverInfo": {
                "name": SERVER_NAME,
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": instructions,
        })
    }
}
