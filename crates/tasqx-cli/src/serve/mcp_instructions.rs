//! `tasqx mcp instructions`: the handshake text for this directory, and what
//! did not fit in it.

use serde_json::json;
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::CmdOutcome;

use super::mcp::scope_of;

/// D253: the handshake string for the current directory and the packer's own
/// counts, read through `be` like every other read (D204, D332). The freshness
/// line comes from a dry sweep (a diagnostic never writes) and says "would be
/// refreshed": the docs are packed as stored, before that refresh.
pub(crate) fn mcp_instructions(be: &mut Backend, scope: &str) -> CmdOutcome {
    use tasqx_core::mcp;
    let scope = scope_of(scope);
    let workdir = std::env::current_dir().ok();
    let refresh = if scope.allows_write() {
        mcp::refresh_line(be.call("memory.refresh", &json!({ "dry_run": true })), true)
    } else {
        None
    };
    let params = mcp::handshake_rulings_params(workdir.as_deref(), scope, refresh.as_deref());
    let rulings = match be.call("memory.rulings", &params) {
        Err(e) if lacks_rulings(&e) => {
            tasqx_core::dispatch(&daemon_store(be)?, "memory.rulings", &params)?
        }
        answer => answer?,
    };
    let h = mcp::handshake_from_rulings(&rulings, scope, refresh.as_deref());
    let cap = tasqx_core::mcp::MCP_INSTRUCTIONS_CAP;
    let json = serde_json::json!({
        "instructions": h.text,
        "project": rulings["project"],
        "inference": rulings["inference"],
        "shown": h.shown, "gist": h.gist, "omitted": h.omitted,
        "bytes": h.bytes, "cap": cap,
    });
    let mut human = format!(
        "{}\n{} rulings: {} shown, {} with gist, {} omitted \u{b7} {} / {cap} bytes\n",
        h.text.trim_end_matches('\n'),
        h.shown + h.omitted,
        h.shown,
        h.gist,
        h.omitted,
        h.bytes
    );
    if refresh
        .as_deref()
        .is_some_and(|l| l.contains("would be refreshed"))
    {
        human.push_str("note: docs are shown as stored, before that refresh.\n");
    }
    Ok((json, human))
}

/// A daemon from before D332 answers `memory.rulings` as an unknown method.
fn lacks_rulings(e: &ApiError) -> bool {
    e.code == tasqx_core::ErrorCode::BadRequest
        && e.message.starts_with("unknown method: memory.rulings")
}

/// The daemon's own store opened here, for a method the daemon is too old to
/// answer. The store is the daemon's: it is opened for reading only, so a
/// missing one is an error and nothing is created or migrated (D332). A daemon
/// that cannot name its store is refused: any other file could hold another
/// workspace's rulings.
fn daemon_store(be: &mut Backend) -> Result<tasqx_core::Engine, ApiError> {
    let named = be.call("core.capabilities", &json!({}))?;
    match named["store"].as_str() {
        Some(store) => tasqx_core::Engine::open_read_only(store),
        None => Err(ApiError::bad_request(
            "the daemon is too old to answer memory.rulings and cannot name its store; restart \
             it, or pass --no-daemon to read the local store",
        )),
    }
}
