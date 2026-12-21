//! The text a host may put before its model: the workflow (D141), packed with
//! the project's standing rulings (D252), sent as `initialize`'s
//! `instructions` and again as the `session` prompt (D306).

use serde_json::{json, Value};

use super::{McpServer, Scope};
use crate::dispatch::dispatch;
use crate::engine::Engine;

/// The server-level workflow a host may inject into the agent's system prompt,
/// scope-aware (D141).
///
/// `tools/list` tells a host what an agent CAN call and nothing in the protocol
/// tells it WHEN: a tool description is read only once a caller has already
/// decided to call that tool, which is too late for "search before you decide".
/// `initialize`'s `instructions` is the one in-band place a cross-tool loop
/// fits, and until it carried one the loop had to be pasted into a per-client
/// instructions file that does not travel between clients.
///
/// The read variant is not the write text shortened. Under [`Scope::Read`] the
/// write tools are absent from `tools/list` entirely, so naming one here would
/// aim the agent at a tool it will be refused — and the refusal would be the
/// first it hears of the scope. It states the scope instead, and says what to
/// do with what it cannot store. Shared paragraphs are one literal each so the
/// two variants cannot drift into disagreeing about the same advice.
pub fn instructions(scope: Scope) -> String {
    const INTRO: &str = "tasqx is this workspace's organiser: its backlog and long-term memory. \
        Use it instead of an in-conversation todo list or a memory file.";

    const SEARCH: &str = "Search first: call tasqx_search_memory before resuming work, choosing \
        between designs, touching a convention-bearing file, or asserting how this project does \
        something. Try a second wording before concluding nothing is there.";

    const TRACK: &str = "Track multi-step work, anything that could outlive this session, as \
        tasks; pick with tasqx_next, or tasqx_list_tasks and the filter `@working`. Per task: \
        tasqx_get_task with brief: true, tasqx_start_task (claim: true beside other agents), do \
        the work, then tasqx_complete_task naming in checks_passed what you proved and in \
        annotation what was decided and delivered.";

    const WRITE_BACK: &str = "Only annotation bodies are indexed, never titles: name files and \
        symbols in them. Record a settled decision or an unwritten convention with \
        tasqx_memory action add: the ruling first, the why under it. Store a correction the user gives \
        you the moment it lands, as a standing doc (standing: true).";

    const READ_ONLY: &str = "This server is read-only: no write tool is listed. Say so once, keep \
        searching, and put what you would have stored (decisions and their reasons, outcomes, \
        conventions) into your reply rather than dropping it. The operator grants writes by \
        relaunching with `tasqx mcp serve --scope write`.";

    const SEED: &str = "An empty store is unseeded: ask the user to run `tasqx memory import \
        <docs-dir>`. The CLI is `tasqx <verb>`; a bare `tasqx` hangs a tool call.";

    let mut parts = vec![INTRO, SEARCH];
    if scope.allows_write() {
        parts.push(TRACK);
        parts.push(WRITE_BACK);
    } else {
        parts.push(READ_ONLY);
    }
    parts.push(SEED);
    parts.join("\n\n")
}

/// The byte bound of the WHOLE `initialize` `instructions` string (D252):
/// rulings header, entries, footer, the freshness line and the D141 text.
/// The client truncates the string it is sent (Claude Code, at about 3,050
/// characters), so a bound on the rulings section alone bounded nothing. A
/// conservative first value, not a known client limit.
pub const MCP_INSTRUCTIONS_CAP: usize = 2_800;

/// What [`handshake_instructions`] packed: the string and how it was made, so a
/// diagnostic reads the packer's own result and never estimates a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeInstructions {
    /// The complete `instructions` string.
    pub text: String,
    /// Standing rulings listed (title at least).
    pub shown: usize,
    /// Of those, the ones that carry their gist.
    pub gist: usize,
    /// Standing rulings left out, named by the footer.
    pub omitted: usize,
    /// `text.len()`, in bytes.
    pub bytes: usize,
}

/// The `memory.rulings` params that pack the rulings for a handshake (D252,
/// D332): the caller's directory, and the bytes [`MCP_INSTRUCTIONS_CAP`]
/// leaves once the freshness line `refresh`, the D141 text and the blank line
/// before them are reserved. A directory that is not UTF-8 cannot be named in
/// JSON and is left out.
pub fn handshake_rulings_params(
    workdir: Option<&std::path::Path>,
    scope: Scope,
    refresh: Option<&str>,
) -> Value {
    let room = MCP_INSTRUCTIONS_CAP.saturating_sub(handshake_tail(scope, refresh).len() + 2);
    json!({ "workdir": workdir_param(workdir), "max_bytes": room })
}

/// `workdir` as a JSON param, or `None` when JSON cannot name it.
fn workdir_param(workdir: Option<&std::path::Path>) -> Option<&str> {
    workdir
        .and_then(std::path::Path::to_str)
        .filter(|d| !d.is_empty())
}

/// What follows the rulings in the handshake: the freshness line `refresh`,
/// then the D141 text.
fn handshake_tail(scope: Scope, refresh: Option<&str>) -> String {
    match refresh {
        Some(line) => format!("{line}\n\n{}", instructions(scope)),
        None => instructions(scope),
    }
}

/// The complete `initialize` `instructions` string, bounded by
/// [`MCP_INSTRUCTIONS_CAP`] (D252), from the `memory.rulings` answer to
/// [`handshake_rulings_params`]: the standing rulings first, then the
/// freshness line `refresh` and the D141 text, so a client that cuts the tail
/// eats generic guidance, never a rule. It takes the answer, not an engine,
/// so a caller can read the rulings through a daemon (D332).
pub fn handshake_from_rulings(
    rulings: &Value,
    scope: Scope,
    refresh: Option<&str>,
) -> HandshakeInstructions {
    let tail = handshake_tail(scope, refresh);
    let text = match rulings["section"].as_str() {
        Some(section) => format!("{section}\n\n{tail}"),
        None => tail,
    };
    let count = |key: &str| rulings[key].as_u64().unwrap_or(0) as usize;
    HandshakeInstructions {
        bytes: text.len(),
        text,
        shown: count("shown"),
        gist: count("gist"),
        omitted: count("omitted"),
    }
}

/// [`handshake_from_rulings`] over `engine`: `memory.rulings` read through
/// [`dispatch`], as every other client reads it (D332).
pub fn handshake_instructions(
    engine: &Engine,
    workdir: Option<&std::path::Path>,
    scope: Scope,
    refresh: Option<&str>,
) -> Result<HandshakeInstructions, crate::error::ApiError> {
    let params = handshake_rulings_params(workdir, scope, refresh);
    let rulings = dispatch(engine, "memory.rulings", &params)?;
    Ok(handshake_from_rulings(&rulings, scope, refresh))
}

/// D306: the one prompt, named so a host's slash command reads as what it
/// loads (Claude Code shows it as `/mcp__tasqx__session`).
pub(super) const SESSION_PROMPT: &str = "session";

const SESSION_PROMPT_DESCRIPTION: &str = "How to work with tasqx here, and this project's \
    standing rulings: the initialize instructions, for a host that does not show them.";

pub(super) fn session_prompt_entry() -> Value {
    json!({
        "name": SESSION_PROMPT,
        "title": "tasqx session",
        "description": SESSION_PROMPT_DESCRIPTION,
    })
}

impl McpServer<'_> {
    /// The handshake string as it stands now: D252's packing from this
    /// session's workdir and scope, or D141's text alone if packing fails.
    pub(super) fn packed_instructions(&self, refresh: Option<&str>) -> String {
        handshake_instructions(self.engine, self.workdir().as_deref(), self.scope, refresh)
            .map_or_else(|_| instructions(self.scope), |h| h.text)
    }

    /// D306: the `session` prompt, the handshake string packed afresh (a
    /// ruling stored since `initialize` is in it) with the session sweep's
    /// freshness line, so its text is what `tasqx mcp instructions` prints.
    pub(super) fn session_prompt(&self) -> Value {
        let refresh = self.refresh_line.borrow().clone();
        json!({
            "description": SESSION_PROMPT_DESCRIPTION,
            "messages": [{
                "role": "user",
                "content": { "type": "text", "text": self.packed_instructions(refresh.as_deref()) }
            }]
        })
    }

    /// The standing-rulings section (#96, D157) as `memory.rulings` packs it
    /// without a `max_bytes`, or `None` when there is nothing to show. A
    /// caller that knows its task passes the task's ref (D246).
    pub fn rulings_section(
        engine: &Engine,
        workdir: Option<&std::path::Path>,
        task: Option<&Value>,
    ) -> Result<Option<String>, crate::error::ApiError> {
        let params = json!({ "workdir": workdir_param(workdir), "ref": task });
        let answer = dispatch(engine, "memory.rulings", &params)?;
        Ok(answer["section"].as_str().map(str::to_string))
    }
}
