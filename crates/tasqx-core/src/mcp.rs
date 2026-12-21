//! Bundled MCP (Model Context Protocol) server — a thin client of the Engine
//! (DESIGN.md §7, §12-D7).
//!
//! This layer holds **no** task logic. It (a) parses one JSON-RPC 2.0 message,
//! (b) maps a tool name + arguments onto an existing core dispatch method,
//! (c) calls the in-process [`dispatch`](crate::dispatch::dispatch) table, and (d) wraps the response as an
//! MCP `tools/call` result. The AI surface is `tasqx api` with a schema — the
//! same [`Engine`] and the same envelopes a human `tasqx` invocation runs.
//!
//! The heart is [`McpServer::handle_message`]: a pure function taking a JSON-RPC
//! message [`Value`] and returning an optional response [`Value`] (`None` for
//! notifications). A tiny stdio loop in the CLI wraps it for real transport;
//! tests drive it directly, no piping required.
//!
//! Transport (per the MCP stdio spec): newline-delimited JSON, one JSON object
//! per line, on stdin/stdout. Logs go to stderr only.

use serde_json::Value;

use crate::engine::Engine;
use roots::ROOTS_REPLY_DEADLINE;

mod addenda;
mod answer;
mod budget;
mod call;
mod cut_body;
mod defaults;
mod echo;
mod error_text;
mod exposure;
mod fit_brief;
mod fit_list;
mod fit_task;
mod freshness;
mod handshake;
mod instructions;
mod jsonrpc;
mod limits;
mod listing;
mod narrow;
mod prepare;
mod present;
mod ripwire;
mod roots;
mod roster;
mod schema;
mod scope;
mod server_args;
mod spec;
mod tool_docs;
mod tools;

#[cfg(test)]
mod tests;

pub use crate::engine::STANDING_RULINGS_BUDGET;
pub use exposure::unexposed_methods;
pub use freshness::refresh_line;
pub use handshake::PROTOCOL_VERSION;
pub use instructions::{
    handshake_from_rulings, handshake_instructions, handshake_rulings_params, instructions,
    HandshakeInstructions, MCP_INSTRUCTIONS_CAP,
};
pub use listing::{legacy_tool_names, tool_roster};
pub use ripwire::ripwire_on_path;
pub use scope::{Profile, Scope};
pub use tool_docs::{tool_docs, ActionDoc, ToolDoc};

/// A long-lived MCP session over one [`Engine`], fenced to one [`Scope`]. It is
/// a pure message mapper — all state of record lives in the engine's store.
pub struct McpServer<'e> {
    engine: &'e Engine,
    scope: Scope,
    /// `clientInfo` from the `initialize` handshake, kept so lifecycle calls
    /// can be stamped with the calling tool (#12). `RefCell` rather than
    /// `&mut self`: the stdio loop is single-threaded, and a signature change
    /// would ripple through the CLI loop and every test call site for what is
    /// one late-bound field of per-process session state — not state of
    /// record, which stays in the store.
    client_info: std::cell::RefCell<Option<Value>>,
    /// D140: this connection's identity, minted once per `tasqx mcp serve`
    /// process and injected on `task.start` the way `client` is.
    ///
    /// It answers "is this the same client that started the other timer", and
    /// nothing else — not who that client is. tasqx cannot authenticate a
    /// caller (§7 says so of `--scope` in as many words), but each serve is its
    /// own process with its own handshake, so telling two connections apart is
    /// a question the store CAN answer.
    ///
    /// Deliberately not minted by the CLI: a one-shot `tasqx start` is a fresh
    /// process every time, so a CLI-minted id would make a person at a shell a
    /// different actor on every command and refuse them their own auto-stop.
    /// Absent is the right value there, and absent means "behave as before".
    connection_id: String,
    /// How the rendered detail view writes time. Session state, fixed at
    /// construction: the CLI resolves the setting once per process, and a value
    /// that could change mid-session would mean two `get_task` calls in one
    /// conversation disagreeing about the same task.
    time_format: crate::markdown::TimeFormat,
    /// The directory the session was launched in, which names its project
    /// for the standing rulings `initialize` appends (#96, D157). `None`
    /// infers from the default project alone. D314: replaced by the client's
    /// first root when the launch directory is in no git checkout.
    workdir: std::cell::RefCell<Option<std::path::PathBuf>>,
    /// D314: the launch directory, kept apart from `workdir` so a root list
    /// that comes back empty puts it back.
    launch_dir: Option<std::path::PathBuf>,
    /// D238: the `status` a `task.add` arriving here takes when it names none
    /// (`mcp.add_status`). `None` leaves the engine's default, `pending`.
    add_status: Option<String>,
    /// D291: also list the earlier tool names, marked deprecated. They are
    /// callable either way.
    legacy_tools: bool,
    /// D291: which of the roster's tools `tools/list` names.
    profile: Profile,
    /// D306: the freshness line (D180) of the session's one sweep, which D314
    /// runs at the first tool or prompt call; the `session` prompt repeats it rather than
    /// running the sweep a second time.
    refresh_line: std::cell::RefCell<Option<String>>,
    /// D309: the revision `initialize` settled on, [`PROTOCOL_VERSION`] until
    /// then. It decides what a batch gets and how an unread `id` is spelt.
    protocol: std::cell::Cell<&'static str>,
    /// Whether `initialize` has been answered. It is answered once: a repeat
    /// would rewrite `protocol`, and with it the framing, mid-session.
    initialized: std::cell::Cell<bool>,
    /// D314: whether the client advertised the `roots` capability.
    client_roots: std::cell::Cell<bool>,
    /// D314: whether this session takes its workdir from the client's roots,
    /// settled on `notifications/initialized`.
    roots_mode: std::cell::Cell<bool>,
    /// D314: the `id` of the `roots/list` request awaiting its reply, and
    /// the instant it expires.
    pending_roots: std::cell::RefCell<Option<(Value, std::time::Instant)>>,
    /// D314: how long a `roots/list` request waits for its reply.
    roots_deadline: std::time::Duration,
    /// D314: how many requests this server has sent the client, for their ids.
    sent_requests: std::cell::Cell<u64>,
    /// D314: messages for the client that no request answers, written by the
    /// stdio loop after the reply it is sending.
    outbox: std::cell::RefCell<Vec<Value>>,
    /// D314: whether the session's one memory-freshness sweep has run.
    swept: std::cell::Cell<bool>,
}

impl<'e> McpServer<'e> {
    /// Bind a session to one engine and one scope. The scope is fixed for the
    /// life of the server — there is no per-message elevation, which is what
    /// makes "a read-only process" a property of the process rather than of
    /// every individual handler remembering to check.
    pub fn new(engine: &'e Engine, scope: Scope) -> Self {
        McpServer {
            engine,
            scope,
            client_info: std::cell::RefCell::new(None),
            connection_id: format!("mcp:{}", crate::clock::uuid_v7()),
            time_format: crate::markdown::TimeFormat::Both,
            workdir: std::cell::RefCell::new(None),
            launch_dir: None,
            add_status: None,
            legacy_tools: false,
            profile: Profile::Full,
            refresh_line: std::cell::RefCell::new(None),
            protocol: std::cell::Cell::new(PROTOCOL_VERSION),
            initialized: std::cell::Cell::new(false),
            client_roots: std::cell::Cell::new(false),
            roots_mode: std::cell::Cell::new(false),
            pending_roots: std::cell::RefCell::new(None),
            roots_deadline: ROOTS_REPLY_DEADLINE,
            sent_requests: std::cell::Cell::new(0),
            outbox: std::cell::RefCell::new(Vec::new()),
            swept: std::cell::Cell::new(false),
        }
    }

    /// D291: list the earlier tool names too, each description led by the
    /// call that replaces it, for a host whose prompts still name them.
    pub fn with_legacy_tools(mut self, on: bool) -> Self {
        self.legacy_tools = on;
        self
    }

    /// D291: list only the core tools (`--tools core`).
    pub fn with_profile(mut self, profile: Profile) -> Self {
        self.profile = profile;
        self
    }

    /// D238: file every `task.add` this session makes without a `status` of
    /// its own under `status` (`mcp.add_status`): `triage` holds agent
    /// proposals out of `@working` until a person accepts them. `pending`, the
    /// default, sends nothing and leaves the engine's own default in force.
    pub fn with_add_status(mut self, status: &str) -> Self {
        self.add_status = (status != "pending").then(|| status.to_string());
        self
    }

    /// Set the working directory whose ancestors name the session's project
    /// for the standing rulings `initialize` appends (#96, D157). A builder
    /// for the reason [`McpServer::with_time_format`] is one.
    pub fn with_workdir(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.launch_dir.clone_from(&dir);
        *self.workdir.borrow_mut() = dir;
        self
    }

    /// D314: how long a `roots/list` request waits for its reply before the
    /// server stops waiting and ignores a late answer.
    pub fn with_roots_reply_deadline(mut self, deadline: std::time::Duration) -> Self {
        self.roots_deadline = deadline;
        self
    }

    /// The directory that names this session's project: the launch
    /// directory, or the client's first root (D314).
    fn workdir(&self) -> Option<std::path::PathBuf> {
        self.workdir.borrow().clone()
    }

    /// D314: the messages this server sends the client unprompted — a
    /// `roots/list` request — drained, for the stdio loop to write after the
    /// reply it is sending.
    pub fn take_outgoing(&self) -> Vec<Value> {
        std::mem::take(&mut *self.outbox.borrow_mut())
    }

    /// Choose how the detail view writes time. A builder rather than a third
    /// parameter on [`McpServer::new`]: only `run_mcp_serve` has a setting to
    /// supply, and widening `new` would edit every call site in the test suite
    /// to pass the default back in.
    pub fn with_time_format(mut self, time: crate::markdown::TimeFormat) -> Self {
        self.time_format = time;
        self
    }

    /// The scope this session was created with.
    pub fn scope(&self) -> Scope {
        self.scope
    }
}
