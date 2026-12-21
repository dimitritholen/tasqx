//! Bundled MCP (Model Context Protocol) server — a thin client of the Engine
//! (DESIGN.md §7, §12-D7).
//!
//! This layer holds **no** task logic. It (a) parses one JSON-RPC 2.0 message,
//! (b) maps a tool name + arguments onto an existing core dispatch method,
//! (c) calls the in-process [`dispatch`] table, and (d) wraps the response as an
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

use std::sync::LazyLock;

use serde_json::{json, Map, Value};

use crate::dispatch::dispatch;
use crate::engine::{shell_quote, Engine};

mod roster;
mod tools;

/// Which tools `tools/list` names (D291). A profile is a listing, not a
/// fence: every tool stays callable under either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    /// Every tool of the roster.
    #[default]
    Full,
    /// The tools an agent's task loop uses, for a host that pays for
    /// `tools/list` on every prompt.
    Core,
}

impl Profile {
    /// Parse an operator's `--tools` value.
    pub fn parse(s: &str) -> Option<Profile> {
        match s {
            "full" => Some(Profile::Full),
            "core" => Some(Profile::Core),
            _ => None,
        }
    }
}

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
pub(crate) const SERVER_NAME: &str = "tasqx";

/// The capability scope an operator selects for one local stdio server process.
/// This is process configuration, not authentication: `Read` rejects write
/// tools and `Write` permits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Read-only: the five read tools (`tasqx_list_*`, `get_task`, `summary`,
    /// `search_memory`). Write tools are refused with an `isError` result.
    Read,
    /// Full access: every tool.
    Write,
}

impl Scope {
    /// The scope name as an operator writes it on the command line and as
    /// `initialize` reports it back.
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Write => "write",
        }
    }

    /// Whether this scope may invoke a write (destructive) tool.
    pub fn allows_write(self) -> bool {
        matches!(self, Scope::Write)
    }
}

/// One exposed MCP tool: its name, the core method it maps onto 1:1, whether it
/// is a write (destructive) tool, a model-facing description, and its
/// JSON-Schema `inputSchema`.
/// The arguments as they will be dispatched, plus the transport decisions
/// taken while rewriting them — the facts `present` needs to fit the answer.
struct PreparedCall {
    args: Value,
    /// Whether the `task.get`/`task.brief` answer carries the machine block
    /// beside the rendered view. False unless the caller said otherwise
    /// (D151): the model reads the view, and the JSON is the same result
    /// again. It also decides what the budget spends first and whether an
    /// over-budget answer explains itself (D49/D66).
    include_json: bool,
    /// D146: which rendering the one rendered block is spelled in.
    view: View,
    /// Whether the `annotation.add` answer echoes the stored body back
    /// (D72/D75's default) or a `body_bytes` length in its place.
    include_body: bool,
    /// Whether a memory hit carries the bm25 `rank` it was ranked by (D154).
    /// False unless the caller said otherwise: `hits` arrives sorted
    /// best-first, so the float restates the order it is printed in.
    include_rank: bool,
    /// Whether a `memory.list` row is the engine's own (D154). False unless
    /// the caller said otherwise, in which case the row is narrowed to the
    /// four fields that identify a doc — the same narrowing
    /// `fields_defaulted_by_us` performs one tool over, with no `fields` param
    /// on the method to express it as.
    include_preview: bool,
    /// Whether THIS transport supplied the `task.list` projection (D152).
    /// When it did — and only then — a null-valued key is dropped from every
    /// row on the way out, because a default row nobody asked for should not
    /// spend bytes saying a field is unset.
    fields_defaulted_by_us: bool,
    /// Whether `tasqx_start_timer`'s answer carries a `memory` block (D186).
    /// True unless the caller said otherwise: the whole point is that a
    /// session which never calls `task.brief` still sees it.
    include_memory: bool,
    /// Whether `tasqx_complete_task`'s answer carries the `retro` block (D222).
    /// True unless the caller said otherwise, like `include_memory`.
    include_retro: bool,
}

/// Which of a task's two human renderings the rendered block carries (D146).
///
/// Transport-only, beside `include_json` and for the same reason: the engine
/// returns one result, and this decides only how it is spelled on the way out.
/// [`View::Markdown`] is the default because the reader of a tool result is the
/// model. [`View::Card`] is for the one moment it is not — an agent handing the
/// task to a PERSON, where a fixed-geometry box survives being pasted into a
/// chat reply or a pull request and a markdown table reflows into the prose
/// around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    /// `markdown::task_detail` / `markdown::task_brief` — the table views, and
    /// what a caller that says nothing has always got.
    Markdown,
    /// D146's 72-column box card, inside a `text` fence.
    Card,
}

/// What `dispatch` hands back, named so the prepare/dispatch/present seam
/// reads as the pipeline it is.
type DispatchOutcome = Result<Value, crate::error::ApiError>;

struct ToolSpec {
    name: &'static str,
    method: &'static str,
    write: bool,
    /// Whether this call can destroy or overwrite information the store
    /// already holds — the MCP `destructiveHint`, and the thing a host's
    /// confirmation policy keys off (§7, D64).
    ///
    /// It is a per-tool fact and not `write` restated. Derived from the write
    /// flag it said the same thing twice and therefore said nothing: creating
    /// a task, appending an annotation and opening a timer carried the label
    /// reserved for permanently deleting a memory doc, so an operator gating
    /// on it gated all fourteen writes or none, and turned the gate off.
    destructive: bool,
    /// Whether repeating the call with identical arguments leaves the store in
    /// the state one call left it in — the MCP `idempotentHint`.
    ///
    /// A refusal is not an effect: `tasqx_stop_timer` on an already-stopped
    /// task conflicts and writes nothing, which is idempotent by this
    /// definition. Reads are trivially true.
    idempotent: bool,
    /// What `prepare_args` does to this tool's arguments before dispatch.
    prep: Prep,
    /// What `present` does to this tool's result after dispatch.
    present: Present,
    description: &'static str,
    schema: LazyLock<Value>,
}

/// The per-tool argument rewrites `prepare_args` performs, one field per
/// rewrite, so every row of [`TOOL_SPECS`] states which of them it takes.
struct Prep {
    /// Pin an omitted `expected_rev` to the entity's current rev.
    pin_rev: Option<RevPin>,
    /// Refuse a `body` that is a strict prefix of the stored one, read
    /// through this `tasqx_browse` action.
    refuse_cut_body: Option<CutBodyRead>,
    /// Supply the transport's page for an omitted `limit`.
    list_page: Option<ListPage>,
    /// Send this server's launch directory as `workdir`.
    session_workdir: bool,
    /// Supply [`ANNOTATION_PAGE`] for an omitted `annotations_limit`.
    annotation_page: bool,
    /// Supply this `max_body_bytes` when the caller sent none.
    body_cap: Option<u64>,
    /// Supply the session's `mcp.add_status` for an omitted `status`.
    add_status: bool,
    /// Pin `source` and `confidence` to an agent's self-report.
    pin_self_report: bool,
    /// Stamp the handshake client label into this key when the caller sent none.
    stamp_client: Option<&'static str>,
}

impl Prep {
    const NONE: Prep = Prep {
        pin_rev: None,
        refuse_cut_body: None,
        list_page: None,
        session_workdir: false,
        annotation_page: false,
        body_cap: None,
        add_status: false,
        pin_self_report: false,
        stamp_client: None,
    };
}

/// The per-tool result rewrites `present` performs, one field per rewrite,
/// so every row of [`TOOL_SPECS`] states which of them it takes.
struct Present {
    /// Drop `rank` and `score` from the hits at this JSON pointer unless the
    /// caller sent `include_rank: true`.
    strip_rank_at: Option<&'static str>,
    /// Add the [`RETRO`] block unless the caller sent `include_retro: false`.
    retro: bool,
    /// Lead with the completed task's card when the caller asked for
    /// `view: "card"`.
    closing_card: bool,
    /// Answer with this rendered view instead of the JSON result.
    render: Option<Render>,
    /// Replace the echoed annotation `body` with `body_bytes` when the caller
    /// sent `include_body: false`.
    body_opt_out: bool,
    /// Narrow each `docs` row to its four identifying keys unless the caller
    /// sent `include_preview: true`.
    narrow_docs: bool,
    /// Add the session project's rulings titles to an `@working` page.
    working_rulings: bool,
    /// Add the rulings titles of the project the new task landed in.
    created_rulings: bool,
    /// Add the task's memory half unless the caller sent
    /// `include_memory: false`.
    start_memory: bool,
    /// Cut a doc body further until the answer fits the budget (D305).
    fit_body: bool,
}

impl Present {
    const NONE: Present = Present {
        strip_rank_at: None,
        retro: false,
        closing_card: false,
        render: None,
        body_opt_out: false,
        narrow_docs: false,
        working_rulings: false,
        created_rulings: false,
        start_memory: false,
        fit_body: false,
    };
}

/// Which rendered view a tool answers with.
enum Render {
    /// `markdown::task_brief` or its card, fitted by `fit_brief_to_budget`.
    Brief,
    /// `markdown::task_next`, with no budget bisection.
    Next,
    /// `markdown::task_detail` or its card, fitted by `fit_to_budget`.
    Detail,
}

/// The read that returns a body whole, for [`Prep::refuse_cut_body`].
#[derive(Clone, Copy)]
enum CutBodyRead {
    /// `note.get`, the `get_note` action.
    Note,
    /// `memory.get`, the `get_memory` action (D305).
    Doc,
}

impl CutBodyRead {
    /// The method, the `tasqx_browse` action and the noun a refusal names.
    const fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            CutBodyRead::Note => ("note.get", "get_note", "note"),
            CutBodyRead::Doc => ("memory.get", "get_memory", "doc"),
        }
    }
}

/// Whose `_rev` an omitted `expected_rev` is pinned to.
enum RevPin {
    /// The task named by `ref`.
    Task,
    /// The doc named by `id`, read through this method.
    Doc(&'static str),
}

/// Which transport page an omitted `limit` gets.
enum ListPage {
    /// [`LIST_PAGE`] rows narrowed to [`LIST_DEFAULT_FIELDS`].
    Tasks,
    /// [`MEMORY_LIST_PAGE`] docs.
    Docs,
}

/// Render a Rust list of accepted string values as a JSON-Schema `enum` array.
///
/// Every closed value set in these schemas goes through here rather than being
/// retyped as a JSON literal. The schemas are the *only* thing an agent sees
/// before choosing an argument: a value the engine accepts but the schema omits
/// is an option the agent will never try, and a value the schema advertises but
/// the engine rejects is a call that always fails. Both used to be possible with
/// nothing going red, because the JSON enums were hand-copies of Rust lists that
/// nothing compared them against.
fn enum_of(values: impl IntoIterator<Item = &'static str>) -> Value {
    Value::Array(values.into_iter().map(|v| json!(v)).collect())
}

/// The one sentence describing what a date field takes, for every date field.
///
/// `due`, `scheduled` and `wait` all resolve through `datetime::parse_when`
/// (D33), so three separate descriptions would be three chances to advertise
/// three different grammars for one parser — and the first version did exactly
/// that, claiming RFC3339 only, which is the narrowest of the spellings the tool
/// prints in its own parse error.
const WHEN_GRAMMAR: &str = "Date grammar: \"tomorrow\", \"friday\", \"2026-07-20\", \
    \"in 3 days\", \"eom\", \"2026-07-20T17:00\" (bare clock = UTC; an offset is honoured).";

/// How many annotations `tasqx_get_task` returns when the caller names no page
/// size.
///
/// Sized against the failure it exists to prevent rather than by taste: a task
/// whose annotations had accumulated over five days of real work returned tens
/// of kilobytes and exceeded an MCP client's tool-output limit. The regression
/// test in `tests/mcp.rs` builds a history of that shape and asserts the whole
/// response against a byte budget, so this number is answerable rather than
/// merely chosen — re-run it before changing the value.
///
/// It bounds ROWS, and rows are not the unit the problem is expressed in, which
/// is why [`RESPONSE_BUDGET_BYTES`] sits beside it: the task that produced the
/// field report carried eleven enormous annotations rather than two hundred
/// small ones, so this number alone returned every one of them and bounded
/// nothing.
const ANNOTATION_PAGE: u64 = 20;

/// How many BYTES of one annotation body `tasqx_get_task`/`tasqx_brief_task`
/// carry when the caller names no `max_body_bytes` (D148).
///
/// Bytes, because [`ANNOTATION_PAGE`] bounds rows and rows were never the unit
/// the problem is expressed in — and this is the half of that sentence D63 left
/// unfinished. A page bounds how MANY notes come back and can say nothing about
/// how big ONE of them is, so [`Self::fit_to_budget`]'s floor of one whole
/// annotation was only a floor while an annotation was small. Field report:
/// task #609 holds a single 240,000-byte note, and `tasqx_get_task` answered
/// ~240 KB at every page size from 20 down to 1, ten times
/// [`RESPONSE_BUDGET_BYTES`].
///
/// 16,384 is two thirds of that budget: one capped body plus the task table,
/// the heading and the omission notice fits a view-only response, so the
/// bisection floor is now under budget by construction rather than by luck. It
/// is also comfortably above the annotations this project actually writes — the
/// ones that provoked D63 were ~6 KB — so an ordinary note is never cut.
///
/// **Writes are never capped.** `annotation.add` stores every byte it is given
/// and echoes them back (D72/D75); this is a bound on one RESPONSE, and the cut
/// is marked with the original size and the exact call that reads the note
/// whole. A write cap would silently shorten a note the caller believed was
/// stored, which is a different and much worse failure — and it would surprise
/// the CLI, which has no payload limit at all.
const ANNOTATION_BODY_CAP: u64 = 16_384;

/// How many BYTES of one note body a `tasqx_list_notes` row carries when the
/// caller names no `max_body_bytes` (D241 addendum).
///
/// [`ANNOTATION_BODY_CAP`]'s cut and marker, at a size a PAGE can afford:
/// twenty rows of 640 bytes plus their keys sit under
/// [`RESPONSE_BUDGET_BYTES`] for plain prose, where twenty bodies at 16 KB
/// would be thirteen times it. A note is quick capture, so an ordinary one
/// is never cut; one that is reads whole through `tasqx_get_note`. The page
/// is still cut to the budget behind it (D292): escaping can double a body's
/// bytes on the wire, and a larger `max_body_bytes` or `limit` multiplies
/// them.
const NOTE_LIST_BODY_CAP: u64 = 640;

/// How many tasks `tasqx_list_tasks` returns when the caller names no `limit`.
///
/// A STARTING page, not the answer: like [`ANNOTATION_PAGE`] it bounds rows,
/// and rows are not the unit a client's limit is expressed in, so the response
/// is then shrunk to fit [`RESPONSE_BUDGET_BYTES`] by bisection. Sized to be
/// generous enough that an ordinary store never notices, because the byte fit
/// is what actually holds.
///
/// The failure it exists to prevent, measured on a real store of 223 tasks:
/// `tasqx_list_tasks {}` — the first call an agent makes, and the one the
/// tool's own schema invites with "no filter means no filtering" — answered
/// **180,412 bytes** in one block, past most clients' tool-output limit, with
/// no elision and nothing saying anything had been large. This is the shape
/// D63 fixed for `task.get`; `task.list`'s worst case is bigger and grows with
/// the store rather than with one task's history.
///
/// Re-exported from [`crate::engine::task::DEFAULT_TASK_LIST_LIMIT`] rather
/// than kept as a second literal (D110): this transport's own default-insertion
/// below still exists — it is what drives [`Self::fit_list_to_budget`]'s
/// byte-shrink, which `task_list` itself has no notion of — but the NUMBER is
/// now decided once, at the engine, so the CLI and `tasqx api` share it
/// instead of falling back to "no limit" behind this transport's back.
const LIST_PAGE: u64 = crate::engine::task::DEFAULT_TASK_LIST_LIMIT;

/// How many docs `tasqx_list_memory` returns when the caller names no `limit`
/// (D154).
///
/// [`LIST_PAGE`]'s reasoning one relation over, and the same failure: an
/// omitted `limit` means EVERY doc from `offset` on at the engine, which is a
/// browse page that grows with the store. One `tasqx_list_memory {}` on the
/// real store on 2026-09-16 answered 42.7 KB for 51 docs — past
/// [`RESPONSE_BUDGET_BYTES`] by a factor of two — because each row carried a
/// 160-character `body_preview` the caller had not asked to read.
///
/// Twenty because that is what a browse page is FOR: enough to see what is in
/// the store, with `next_offset` to walk further. The row this page carries
/// is narrowed too (see [`McpServer::present`]) — a title and a source path
/// rather than a body preview, which on the store that provoked this measured
/// 7 KB for the twenty against 42.7 KB for the fifty-one — and since D292 the
/// page is cut to the budget behind it, like [`LIST_PAGE`]'s.
///
/// The bound lives here and not in `memory_list` for D63's reason: the CLI and
/// `tasqx api` have no payload limit and keep answering whole.
const MEMORY_LIST_PAGE: u64 = 20;

/// `tasqx_start_timer`'s own memory page (D186), smaller than
/// [`crate::engine::BRIEF_MEMORY_LIMIT`]'s five: a caller who only starts the
/// clock reads no task half beside it, so the whole answer has to be small
/// enough to arrive as a bonus on top of `task.start`'s own tiny result rather
/// than as its own read. Lives here, not beside `BRIEF_MEMORY_LIMIT`, because
/// unlike that constant this one has no `tasqx api`/CLI caller to share it
/// with — it is spent only inside this transport's own envelope.
const START_MEMORY_LIMIT: u64 = 3;

/// The retrospective `tasqx_complete_task` answers with (D222): the procedure a
/// model follows without any hook or skill file. Under about 1 KB because it
/// is paid on every completion; a straight-through task spends one line of it.
const RETRO: &str = "Retro, answer in one line if nothing applies (\"straight through, nothing \
to record\" is valid; then stop). 1 Did the user correct or redirect you? Each correction is \
tasqx_memory add with standing:true, unscoped if it holds in every repo, project-scoped if about \
this codebase; search first: a standing doc that already says it stays, one that contradicts it is \
retracted. 2 Goal vs delivered? 3 Rework? 4 A discovery written down nowhere? 5 Would you redo \
anything? 6 A procedure others will repeat? Route: a fact to tasqx_memory add after \
tasqx_search_memory; a prohibition named to the user as a hook candidate; a procedure to a task \
titled `skill candidate:` on its second sighting. Keep anything worth it as a `retro:` \
tasqx_annotate_task on this task. Retract: search memory for the same subject; if your new ruling \
supersedes a doc, read it with tasqx_browse get_memory, then tasqx_remove it (permanent), so two \
never contradict.";

/// How many standing-rulings titles the tiny addendum on `tasqx_list_tasks`'s
/// `@working` page and on `tasqx_add_task` carries (D186).
///
/// Titles only, not the gist [`McpServer::rulings_section`] renders at
/// `initialize`: a call that already returns a task or a page of them has no
/// room left in its own byte budget for a paragraph per doc, only for the
/// short list of what to go read.
const TASK_RULINGS_TITLES: u64 = 3;

/// The fields one `tasqx_list_tasks` row carries when the caller names none
/// (D152).
///
/// Measured, like [`LIST_PAGE`]: re-measured 2026-09-16 over 36 hours and 18
/// sessions of this repo, `tasqx_list_tasks` sent 54 KB over 19 calls and not
/// one of them passed `fields`. A single `project:tasqx @working` page was 41
/// rows of 637 bytes with 22 keys each, most of them null — every row spelled
/// `scheduled`, `wait`, `remind`, `recurrence`, `completed`, `active_since`
/// and `budget_tokens` to say nothing about any of them.
///
/// These nine are what an agent PICKING WORK reads: which task, what it is,
/// where it stands, how it ranks, whether it can be started, when it is due,
/// whose it is. Everything else is still one explicit `fields` away, and
/// `fields: []` — the engine's own "no restriction" (#76.1) — is the whole
/// row. The narrowing lives here and not in `task_list` for D63's reason: the
/// bound belongs to the transport that has a payload limit, so the CLI and
/// `tasqx api` keep answering whole rows.
const LIST_DEFAULT_FIELDS: &[&str] = &[
    "short_id", "title", "status", "priority", "urgency", "blocked", "due", "project", "tags",
];

/// The size a `tasqx_get_task` response is shrunk to fit, counting BOTH content
/// blocks — the rendered view and the JSON behind it, which D49 ships together.
///
/// Measured against the failure rather than chosen: the reported response was
/// ~58 KB and exceeded a client's tool-output limit, and its JSON half alone
/// measured ~29 KB on the live store. A budget under that half is what makes the
/// first, uninstructed call fit, which matters because a client that hard-fails
/// on an oversized result never gets to retry with a smaller page.
///
/// It is a budget, not a guarantee — but D148 closed the hole that made it
/// nearly one. The floor is still one whole annotation, and one annotation is
/// now bounded too: [`ANNOTATION_BODY_CAP`] cuts an oversized body with a
/// marker naming its real size and the call that reads it whole, so the floor
/// exceeds this number only when a caller raised `max_body_bytes` on purpose.
/// What D63 refused was an UNMARKED cut, and it was right to.
const RESPONSE_BUDGET_BYTES: usize = 24_576;

/// A date field's schema: what *this* field does, then the grammar every date
/// field shares.
///
/// The grammar stays in one place for D33's reason, and the effect clause is
/// per field for the opposite one. [`WHEN_GRAMMAR`] alone fits `due`,
/// `scheduled` and `wait` equally well, so three identical descriptions left an
/// agent no way to choose between them: an MCP client set `scheduled` to a
/// four-week review date meaning "check back then" and parked the work in
/// `backlog`, invisible to `@working` until that date, and found out only by
/// reading `status` back out of the response.
fn when_schema(effect: &str) -> Value {
    json!({ "type": "string", "description": format!("{effect} {WHEN_GRAMMAR}") })
}

/// The `max_body_bytes` property, identical on `tasqx_get_task` and
/// `tasqx_brief_task` (D148).
///
/// One function for [`WHEN_GRAMMAR`]'s reason: the two tools take the same
/// argument with the same meaning and the same default, and two hand-copies of
/// that sentence are two chances to advertise two different rules for one
/// parameter — which is how `annotations_limit`'s description came to describe
/// a budget exemption the server had stopped honouring.
fn max_body_bytes_schema() -> Value {
    json!({
        "type": "integer",
        "minimum": 0,
        "description": format!(
            "Cap each annotation body at this many BYTES in the response; default \
             {ANNOTATION_BODY_CAP}. A longer body is cut on a character boundary and marked \
             with its real size and the call that reads it whole; the store is never \
             capped (D148)."
        )
    })
}

/// The optional `expected_rev` the lifecycle tools forward (#638). Unlike
/// `tasqx_modify_task`, nothing pins it when omitted: these verbs ran
/// unconditionally before it existed, and an agent's start must not start
/// failing because a note landed in between. Type only, no description: it
/// is the board's guard, not an agent's, and `tasqx_complete_task` sits at
/// D155's per-tool byte cap; the API page describes it (`PARAM_DOCS`).
fn lifecycle_rev_schema() -> Value {
    json!({ "type": "integer" })
}

/// Schema fragment for a `ref` argument: a short_id or a full UUID.
///
/// One `type`, a string, because some function-calling hosts refuse a `type`
/// array (D292). Nothing is lost: the
/// engine reads `"609"` as short_id 609, and still takes a JSON number.
fn ref_schema() -> Value {
    json!({
        "type": "string",
        "description": "Task short_id or full UUID, e.g. \"609\"."
    })
}

/// The `properties` of `tasqx_modify_task`'s `set`, one per field
/// `task.modify` accepts, rendered from the engine's own list (D30) so a
/// client is told every key rather than two examples (D292).
fn modifiable_fields_schema() -> Value {
    let props: Map<String, Value> = Engine::MODIFIABLE_FIELDS
        .iter()
        .map(|f| {
            let ty = if *f == "budget_tokens" {
                "integer"
            } else {
                "string"
            };
            ((*f).to_string(), json!({ "type": ty }))
        })
        .collect();
    Value::Object(props)
}

/// Add the #12 correlation properties to a lifecycle tool's schema.
///
/// One function, not two hand-typed copies, because `tasqx_start_timer` and
/// `tasqx_complete_task` must describe the same three params identically
/// (D30). They are deliberately agent-visible: the schema-equality test
/// requires schema properties == PARAMS, and that is intended — an agent that
/// knows its own session id or transcript path SHOULD pass them, and `client`
/// is filled in server-side from the MCP handshake when omitted.
fn with_correlation(mut schema: Value) -> Value {
    let props = schema["properties"]
        .as_object_mut()
        .expect("tool schemas declare properties");
    props.insert(
        "session_id".to_string(),
        json!({
            "type": "string",
            "description": "Your agent-session id, recorded on this task's event for \
                token attribution."
        }),
    );
    props.insert(
        "transcript_path".to_string(),
        json!({
            "type": "string",
            "description": "Absolute path to your session transcript, recorded on the \
                same event."
        }),
    );
    props.insert(
        "client".to_string(),
        json!({
            "type": "string",
            "description": "Calling tool as \"<name> <version>\". Filled in from the \
                MCP handshake when omitted."
        }),
    );
    schema
}

/// Every dispatch method that deliberately has **no** MCP tool, and why.
///
/// The MCP surface drifted into additive-only without anybody deciding it: of
/// the methods `dispatch::PARAMS` carries, the ones that had quietly gone
/// unexposed were, with the exception of the internal ones, the corrective or
/// destructive half of a pair whose other half was reachable. An agent could
/// tag and not untag, block and not unblock, close and not reopen, write a
/// memory and not retract it. Nobody chose that; it accumulated, because
/// exposing a tool was a decision and NOT exposing one was silence.
///
/// This table is what turns the silence into a decision. `every_dispatch_method_is_exposed_or_listed_here`
/// asserts it against [`tool_specs`] in both directions, so a new method must
/// either ship a tool or land here with a reason, and an entry that stops being
/// true fails the build rather than sitting as a stale note.
///
/// A reason is not a formality. "Nobody asked for it" is a fine reason and is
/// written as such; what is not allowed is an omission with nothing beside it.
const UNEXPOSED_METHODS: &[(&str, &str)] = &[
    (
        "task.triage_list",
        "`tasqx_list_tasks` with `status:triage` already lists the inbox for an agent; the \
         filing tool and origin task this adds are for the person settling it (D238).",
    ),
    (
        "core.capabilities",
        "the MCP handshake already answers this question: `initialize` reports the protocol          revision and scope, and `tools/list` reports the surface. A second, differently          shaped capability document is a second thing to keep in sync.",
    ),
    (
        "event.list",
        "the audit log is unbounded and has no paging, so exposing it would repeat the          `task.get` mistake D63 fixed. It needs the same limit/offset treatment before it          can be a tool; no client has asked for it yet.",
    ),
    (
        "event.revert",
        "tasqx has an undo (D54) and an agent cannot reach it, which is the sharpest single          omission on this list. It stays off until the tool can show what it is about to          undo: `event.revert` acts on the last matching event, and its blast radius depends          on store state the calling agent has not read. A destructive one-shot whose effect          the caller cannot see is not a tool, it is a coin flip.",
    ),
    (
        "git.event",
        "a PR event is reported by whatever watched the PR — the land skill reading `gh pr \
         view`, a CI step, a git hook — through `tasqx git event` (D239). An agent that \
         claimed a merge would be reporting a fact it has not seen; it completes a task with \
         `tasqx_complete_task` and cites the merge as evidence.",
    ),
    (
        "graph.query",
        "an agent already reaches the graph's ends: `tasqx_search_memory` returns the docs and \
         annotations the inferred half would match, and `tasqx_get_task` returns a task's notes, \
         checks and dependencies. What `graph.query` adds over those is a LAYOUT — nodes, edges \
         and provenance to draw — and that is a desktop client's question (D160), not something \
         a model gains by reading two hundred node objects into its context.",
    ),
    (
        "link.add",
        "D160's explicit links are a curation surface: an agent proposing edges between docs, \
         tasks and decisions is exactly the noise the graph's inferred half already covers \
         without persisting anything. A link is durable and shows as fact, so it stays a human \
         act until a promotion flow exists for an agent to ask for one.",
    ),
    (
        "link.list",
        "nothing asks for it yet: an agent reaching the graph wants a node's neighbourhood with \
         labels, which is `graph.query`'s job, not a page of endpoint ids it would then have to \
         resolve one by one.",
    ),
    (
        "link.remove",
        "the corrective half of `link.add`, off for the same reason: an agent that cannot write \
         an edge has nothing of its own to retract, and deleting a human's curated link \
         unsupervised is a bigger foot-gun than the gap it closes (`token.remove`'s reasoning).",
    ),
    (
        "memory.import",
        "it takes a batch of documents read off a filesystem, and the filesystem the CLI          reads is not the one an MCP client is on. `memory.add` is the per-document tool          that does reach across the wire.",
    ),
    (
        "memory.refresh",
        "the sweep re-reads the files `memory.import` recorded on THIS machine (D180), and the \
         filesystem an MCP client is on is not that one — `memory.import`'s own reason, one \
         method over. Keeping a server's own docs fresh is the server's job, reached by \
         calling the engine, not an agent's to trigger across the wire.",
    ),
    (
        "otlp.status",
        "an operator diagnostic for a machine-local, opt-in receiver (#18) — is telemetry \
         reaching THIS daemon on THIS machine — not a fact about any task an agent is \
         working. `tasqx config store` / a CLI verb is where a human checks it (#222).",
    ),
    (
        "project.archive",
        "retiring a project is a decision about the human's workspace, not about the work.          An agent asked to tidy the project list is being asked to make that decision on          their behalf, and the CLI is where it belongs.",
    ),
    (
        "project.unarchive",
        "the other half of `project.archive`, and for the same reason: whether a project is in \
         rotation is a decision about the human's workspace (D215), and the CLI is where it \
         belongs.",
    ),
    (
        "project.use",
        "ruled out by D22: an agent has `project` on `task.add` and should name it, rather          than silently re-aiming the human's default for every later call, including the          human's own.",
    ),
    (
        "reminder.fire",
        "daemon-internal. Its `reminded` event is a dedupe key and a push surface, not a          thing a client asks for.",
    ),
    (
        "store.export",
        "an agent cannot snapshot what it just wrote, and that is a real gap — but the          payload is the whole store, which is exactly the size problem D63 and D66 spent          two rounds on. It needs a filter and a budget before it is a tool rather than a          way to blow a client's limit in one call.",
    ),
    (
        "store.import",
        "it overwrites, in bulk, from a document nobody has reviewed. The confirmation model          (§7) defers to the host's gate, and a host gate on a call whose diff nobody can see          is not a safeguard.",
    ),
    (
        "token.remove",
        "the corrective half of `token.add` (#210), kept off although its other half is \
         `tasqx_work` `add_tokens` (D167): an \
         agent that reports a wrong count fixes it by reporting the right one, and a removal an \
         agent could reach unsupervised on the ledger a lead reads for budget decisions is a \
         bigger foot-gun than the gap it closes. A human runs `tasqx api token.remove` instead.",
    ),
    (
        "tokens.recompute",
        "a maintenance pass over the whole store's attribution. It is an operator action with          a runtime proportional to history, not a step in anybody's task.",
    ),
];

/// Method params a tool PINS rather than exposes: the server fills each one in
/// and refuses it from the caller, with the reason it is not the caller's to set.
///
/// `every_tool_advertises_exactly_the_params_its_method_accepts` subtracts
/// these, so the omission is a recorded decision rather than a hidden param.
const PINNED_ARGS: &[(&str, &str, &str)] = &[
    (
        "tasqx_brief_task",
        "rulings",
        "this session already received its standing rulings in `initialize`, and a host that \
         drops them reads them from the `session` prompt (D306); the section on `task.brief` is for a caller that starts an agent, `tasqx work` (D248).",
    ),
    (
        "tasqx_brief_task",
        "workdir",
        "it only names the project for `rulings`, which this tool does not take (D248).",
    ),
    (
        "tasqx_search_memory",
        "workdir",
        "`stale_refs` is checked in the session's own checkout, the directory this server \
         was launched in; a caller-named one would point the check at any tree (D235).",
    ),
    (
        "tasqx_get_memory",
        "workdir",
        "`stale_refs` is checked in the session's own checkout, the directory this server \
         was launched in; a caller-named one would point the check at any tree (D235).",
    ),
    (
        "tasqx_add_tokens",
        "source",
        "an agent reporting its own spend is a self-report by definition; `otel` and \
         `log-parse` name tasqx mechanisms the agent is not (D167).",
    ),
    (
        "tasqx_add_tokens",
        "confidence",
        "a grade the reporter sets for itself grades nothing: an agent's count is \
         `medium`, exactly what `tasqx_complete_task` records (D50, D167).",
    ),
    (
        "tasqx_start_timer",
        "holder",
        "over MCP the claim holder and the clock's actor are one value, `actor` (D236); \
         `holder` exists for the CLI, whose `--holder` must leave the clock anonymous.",
    ),
];

/// Tool arguments this server READS AND DOES NOT FORWARD, each with the reason
/// it belongs to the transport rather than to the method.
///
/// §7's 1:1 mapping — the arguments object *is* the method's params — is what
/// makes every tool answerable from `dispatch::PARAMS`, and D64 leaned on it
/// when it declined to add a second identifying field to `tasqx_remove_memory`.
/// This narrows it rather than abandoning it: an entry here names a property of
/// the RESPONSE ENVELOPE, which is the transport's own subject and nothing the
/// engine could answer, and `check_params` would refuse it as an unknown key if
/// it were forwarded. Everything else still passes straight through.
///
/// The table exists so the narrowing cannot spread by accident. A guard asserts
/// it against the schemas in both directions, so an argument added to a schema
/// and not forwarded either lands here with an argument or reddens the build —
/// the `UNEXPOSED_METHODS` move, applied to the other end of the same seam.
const TRANSPORT_ONLY_ARGS: &[(&str, &str, &str)] = &[
    (
        "tasqx_get_task",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view.      The two blocks are the same result twice (D49), so on a task whose bulk is annotation      prose the second is that prose again — 54% of a 6.4 KB response for ONE annotation,      66% for a task read with `annotations_limit: 0`. Since D151 the default is FALSE:      the reader of a tool result is the model, which reads the view, and the duplicate is      opt-in for the script that parses it. `task.get` has no opinion on how many blocks      its answer is wrapped in.",
    ),
    (
        "tasqx_next",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view (D213). \
         Same argument and default as the brief's (D151): the reader is the model and the \
         model reads the view, so the JSON is what a script asks for. `task.next` has no opinion \
         on how its answer is wrapped.",
    ),
    (
        "tasqx_brief_task",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view.      Same argument, same reason and same default as `tasqx_get_task`'s — false since D151,      because the caller reading this is the model and the model reads the view. The two      blocks are one result twice, and a brief's second block is the larger of the pair      because it carries the neighbourhood and the memory snippets as well. `task.brief`      has no opinion on how many blocks its answer is wrapped in.",
    ),
    (
        "tasqx_get_task",
        "view",
        "which of the two human renderings the rendered block is spelled in (D146).      A card is a DOCUMENT — fixed 72-column geometry, no escape codes — because it is      pasted in front of a person deciding on the task (D164), into a chat reply or a pull request, where a markdown      table reflows into the prose around it. Both views render the SAME `task.get`      result: nothing here reaches the store, and `check_params` would refuse the key.",
    ),
    (
        "tasqx_brief_task",
        "view",
        "which of the two human renderings the task half of the brief is spelled in.      Same argument and same default as `tasqx_get_task`'s (D146), and only the task half      moves: what the prerequisites decided and what the store remembers follow the card      as the markdown they already were, because the choice is about the TASK and not      about its neighbourhood. `task.brief` has no opinion on how its answer is spelled.",
    ),
    (
        "tasqx_complete_task",
        "view",
        "whether the response leads with the D146 box card of the task AS COMPLETED (D153).      The closing card a person reads after a completion used to cost a second      `tasqx_get_task` per task — 26 get_task calls against 14 completions over 36 hours      of transcripts — because `task.done`'s frozen result carries no task to render. So      the transport reads the task back itself and spells it ahead of the JSON — asked for      when a person decides on the task, not on a routine completion (D164). `task.done`      has no opinion on how its answer is wrapped.",
    ),
    (
        "tasqx_search_memory",
        "include_rank",
        "whether each hit carries the `rank` the engine ranked it by and the fused `score` it      negates (D154, D196). Default FALSE: `hits` arrives already sorted best-first, so the      numbers answer a question the order has already answered — and they are twenty-odd      characters each on every hit of every search. The JSON API still freezes it      (D56) and `tasqx api memory.search` still returns it; this is one transport      declining to spend bytes on it. `memory.search` has no opinion on which of the keys      it returns a client chooses to forward.",
    ),
    (
        "tasqx_brief_task",
        "include_rank",
        "whether the brief's memory hits carry the fused `rank` and `score`. Same argument, same reason      and same default as `tasqx_search_memory`'s — the brief runs that same search under      a query it derived, so its hits are the same rows and were sorted the same way. It      is read before the budget runs, so the JSON block `include_json: true` buys is the      stripped one and not a second, wider copy. `task.brief` has no opinion on which of      the keys it returns a client chooses to forward.",
    ),
    (
        "tasqx_list_memory",
        "include_preview",
        "whether a listed doc carries the engine's whole row — `project`, `created`, `_rev`,      the 160-character `body_preview` and `body_truncated` — or the four fields a browse      page is read for: `id`, `title`, `source`, `modified` (D154). Default FALSE, because      the preview is what made one `tasqx_list_memory {}` 42.7 KB for 51 docs, and a      browse page is how you FIND a doc: `get_memory` on the id is how you read one.      `memory.list` has no opinion on which of its keys one transport forwards.",
    ),
    (
        "tasqx_annotate_task",
        "include_body",
        "whether the response echoes the annotation body back beside its id and timestamp.      D72/D75 keep the echo ON by default — it is the caller's only evidence that a body      promised to be stored verbatim really was — so this is opt-OUT, not a reversal: a      caller who already holds every byte it sent (the common case for a long note) can      decline paying to receive them again, and one that wants the verbatim proof still      gets it by doing nothing. `annotation.add` has no opinion on how its own result is      echoed back over one particular transport.",
    ),
    (
        "tasqx_start_timer",
        "include_memory",
        "whether the response carries the same memory half `task.brief` computes for this task, reused through `task_start_memory` so the two tools agree, at a smaller three-hit page than the brief's five (D186). Default TRUE: transcript evidence is that starting a task and reading its brief are two separate calls an agent often skips the second of, so the rulings that govern the task have to reach it from the call it does make. `false` answers exactly `task.start`'s own frozen result, byte for byte, for a caller that already briefed the task and would otherwise pay for the same memory search twice.",
    ),
    (
        "tasqx_update_memory",
        "replace_body",
        "the caller's word that a body shorter than the stored doc is meant to replace all of it (D305). This transport cuts doc bodies (the default cap, the budget, an explicit slice), so any shorter body is refused without it: a slice written back would drop the rest of the doc, and only the caller knows whether it read the whole. `memory.update` stores what it is sent and has no notion of a cut read.",
    ),
    (
        "tasqx_complete_task",
        "include_retro",
        "whether the response carries the `retro` block: the retrospective questions, routing and retraction step (D222). Default TRUE: the procedure has to reach every MCP client from the call it makes anyway, with no hook or skill installed. `false` answers `task.done`'s own frozen result, for a batch of completions that already ran one retro. `task.done` has no opinion on what its transport appends.",
    ),
];

/// The full §7 tool surface. Each entry maps 1:1 onto a core dispatch method;
/// the tool `arguments` object is passed straight through as the method params
/// (argument names are identical to the core param names by design), except for
/// the arguments listed in [`TRANSPORT_ONLY_ARGS`], which this server reads and
/// consumes.
fn tool_specs() -> &'static [ToolSpec] {
    &TOOL_SPECS
}

/// Built once per process. The table is a pure function of compile-time
/// constants — every runtime `format!` in it renders a `const` list — and it
/// was being rebuilt, nineteen `json!` schemas and their strings, on every
/// tools/call and tools/list, then linear-searched and dropped.
static TOOL_SPECS: [ToolSpec; 43] = [
    // ---- reads -------------------------------------------------------------
    tools::list_tasks(),
    tools::get_task(),
    tools::brief_task(),
    tools::next(),
    tools::summary(),
    tools::outcomes(),
    tools::list_projects(),
    tools::search_memory(),
    tools::list_memory(),
    tools::get_memory(),
    // ---- writes ------------------------------------------------------------
    tools::add_task(),
    tools::modify_task(),
    tools::complete_task(),
    tools::cancel_task(),
    tools::triage_task(),
    tools::reopen_task(),
    tools::start_timer(),
    tools::claim_task(),
    tools::release_task(),
    tools::stop_timer(),
    tools::adjust_tracked(),
    tools::tag_task(),
    tools::untag_task(),
    tools::add_check(),
    tools::set_check(),
    tools::remove_check(),
    tools::annotate_task(),
    tools::add_tokens(),
    tools::remove_annotation(),
    tools::update_annotation(),
    tools::move_annotation(),
    tools::add_dependency(),
    tools::remove_dependency(),
    tools::add_memory(),
    tools::update_memory(),
    tools::remove_memory(),
    // ---- D241: quick-capture notes -----------------------------------------
    tools::add_note(),
    tools::list_notes(),
    tools::get_note(),
    tools::update_note(),
    tools::remove_note(),
    tools::promote_note(),
    // ---- projects ----------------------------------------------------------
    tools::create_project(),
];

/// The tool roster as `(name, is_write)` pairs, in `tools/list` order.
///
/// Public for the doc-drift guards, not for callers: the HTML guide and the
/// wiki's AI Agents page both restate this roster, and each binds itself to
/// this list — a tool added to the roster without reaching those surfaces
/// (or a tool they name that no longer exists) fails their tests instead of
/// shipping as a quiet disagreement between the server and its documentation.
pub fn tool_roster() -> Vec<(&'static str, bool)> {
    roster::FACADES
        .iter()
        .map(|f| (f.name, f.write()))
        .collect()
}

/// The 43 earlier tool names (D291): callable for one release, listed only
/// under `--legacy-tools`.
pub fn legacy_tool_names() -> Vec<&'static str> {
    tool_specs().iter().map(|s| s.name).collect()
}

/// One action of a roster tool, as the documentation generator reads it.
pub struct ActionDoc {
    /// The value that picks it: the `action` (or `object`) string, the flag's
    /// name, or "" for the default.
    pub action: &'static str,
    /// The earlier tool it runs, and still answers to.
    pub legacy: &'static str,
    /// The JSON API method it routes to.
    pub method: &'static str,
    /// Whether it needs write scope.
    pub write: bool,
    /// Whether it can destroy information the store already holds.
    pub destructive: bool,
    /// Whether repeating it leaves the store where one call left it.
    pub idempotent: bool,
    /// The earlier tool's own `inputSchema`, whose property descriptions
    /// name the method's params one for one.
    pub legacy_schema: &'static Value,
}

/// One tool as a documentation generator has to read it (#647): everything
/// `tools/list` publishes about it, plus the actions and methods it routes to.
///
/// A borrowed view of the private tables, rather than those types made
/// public, so widening one does not silently widen the other.
pub struct ToolDoc {
    /// The tool name a host calls.
    pub name: &'static str,
    /// The argument that picks the action, when there is more than one.
    pub selector: Option<&'static str>,
    /// Every action, in schema order.
    pub actions: Vec<ActionDoc>,
    /// Whether it needs write scope.
    pub write: bool,
    /// The MCP `destructiveHint`, derived from the actions.
    pub destructive: bool,
    /// The MCP `idempotentHint`, derived from the actions.
    pub idempotent: bool,
    /// Whether `--tools core` lists it.
    pub core: bool,
    /// The description the model reads before choosing the tool.
    pub description: &'static str,
    /// The `inputSchema`, exactly as `tools/list` serves it.
    pub schema: &'static Value,
    facade: &'static roster::Facade,
}

impl ToolDoc {
    /// The action of this tool that reaches `method`, when one does.
    pub fn action_for(&self, method: &str) -> Option<&ActionDoc> {
        self.actions.iter().find(|a| a.method == method)
    }

    /// The method param argument `arg` feeds on `action`: itself, the name
    /// the action renames it to, or `None` for an argument the router reads
    /// (the action selector, `claim`) or a group (`set`, `tokens`) whose keys
    /// are the params.
    pub fn feeds(&self, action: &str, arg: &str) -> Option<&'static str> {
        let route = self.facade.routes.iter().find(|r| r.action == action)?;
        let schema_key = self.selector == Some(arg);
        let extra = self.facade.extra.iter().any(|(n, _, _)| *n == arg);
        if schema_key || extra {
            return None;
        }
        for a in route.args {
            match a {
                roster::Arg::Rename(from, to) if *from == arg => return Some(to),
                roster::Arg::Check(from) if *from == arg => return Some("check_id"),
                roster::Arg::StableId(from, to, _) if *from == arg => return Some(to),
                roster::Arg::Group(from, _) if *from == arg => return None,
                _ => {}
            }
        }
        let spec = roster::legacy(route.tool);
        crate::dispatch::PARAMS
            .iter()
            .find(|(m, _, _)| *m == spec.method)
            .and_then(|(_, keys, _)| keys.iter().find(|k| **k == arg).copied())
    }

    /// Whether `arg` is a group object (`set`, `tokens`) whose keys are params.
    pub fn is_group(&self, arg: &str) -> bool {
        self.facade.routes.iter().any(|r| {
            r.args
                .iter()
                .any(|a| matches!(a, roster::Arg::Group(from, _) if *from == arg))
        })
    }

    /// The `arguments` of a call to `action`, from that action's method
    /// params: each one renamed or grouped as the router maps it back, and
    /// the selector added.
    pub fn call_args(&self, action: &str, params: &Value) -> Value {
        let mut out = Map::new();
        let Some(route) = self.facade.routes.iter().find(|r| r.action == action) else {
            return json!({});
        };
        match self.facade.select {
            roster::Select::Key { key, .. } => {
                out.insert(key.to_string(), json!(action));
            }
            roster::Select::Flag(key) if !action.is_empty() => {
                out.insert(key.to_string(), json!(true));
            }
            _ => {}
        }
        for (k, v) in params.as_object().into_iter().flatten() {
            let mut placed = false;
            for a in route.args {
                match a {
                    roster::Arg::Rename(from, to) if to == k => {
                        out.insert((*from).to_string(), v.clone());
                        placed = true;
                    }
                    roster::Arg::StableId(from, to, _) if to == k => {
                        out.insert((*from).to_string(), v.clone());
                        placed = true;
                    }
                    roster::Arg::Check(from) if k == "check_id" || k == "position" => {
                        let as_str = v
                            .as_i64()
                            .map_or_else(|| v.clone(), |n| json!(n.to_string()));
                        out.insert((*from).to_string(), as_str);
                        placed = true;
                    }
                    roster::Arg::Group(from, keys) if keys.contains(&k.as_str()) => {
                        let group = out.entry((*from).to_string()).or_insert_with(|| json!({}));
                        group[k] = v.clone();
                        placed = true;
                    }
                    roster::Arg::Fixed(to, _) if to == k => placed = true,
                    _ => {}
                }
                if placed {
                    break;
                }
            }
            if !placed {
                out.insert(k.clone(), v.clone());
            }
        }
        Value::Object(out)
    }
}

/// Every tool, in `tools/list` order, for the documentation generator.
///
/// Same reason [`tool_roster`] is public, and the same guard shape: the MCP
/// reference page is generated from this, so a tool cannot ship undocumented
/// and a documented tool cannot outlive the server's roster.
pub fn tool_docs() -> Vec<ToolDoc> {
    roster::FACADES
        .iter()
        .map(|f| ToolDoc {
            name: f.name,
            selector: match f.select {
                roster::Select::One => None,
                roster::Select::Key { key, .. } | roster::Select::Flag(key) => Some(key),
            },
            actions: f
                .routes
                .iter()
                .map(|r| {
                    let s = roster::legacy(r.tool);
                    ActionDoc {
                        action: r.action,
                        legacy: s.name,
                        method: s.method,
                        write: s.write,
                        destructive: s.destructive,
                        idempotent: s.idempotent,
                        legacy_schema: &s.schema,
                    }
                })
                .collect(),
            write: f.write(),
            destructive: f.destructive(),
            idempotent: f.idempotent(),
            core: f.core,
            description: f.description,
            schema: roster::schema_of(f),
            facade: f,
        })
        .collect()
}

/// Whether `ripwire` — the code-mapping binary tasqx never calls, downloads
/// or spawns itself (D178) — is on this process's `PATH`. A directory scan
/// and nothing else: no spawn, no network, so `tasqx setup` can answer the
/// question without running anything.
pub fn ripwire_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let name = if cfg!(windows) {
        "ripwire.exe"
    } else {
        "ripwire"
    };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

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

/// The byte budget of the standing-rulings section `initialize` appends to
/// [`instructions`] (#96, D157): header, entries and footer or warning, not
/// the separating blank line. `instructions` is charged on every prompt, so
/// the budget is the design, not a safety margin.
pub const STANDING_RULINGS_BUDGET: usize = 3_072;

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

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One standing or topical entry: `\n- title`, plus ` [stale_refs...]` and the
/// first paragraph's gist (at most 240 bytes) when `with_gist`.
fn ruling_entry(d: &crate::engine::SessionDoc, refs: &[String], with_gist: bool) -> String {
    let title = one_line(&d.title);
    let rest = crate::frontmatter::block(&d.body).map_or(d.body.as_str(), |(_, r)| r);
    let para: Vec<&str> = rest
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .collect();
    let mut gist = one_line(&para.join(" "));
    if gist.len() > 240 {
        let mut cut = 240;
        while !gist.is_char_boundary(cut) {
            cut -= 1;
        }
        gist.truncate(cut);
        gist.push('…');
    }
    // D235: cited code gone from this working tree is named, even on
    // the title-only fallback, so a ruling about it is not followed blind.
    // The title-only fallback counts them instead of naming them,
    // so it stays a list of titles inside the budget.
    let stale = match (refs.len(), with_gist) {
        (0, _) => String::new(),
        (_, true) => format!(" [stale_refs: {}]", refs.join(", ")),
        (n, false) => format!(" [stale_refs: {n}]"),
    };
    if with_gist && !gist.is_empty() {
        format!("\n- {title}{stale}: {gist}")
    } else {
        format!("\n- {title}{stale}")
    }
}

/// The standing header; empty with nothing standing, so a topical-only section
/// never reads as though it carried rulings (PR #48 review).
fn standing_header(r: &crate::engine::SessionRulings) -> String {
    const FOLLOW: &str = "Follow them: they were recorded by the user or an earlier \
        session and hold until cleared.";
    if r.standing.is_empty() {
        return String::new();
    }
    match &r.project {
        Some((name, source)) => {
            format!("Standing rulings for project {name} ({source}). {FOLLOW}\n")
        }
        None => format!("Standing rulings (no project inferred, unscoped only). {FOLLOW}\n"),
    }
}

/// Topical fill (D157), appended to `out` while `out` stays within `limit`
/// bytes. It sits under its own heading so it never reads as a ruling (PR #48
/// review), and a section where nothing fit gains nothing.
fn push_topical(out: &mut String, r: &crate::engine::SessionRulings, limit: usize) {
    // Topical docs exist only when a project was inferred.
    let name = r.project.as_ref().map_or("", |(n, _)| n.as_str());
    // #686: when no standing header precedes it, this heading opens the
    // section and carries the inference source the standing header would.
    let basis = match &r.project {
        Some((_, source)) if r.standing.is_empty() => format!("{source}; "),
        _ => String::new(),
    };
    let topical_header =
        format!("\n\nRecent notes for project {name} ({basis}context, not rulings):");
    let footer = |left: usize| {
        format!("\n{left} more docs for project {name}; tasqx_search_memory reaches them.")
    };
    let total = r.topical_total;
    let mut shown = 0;
    let mut header_written = false;
    for d in &r.topical {
        let e = ruling_entry(d, &[], true);
        let left_after = total - shown - 1;
        let reserve = if left_after > 0 {
            footer(left_after).len()
        } else {
            0
        };
        // PR #48 review: the heading costs budget too, reserved before
        // the first topical entry the same way the footer is reserved.
        let header_cost = if header_written {
            0
        } else {
            topical_header.len()
        };
        if out.len() + header_cost + e.len() + reserve > limit {
            break;
        }
        if !header_written {
            out.push_str(&topical_header);
            header_written = true;
        }
        out.push_str(&e);
        shown += 1;
    }
    // The previous entry reserved this footer's room; only when not even
    // the first topical entry fit can it overflow, and then it is left off.
    let f = footer(total - shown);
    if shown < total && out.len() + f.len() <= limit {
        out.push_str(&f);
    }
}

/// The complete `initialize` `instructions` string, bounded by
/// [`MCP_INSTRUCTIONS_CAP`] (D252): the standing rulings first, then the
/// overflow footer, the freshness line `refresh` and the D141 text, so a
/// client that cuts the tail eats generic guidance, never a rule.
///
/// Packing runs over D157's rank order in two passes after the footer and the
/// fixed blocks are reserved. Pass 1 lists titles while they fit; a title
/// larger than the whole allowance is skipped and counted, later ones are still
/// considered. Pass 2 upgrades the listed titles to their gist in rank order
/// and stops at the first that does not fit (D246's prefix rule). Whatever is
/// left out is counted in the footer with the call that lists it. Callable
/// from the CLI: it needs an engine and the caller's `workdir`, not a server.
///
/// A project name too long for the header and the exact-name footer to share
/// the allowance gets a fixed notice without it instead, so the bound holds.
pub fn handshake_instructions(
    engine: &Engine,
    workdir: Option<&std::path::Path>,
    scope: Scope,
    refresh: Option<&str>,
) -> Result<HandshakeInstructions, crate::error::ApiError> {
    let (r, stale_refs, _) = engine.session_rulings_with_refs(workdir, None)?;
    let mut tail = String::new();
    if let Some(line) = refresh {
        tail = format!("{line}\n\n");
    }
    tail.push_str(&instructions(scope));
    let mut out = String::new();
    let (mut shown, mut gist, mut omitted) = (0, 0, 0);
    if !r.standing.is_empty() || !r.topical.is_empty() {
        // The separator before `tail` is part of what the rulings must leave.
        let allowance = MCP_INSTRUCTIONS_CAP.saturating_sub(tail.len() + 2);
        let header = standing_header(&r);
        let titles: Vec<String> = r
            .standing
            .iter()
            .zip(&stale_refs)
            .map(|(d, refs)| ruling_entry(d, refs, false))
            .collect();
        let total = titles.len();
        let footer = |n: usize| {
            let filter = match &r.project {
                Some((p, _)) => format!(
                    r#"{{"project":{},"standing":true,"include_unscoped":true,"include_preview":true}}"#,
                    serde_json::to_string(p).unwrap_or_default()
                ),
                None => r#"{"standing":true,"unscoped_only":true,"include_preview":true}"#.into(),
            };
            format!(
                "\n{n} more standing rulings do not fit this handshake. List them with \
                 tasqx_browse list_memory {filter} (page with next_offset), then get_memory for a body."
            )
        };
        let everything = header.len() + titles.iter().map(String::len).sum::<usize>();
        let reserve = if everything > allowance {
            footer(total).len()
        } else {
            0
        };
        let room = allowance.saturating_sub(reserve);
        if reserve > 0 && header.len() + reserve > allowance {
            // A project name so long that the header and the exact-name
            // footer cannot share the allowance: a fixed notice that names
            // no project replaces both, and every ruling counts as omitted.
            omitted = total;
            out = format!(
                "{total} standing rulings do not fit this handshake. List them with \
                 tasqx_browse list_memory {{\"standing\":true,\"include_preview\":true}} (page with \
                 next_offset, then get_memory for a body); it lists every scope, so keep \
                 this project's rulings and the unscoped ones."
            );
        } else {
            // Pass 1: titles in rank order; one too large is skipped, not a stop.
            let mut used = header.len();
            let mut picked = Vec::new();
            for (i, t) in titles.iter().enumerate() {
                if used + t.len() <= room {
                    used += t.len();
                    picked.push(i);
                }
            }
            omitted = total - picked.len();
            shown = picked.len();
            // Pass 2: gists in rank order, stopping at the first that does not fit.
            let mut upgraded = vec![false; total];
            for &i in &picked {
                let full = ruling_entry(&r.standing[i], &stale_refs[i], true);
                let extra = full.len().saturating_sub(titles[i].len());
                if used + extra > room {
                    break;
                }
                used += extra;
                upgraded[i] = true;
                gist += 1;
            }
            out.push_str(&header);
            for &i in &picked {
                if upgraded[i] {
                    out.push_str(&ruling_entry(&r.standing[i], &stale_refs[i], true));
                } else {
                    out.push_str(&titles[i]);
                }
            }
            if omitted > 0 {
                out.push_str(&footer(omitted));
            } else if gist == shown {
                push_topical(&mut out, &r, room);
            }
        }
        out = out.trim_start_matches('\n').to_string();
    }
    let text = if out.is_empty() {
        tail
    } else {
        format!("{out}\n\n{tail}")
    };
    Ok(HandshakeInstructions {
        bytes: text.len(),
        text,
        shown,
        gist,
        omitted,
    })
}

/// D306: the one prompt, named so a host's slash command reads as what it
/// loads (Claude Code shows it as `/mcp__tasqx__session`).
const SESSION_PROMPT: &str = "session";

const SESSION_PROMPT_DESCRIPTION: &str = "How to work with tasqx here, and this project's \
    standing rulings: the initialize instructions, for a host that does not show them.";

fn session_prompt_entry() -> Value {
    json!({
        "name": SESSION_PROMPT,
        "title": "tasqx session",
        "description": SESSION_PROMPT_DESCRIPTION,
    })
}

/// The methods deliberately left off the tool surface, as `(method, why)`.
///
/// Public for the same reason [`tool_roster`] is: the guards that hold this
/// decision still live outside the module that makes it. It is also the honest
/// answer to "why can't the agent do X" — the reasons are written for a reader,
/// not for a compiler.
pub fn unexposed_methods() -> &'static [(&'static str, &'static str)] {
    UNEXPOSED_METHODS
}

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

/// D314: how long the sweep waits for another writer's lock, set on the
/// session's own connection for that one call. A sweep that cannot get the
/// lock in time is skipped and tried again at the next call.
const SWEEP_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// D314: how long a `roots/list` request waits for its reply.
const ROOTS_REPLY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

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

    /// Handle one JSON-RPC 2.0 message: a request object, a notification, or a
    /// batch array of them.
    ///
    /// Returns `Some(response)` for a request (a message with an `id`) and
    /// `None` for a notification (no `id`, e.g. `notifications/initialized`).
    /// A batch is answered with an array of its requests' responses, or `None`
    /// when it held only notifications (JSON-RPC 2.0 §6). Never panics:
    /// protocol problems become JSON-RPC error objects and tool-level problems
    /// become `tools/call` results with `isError: true`.
    pub fn handle_message(&self, msg: &Value) -> Option<Value> {
        match msg {
            Value::Array(_) if !self.has_batching() => Some(self.unaddressed_error(
                -32600,
                format!(
                    "Invalid Request: protocol revision {} has no JSON-RPC batching; \
                     send each message on its own line",
                    self.protocol.get()
                ),
            )),
            Value::Array(batch) => self.handle_batch(batch),
            Value::Object(_) => self.handle_request(msg, false),
            _ => Some(self.not_an_object()),
        }
    }

    /// D309: 2025-03-26 defines batching, and 2024-11-05 is plain JSON-RPC 2.0;
    /// 2025-06-18 removed it. A batch got silence before, because the array
    /// has no `id`. Revision strings are dates, so they compare as text.
    fn has_batching(&self) -> bool {
        self.protocol.get() < "2025-06-18"
    }

    fn handle_batch(&self, batch: &[Value]) -> Option<Value> {
        if batch.is_empty() {
            return Some(self.unaddressed_error(-32600, "Invalid Request: empty batch"));
        }
        self.handle_batch_with(batch, |m| self.handle_request(m, true))
    }

    /// Answer each member of a batch through `member`, each contained on its
    /// own: a panicking member costs its own `-32603`, while the replies of the
    /// members before it (whose writes may have committed) are kept and the
    /// members after it still run. `member` is the test seam.
    fn handle_batch_with(
        &self,
        batch: &[Value],
        member: impl Fn(&Value) -> Option<Value>,
    ) -> Option<Value> {
        let replies: Vec<Value> = batch
            .iter()
            .filter_map(|m| match m {
                // `AssertUnwindSafe` for the reason the stdio loop gives: the
                // `MutationContext` rolls its transaction back while unwinding.
                Value::Object(_) => {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| member(m)))
                        .unwrap_or_else(|_| {
                            readable_id(m).map(|id| rpc_error(id, -32603, "internal error"))
                        })
                }
                _ => Some(self.not_an_object()),
            })
            .collect();
        (!replies.is_empty()).then_some(Value::Array(replies))
    }

    /// The JSON-RPC error for a message whose `id` could not be read, spelt as
    /// the negotiated revision's schema accepts it (D309): 2025-11-25 makes the
    /// `id` optional and never `null`, so it is left out; earlier revisions
    /// follow JSON-RPC 2.0 §5, `"id": null`. The stdio loop answers unreadable
    /// lines through this too.
    pub fn unaddressed_error(&self, code: i64, message: impl Into<String>) -> Value {
        let error = json!({ "code": code, "message": message.into() });
        if self.protocol.get() >= "2025-11-25" {
            json!({ "jsonrpc": "2.0", "error": error })
        } else {
            json!({ "jsonrpc": "2.0", "id": Value::Null, "error": error })
        }
    }

    /// A message that is JSON but neither an object nor a batch has no `id` to
    /// read.
    fn not_an_object(&self) -> Value {
        self.unaddressed_error(
            -32600,
            "Invalid Request: a message is a JSON object, or a batch array of them",
        )
    }

    fn handle_request(&self, msg: &Value, in_batch: bool) -> Option<Value> {
        // D309: `{}` and a `ping` with no `jsonrpc` were taken for a
        // notification and a request. A notification is a well-formed message
        // that only lacks an `id`; anything else malformed is an Invalid
        // Request, answered at its `id` when that `id` can be read.
        let id = readable_id(msg);
        let method = msg.get("method").and_then(Value::as_str);
        // D314: a reply to a request this server sent is never answered.
        if is_response(msg) {
            self.take_response(msg);
            return None;
        }
        // MCP's base messages narrow JSON-RPC: a request `id` is a string or
        // an integer, and `params`, when present, an object.
        let valid_id = msg
            .get("id")
            .is_none_or(|i| i.is_string() || i.is_i64() || i.is_u64());
        let well_formed = msg.get("jsonrpc") == Some(&json!("2.0"))
            && method.is_some()
            && valid_id
            && msg.get("params").is_none_or(Value::is_object);
        let method = match (method, well_formed) {
            (Some(m), true) => m,
            _ => {
                let msg = "Invalid Request: a message carries \"jsonrpc\": \"2.0\", a \
                           string `method`, an `id` that is a string or an integer \
                           unless it is a notification, and `params`, if any, as an \
                           object";
                return Some(match id {
                    Some(id) => rpc_error(id, -32600, msg),
                    None => self.unaddressed_error(-32600, msg),
                });
            }
        };
        // A message with no `id` member is a notification: we act on it (or
        // ignore it) and emit nothing, per JSON-RPC 2.0.
        let Some(id) = id else {
            self.notification(method);
            return None;
        };
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        if in_batch && method == "initialize" {
            return Some(rpc_error(
                id,
                -32600,
                "Invalid Request: initialize must not be part of a batch",
            ));
        }
        // Refused before any session state changes: the revision, the
        // client's identity and the refresh line all stay the first one's.
        if method == "initialize" && self.initialized.get() {
            return Some(rpc_error(
                id,
                -32600,
                format!(
                    "Invalid Request: this session is already initialized at \
                     protocol revision {}; initialize is sent once per connection",
                    self.protocol.get()
                ),
            ));
        }

        match method {
            "initialize" => Some(rpc_result(id, self.initialize_result(&params))),
            "ping" => Some(rpc_result(id, json!({}))),
            "tools/list" => Some(rpc_result(
                id,
                json!({ "tools": tools_list(self.scope, self.profile, self.legacy_tools) }),
            )),
            "tools/call" => Some(match self.swept_first().tools_call(&params) {
                Ok(result) => rpc_result(id, result),
                Err(msg) => rpc_error(id, -32602, msg),
            }),
            "prompts/list" => Some(rpc_result(
                id,
                json!({ "prompts": [session_prompt_entry()] }),
            )),
            "prompts/get" => Some(match params.get("name").and_then(Value::as_str) {
                Some(SESSION_PROMPT) => rpc_result(id, self.swept_first().session_prompt()),
                Some(other) => rpc_error(id, -32602, format!("Unknown prompt: {other}")),
                None => rpc_error(id, -32602, "Invalid params: missing prompt name"),
            }),
            other => Some(rpc_error(id, -32601, format!("Method not found: {other}"))),
        }
    }

    fn initialize_result(&self, params: &Value) -> Value {
        // #12: remember who is talking. clientInfo arrives exactly once, here,
        // and each MCP client spawns its own `tasqx mcp serve` process, so the
        // field is per-session by construction. It is injected into
        // task.start/task.done calls below, never persisted on its own —
        // per-task attribution belongs in those events, not in memory.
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

    /// D314: the notifications this server acts on. `initialized` asks for
    /// the client's roots when the launch directory names no checkout, and
    /// runs no sweep; a changed root list is asked for again. Every other
    /// notification is ignored.
    fn notification(&self, method: &str) {
        match method {
            "notifications/initialized" if self.initialized.get() => {
                let in_checkout = self
                    .workdir()
                    .is_some_and(|d| crate::memory_doc::git_toplevel(&d.join("_")).is_some());
                if self.client_roots.get() && !in_checkout && !self.roots_mode.get() {
                    self.roots_mode.set(true);
                    self.request_roots();
                }
            }
            "notifications/roots/list_changed" if self.roots_mode.get() => self.request_roots(),
            _ => {}
        }
    }

    /// The session's one freshness sweep (D180) first, then `self`, for a
    /// call that reads memory (D314). It runs on the session's own engine,
    /// so it can write only what that engine may, with its lock wait cut to
    /// [`SWEEP_LOCK_WAIT`]. Busy, it is skipped and tried again at the next
    /// call; any other outcome settles it, and its line is kept for the
    /// `session` prompt (D306).
    fn swept_first(&self) -> &Self {
        if self.initialized.get() && !self.swept.get() {
            if !self.scope.allows_write() {
                self.swept.set(true);
                return self;
            }
            let result = self
                .engine
                .memory_refresh_waiting_at_most(&json!({}), SWEEP_LOCK_WAIT);
            if matches!(&result, Err(e) if e.code == crate::ErrorCode::Conflict) {
                crate::log::line(
                    "mcp",
                    "memory refresh skipped: the store is busy; retrying at the next call",
                );
            } else {
                self.swept.set(true);
                *self.refresh_line.borrow_mut() = refresh_line_from(result, false);
            }
        }
        self
    }

    /// D314: queue a `roots/list` request. A reply still owed to an earlier
    /// one is dropped when it arrives: only the latest list counts.
    fn request_roots(&self) {
        let n = self.sent_requests.get() + 1;
        self.sent_requests.set(n);
        let id = json!(format!("tasqx-roots-{n}"));
        let by = std::time::Instant::now() + self.roots_deadline;
        *self.pending_roots.borrow_mut() = Some((id.clone(), by));
        self.outbox
            .borrow_mut()
            .push(json!({ "jsonrpc": "2.0", "id": id, "method": "roots/list" }));
    }

    /// D314: a reply from the client. Only the one to the latest `roots/list`
    /// counts, and only before its deadline: a superseded or late reply is
    /// dropped, and nothing is sent for it. Its first root, when it is a local
    /// `file://` directory path, becomes the workdir; a list that is empty
    /// or starts with any other root puts the launch directory back; an
    /// error keeps the last root the session had. An error with no `id` (the
    /// client could not read a request) settles nothing.
    fn take_response(&self, msg: &Value) {
        let Some(id) = msg.get("id") else {
            crate::log::line(
                "mcp",
                "the client could not read a request this server sent",
            );
            return;
        };
        let Some((pending, by)) = self.pending_roots.borrow().clone() else {
            crate::log::line("mcp", "ignored a reply to no open request this server sent");
            return;
        };
        if &pending != id {
            crate::log::line("mcp", "ignored a reply to no open request this server sent");
            return;
        }
        *self.pending_roots.borrow_mut() = None;
        if std::time::Instant::now() >= by {
            crate::log::line(
                "mcp",
                "ignored a roots/list reply that came after its deadline",
            );
            return;
        }
        if msg.get("error").is_some() {
            crate::log::line("mcp", "roots/list failed; kept the session's directory");
            return;
        }
        let first = msg["result"]["roots"]
            .as_array()
            .and_then(|r| r.first())
            .and_then(|r| r["uri"].as_str())
            .and_then(file_uri_path);
        let dir = match first {
            Some(dir) => {
                crate::log::line(
                    "mcp",
                    &format!("the session follows the client root {}", dir.display()),
                );
                Some(dir)
            }
            None => {
                crate::log::line(
                    "mcp",
                    "roots/list gave no local root; back to the launch directory",
                );
                self.launch_dir.clone()
            }
        };
        *self.workdir.borrow_mut() = dir;
    }

    /// The handshake string as it stands now: D252's packing from this
    /// session's workdir and scope, or D141's text alone if packing fails.
    fn packed_instructions(&self, refresh: Option<&str>) -> String {
        handshake_instructions(self.engine, self.workdir().as_deref(), self.scope, refresh)
            .map_or_else(|_| instructions(self.scope), |h| h.text)
    }

    /// D306: the `session` prompt, the handshake string packed afresh (a
    /// ruling stored since `initialize` is in it) with the session sweep's
    /// freshness line, so its text is what `tasqx mcp instructions` prints.
    fn session_prompt(&self) -> Value {
        let refresh = self.refresh_line.borrow().clone();
        json!({
            "description": SESSION_PROMPT_DESCRIPTION,
            "messages": [{
                "role": "user",
                "content": { "type": "text", "text": self.packed_instructions(refresh.as_deref()) }
            }]
        })
    }

    /// Runs the memory-freshness sweep (D180, #789) so a session opens on
    /// docs that match the working tree, with no watcher and no daemon job —
    /// the moment freshness matters is the moment a session starts. `None`
    /// under a read-only scope (it may not write the re-read docs), when
    /// nothing was refreshed or missing, or when the sweep itself errors —
    /// the session must never fail on its account, so a failure is logged
    /// and otherwise treated as nothing to report. Of the missing docs only
    /// those whose origin folder exists here count (D255); `memory.refresh`
    /// itself still lists all of them.
    pub fn memory_refresh_line(&self) -> Option<String> {
        self.memory_refresh_line_dry(false)
    }

    /// [`Self::memory_refresh_line`] with the sweep optionally dry: the same
    /// line, but a diagnostic (`tasqx mcp instructions`, D253) writes nothing.
    pub fn memory_refresh_line_dry(&self, dry_run: bool) -> Option<String> {
        if !self.scope.allows_write() {
            return None;
        }
        refresh_line_of(self.engine, dry_run)
    }

    /// The standing-rulings section `initialize` appends (#96, D157), or
    /// `None` when there is nothing to show. `initialize` passes no `task` and
    /// sends nothing when this errs: the handshake must never fail on account of
    /// this section. A caller that knows its task passes the task's ref (D246).
    ///
    /// Standing docs are never dropped: when their gists overflow
    /// [`STANDING_RULINGS_BUDGET`] the first ones keep their gist while the
    /// budget lasts and every other title is still listed, with a warning to
    /// consolidate. With a task, the rulings it pins come first and always
    /// in full, then the rest by relevance to it (D246). Topical fill, when
    /// any is shown, sits under its own "Recent notes ... (context, not
    /// rulings)" heading, after every standing entry (PR #48 review) — it
    /// never reads as one. It names no write tool, since read-only sessions
    /// receive it too.
    pub fn rulings_section(
        engine: &Engine,
        workdir: Option<&std::path::Path>,
        task: Option<&Value>,
    ) -> Result<Option<String>, crate::error::ApiError> {
        let (r, stale_refs, pinned) = engine.session_rulings_with_refs(workdir, task)?;
        if r.standing.is_empty() && r.topical.is_empty() {
            return Ok(None);
        }
        let mut out = standing_header(&r);
        let entry = ruling_entry;
        let standing: Vec<String> = r
            .standing
            .iter()
            .zip(&stale_refs)
            .map(|(d, refs)| entry(d, refs, true))
            .collect();
        let standing_len: usize = standing.iter().map(String::len).sum();
        if out.len() + standing_len > STANDING_RULINGS_BUDGET {
            // D246: the first rulings keep their gist while the budget lasts, the
            // pinned ones whatever it costs; every other one is its title.
            let total = r.standing.len();
            let footer = |gists: usize| {
                format!(
                    "\n{total} standing rulings exceed the {STANDING_RULINGS_BUDGET}-byte session \
                     budget, so the first {gists} carry their gist and the rest only their title; \
                     list them with `tasqx memory list --standing` and merge or clear some."
                )
            };
            let titles: Vec<String> = r
                .standing
                .iter()
                .zip(&stale_refs)
                .map(|(d, refs)| entry(d, refs, false))
                .collect();
            // What is left for gists once every title and the longest footer fit.
            let mut room = STANDING_RULINGS_BUDGET.saturating_sub(
                out.len() + titles.iter().map(String::len).sum::<usize>() + footer(total).len(),
            );
            let mut gists = 0;
            for (i, (full, title)) in standing.iter().zip(&titles).enumerate() {
                let extra = full.len().saturating_sub(title.len());
                if i < pinned || (gists == i && extra <= room) {
                    room = room.saturating_sub(extra);
                    out.push_str(full);
                    gists += 1;
                } else {
                    out.push_str(title);
                }
            }
            out.push_str(&footer(gists));
            return Ok(Some(out));
        }
        out.extend(standing);
        push_topical(&mut out, &r, STANDING_RULINGS_BUDGET);
        // A topical-only section opens on the heading's own separator, which
        // `initialize_result` already supplies; and a section where nothing
        // fit is no section at all, so the instructions stay byte-identical.
        let out = out.trim_start_matches('\n');
        Ok((!out.is_empty()).then(|| out.to_string()))
    }

    /// Execute a `tools/call`. A call that names no tool, or a tool this server
    /// does not have, is a protocol error: `Err` carries the `-32602` message
    /// (D309, the spec's own example). Everything else is a CallToolResult:
    /// bad arguments, scope denials, and core `ApiError`s all surface as
    /// `isError: true` text results the model can read and recover from.
    fn tools_call(&self, params: &Value) -> Result<Value, String> {
        let name = match params.get("name").and_then(Value::as_str) {
            Some(n) => n,
            None => return Err("Invalid params: tools/call is missing the tool `name`".into()),
        };
        // The CallToolRequest schema takes `arguments` as an object or not at
        // all, for roster and legacy names alike; an explicit `null` is
        // neither.
        if !matches!(params.get("arguments"), None | Some(Value::Object(_))) {
            return Err("Invalid params: tools/call `arguments` must be an object".into());
        }

        // D291: a roster tool picks its action and rewrites the arguments
        // into the earlier tool's, then runs exactly that tool's path below.
        if let Some(facade) = roster::find(name) {
            let args = match params.get("arguments") {
                Some(Value::Object(m)) => m.clone(),
                _ => Map::new(),
            };
            let (route, args, padding) = match facade.resolve(args) {
                Ok(resolved) => resolved,
                Err(msg) => return Ok(tool_error("bad_request", msg)),
            };
            let spec = roster::legacy(route.tool);
            if let Some(refusal) = self.scope_refusal(name, route.action, spec) {
                return Ok(refusal);
            }
            let task = args.get("ref").cloned().unwrap_or_default();
            let answer =
                in_roster_terms(route, self.call_spec(spec, &json!({ "arguments": args })));
            return Ok(self.with_nulls_hint(&task, &padding, answer));
        }

        let specs = tool_specs();
        let spec = match specs.iter().find(|s| s.name == name) {
            Some(s) => s,
            None => return Err(format!("Unknown tool: {name}")),
        };
        if let Some(refusal) = self.scope_refusal(name, "", spec) {
            return Ok(refusal);
        }
        Ok(self.call_spec(spec, params))
    }

    /// Scope fence: a write under a read-only scope is refused before the
    /// engine is ever touched (no mutation happens), per action (D291).
    fn scope_refusal(&self, name: &str, action: &str, spec: &ToolSpec) -> Option<Value> {
        if !spec.write || self.scope.allows_write() {
            return None;
        }
        let what = if action.is_empty() {
            format!("tool `{name}`")
        } else {
            format!("tool `{name}` action `{action}`")
        };
        Some(tool_error(
            "bad_request",
            format!(
                "{what} requires write scope, but this MCP server is running \
                 read-only. This cannot be changed from a tool call: the operator must \
                 relaunch the server as `tasqx mcp serve --scope write`."
            ),
        ))
    }

    /// Say which fields a padded `set` did not clear (D325): the clearable
    /// ones sent as `null` that hold a value now. Padding and a clear look the
    /// same on the wire, so a caller who meant the second has to be told.
    fn with_nulls_hint(&self, task: &Value, padding: &[String], mut answer: Value) -> Value {
        if padding.is_empty() || answer["isError"] == json!(true) {
            return answer;
        }
        let read = json!({ "ref": task, "annotations_limit": 0 });
        let Ok(now) = dispatch(self.engine, "task.get", &read) else {
            return answer;
        };
        let holds = |f: &str| !now[f].is_null() && !(f == "tracked" && now[f] == "PT0S");
        let kept: Vec<String> = padding
            .iter()
            .filter(|f| roster::CLEARABLE.contains(&f.as_str()) && holds(f))
            .map(|f| format!("`{f}`"))
            .collect();
        let text = &mut answer["content"][0]["text"];
        let body = text.as_str().and_then(|t| serde_json::from_str(t).ok());
        if let (false, Some(Value::Object(mut body))) = (kept.is_empty(), body) {
            body.insert(
                "nulls_hint".to_string(),
                json!(format!(
                    "not cleared: {}. `set` named every field, so its nulls were read as not \
                     sent. To clear a field, name it in `clear`.",
                    kept.join(", ")
                )),
            );
            *text = json!(Value::Object(body).to_string());
        }
        answer
    }

    /// Run one earlier tool's path: its argument rewrites, the dispatch of
    /// its method, and its presentation.
    fn call_spec(&self, spec: &ToolSpec, params: &Value) -> Value {
        // A refusal here is a refusal BEFORE dispatch: an argument this
        // transport owns and cannot read is not a question the engine can be
        // asked, and answering it anyway would mean running the call to hand
        // back a response in a shape the caller did not ask for.
        let prepared = match self.prepare_args(spec, params) {
            Ok(prepared) => prepared,
            Err(refusal) => return refusal,
        };

        let outcome = dispatch(self.engine, spec.method, &prepared.args);
        self.present(spec, &prepared, outcome)
    }

    /// Everything this transport does to the arguments BEFORE dispatch, in one
    /// place. `tools_call` used to interleave these five rewrites with the
    /// lookup, the fence and the response fitting, and every new tool behavior
    /// landed as another inline `if spec.method == ...` in the middle of it.
    ///
    /// `Err` is a finished `tools/call` result (an `isError` text block), not a
    /// transport error: the only refusal raised here is a transport-only
    /// argument whose VALUE this server cannot read, which the engine will
    /// never see because the key never reaches it.
    fn prepare_args(&self, spec: &ToolSpec, params: &Value) -> Result<PreparedCall, Value> {
        // A JSON `null` is "no arguments", the same reading `check_params`
        // gives a null `params`; substituting `{}` here is what lets the
        // `task.list` defaults below apply to it. Left as `null`, the
        // engine still answered (null is no params to it) but with the full
        // row and no page, past every default this transport supplies.
        let mut args = params
            .get("arguments")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({}));
        self.pin_expected_rev(spec, &mut args);
        self.refuse_cut_body(spec, &args)?;
        let fields_defaulted_by_us = Self::default_list_page(spec, &mut args);
        Self::refuse_pinned_args(spec, &args)?;
        // D235: `stale_refs` is checked in the session's checkout, the
        // directory this server was launched in, never one a caller names.
        if spec.prep.session_workdir {
            // A directory that is not UTF-8 cannot be named in JSON without
            // loss; it sends none, and `stale_refs` stays null.
            let workdir = self.workdir();
            let dir = workdir.as_deref().and_then(std::path::Path::to_str);
            if let (Some(obj), Some(dir)) = (args.as_object_mut(), dir) {
                obj.insert("workdir".to_string(), json!(dir));
            }
        }

        // Arguments this server READS AND DOES NOT FORWARD. The removal is
        // driven by [`TRANSPORT_ONLY_ARGS`] rather than written out per key,
        // so the table is load-bearing instead of a note beside the code: a
        // listed argument is stripped whether or not anything below reads it,
        // and `check_params` — which refuses any key the method does not
        // accept — can never see one. Only the *meaning* is per-argument.
        let mut consumed: Map<String, Value> = Map::new();
        if let Some(obj) = args.as_object_mut() {
            for (_, arg, _) in TRANSPORT_ONLY_ARGS
                .iter()
                .filter(|(tool, _, _)| *tool == spec.name)
            {
                if let Some(v) = obj.remove(*arg) {
                    consumed.insert((*arg).to_string(), v);
                }
            }
        }
        // Default FALSE since D151: the reader of a tool result is the model,
        // and the model reads the view. The second block is that same result
        // restated — measured across 36 hours of transcripts, these two tools
        // sent 150 KB of 373 KB and not one of the 42 calls passed the D72
        // opt-out — so it is now what a script asks for, not what everyone
        // pays for. The view-only answer goes through the budget like any
        // other (see `fit_to_budget`).
        let include_json = consumed
            .get("include_json")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Default true, unlike the one above, and D151 does not touch it:
        // `annotation.add` has echoed its body since before this argument
        // existed (D72/D75) because that echo is the caller's only evidence
        // the body was stored verbatim — it is not a restatement of something
        // the response says elsewhere. `include_body: false` is the opt-out.
        let include_body = consumed
            .get("include_body")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        // D154's two, both false by default and both read the way
        // `include_json` is: a non-boolean falls back to the default rather
        // than being refused, because the default is the smaller answer and a
        // caller who mistyped one of these asked for less, not for something
        // else — unlike `view`, where a defaulted mistake spells a document as
        // a table in front of a person.
        let include_rank = consumed
            .get("include_rank")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let include_preview = consumed
            .get("include_preview")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // D186: true unless the caller said otherwise, like `include_body`
        // above and unlike the two D154 flags — the memory block is the
        // reason this call is worth making twice as expensive, not an extra
        // a caller has to ask for.
        let include_memory = consumed
            .get("include_memory")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        // D222: default true, for the same reason as `include_memory`.
        let include_retro = consumed
            .get("include_retro")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let view = Self::parse_view(&consumed)?;
        self.fill_identity_and_caps(spec, &mut args);

        Ok(PreparedCall {
            args,
            include_json,
            view,
            include_body,
            include_rank,
            include_preview,
            fields_defaulted_by_us,
            include_memory,
            include_retro,
        })
    }

    /// Optimistic concurrency by default: pin an omitted `expected_rev` to the
    /// entity's current rev (`prepare_args`' first rewrite).
    fn pin_expected_rev(&self, spec: &ToolSpec, args: &mut Value) {
        // Optimistic concurrency by default (DESIGN §7): for a modify the server
        // reads `_rev` first and pins it as `expected_rev`, so a task a human
        // edited in another shell yields a `conflict` instead of a silent
        // last-writer-wins clobber. A caller that pins its own `expected_rev`
        // (e.g. re-reading after a conflict) is respected as-is.
        // D165: `annotation.update` guards on the same task `_rev`.
        if let Some(RevPin::Task) = spec.prep.pin_rev {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("expected_rev") {
                    if let Some(rev) = self.current_rev(obj.get("ref")) {
                        obj.insert("expected_rev".to_string(), json!(rev));
                    }
                }
            }
        }

        // The same optimistic-concurrency default one entity over (#135):
        // `memory.update` gets the identical treatment `task.modify` gets
        // above, so `tasqx_update_memory`'s own description ("when omitted,
        // this server reads the doc's current rev and pins it") is true
        // rather than aspirational.
        if let Some(RevPin::Doc(read)) = spec.prep.pin_rev {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("expected_rev") {
                    // D241: a note is read the same way, by its own method.
                    if let Some(rev) = self.current_memory_rev(read, obj.get("id")) {
                        obj.insert("expected_rev".to_string(), json!(rev));
                    }
                }
            }
        }
    }

    /// Refuse a note or doc `body` that is a strict prefix of the stored one:
    /// a cut read written back (D241 addendum, D305).
    fn refuse_cut_body(&self, spec: &ToolSpec, args: &Value) -> Result<(), Value> {
        // D241 addendum: this transport cuts note bodies, and a note has no
        // undo, so a cut read written back would lose the tail for good. A
        // body that is a strict prefix of the stored one is refused here;
        // `note.update` itself stays unguarded for a deliberate shortening.
        let Some(read) = spec.prep.refuse_cut_body else {
            return Ok(());
        };
        let (method, action, noun) = read.parts();
        let Some(obj) = args.as_object() else {
            return Ok(());
        };
        let (Some(id), Some(body)) = (obj.get("id"), obj.get("body").and_then(Value::as_str))
        else {
            return Ok(());
        };
        let held = dispatch(self.engine, method, &json!({ "id": id })).ok();
        let Some(stored) = held.as_ref().and_then(|n| n["body"].as_str()) else {
            return Ok(());
        };
        if stored.len() <= body.len() {
            return Ok(());
        }
        // D305: for a doc ANY shorter body needs the caller's
        // `replace_body: true`. A doc read is cut by the default cap, by the
        // budget the session's own `stale_refs` spend, or by a slice the
        // caller asked for, and a write-back of any of them drops the rest;
        // only the caller knows whether it read the whole.
        let refused = match read {
            CutBodyRead::Note => stored.starts_with(body).then(|| {
                format!(
                    "this body is a prefix of the stored note — probably a cut read; read it \
                     whole with tasqx_browse {action} (max_body_bytes = {}) and resend",
                    stored.len()
                )
            }),
            CutBodyRead::Doc => (obj.get("replace_body").and_then(Value::as_bool) != Some(true))
                .then(|| {
                    format!(
                        "this body is shorter than the stored {noun} ({} of {} bytes) — the read \
                         was probably a slice. Pass `replace_body: true` to replace the whole body, \
                         or read it whole with tasqx_browse {action} (max_body_bytes = {}) and resend",
                        body.len(),
                        stored.len(),
                        stored.len()
                    )
                }),
        };
        match refused {
            Some(message) => Err(tool_error("conflict", message)),
            None => Ok(()),
        }
    }

    /// Supply the transport's page (and, for tasks, the default row) to a
    /// browse tool that named none. Answers whether the default row was supplied here.
    fn default_list_page(spec: &ToolSpec, args: &mut Value) -> bool {
        // The expected_rev pattern a third time, for the one field with no
        // bound: a task's annotations are unbounded text, and the tasks worth
        // reading are the ones that have the most of them, so `task.get`
        // answered whole is how the richest history became the one this
        // transport could not carry. The core keeps answering whole — clients
        // have read it that way since v1 was frozen — and the page size is
        // supplied HERE, where the payload limit actually lives. A caller that
        // names its own page is paged exactly as it asked; what it does NOT
        // get is a response outside the byte budget (D148), because a page is
        // a request about rows and the budget is about bytes.
        // The same pattern for the collection reader, and for the same
        // reason one relation over: `task.list` had no default bound at all,
        // and the escape hatch it did have truncated silently — `count` was
        // the number of rows RETURNED, with no total and no offset anywhere in
        // the answer. Since D110 the core itself clamps an explicit `limit` to
        // `MAX_TASK_LIST_LIMIT` rather than answering whole when asked; the
        // page for an OMITTED limit is still supplied HERE, where the payload
        // limit lives, and `total` / `next_offset` make what was left out both
        // visible and reachable.
        //
        // D152 narrows the ROW the same way and in the same place the page is
        // narrowed, and for the same reason: measured over 36 hours of
        // transcripts, `fields` was never passed, so every list call paid for
        // 22 keys per row to read nine of them. An explicit `fields` of any
        // kind is forwarded untouched — including `fields: []`, which the
        // engine reads as no restriction at all (#76.1) and which is therefore
        // how a caller asks this transport for the whole row. A JSON `null`
        // counts as absent, the D32 reading this file already applies to
        // `view` and `client`.
        let mut fields_defaulted_by_us = false;
        if let Some(ListPage::Tasks) = spec.prep.list_page {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("limit") {
                    obj.insert("limit".to_string(), json!(LIST_PAGE));
                }
                if obj.get("fields").is_none_or(Value::is_null) {
                    obj.insert("fields".to_string(), json!(LIST_DEFAULT_FIELDS));
                    fields_defaulted_by_us = true;
                }
            }
        }
        // D154, the same two moves on the other browse tool. `memory.list`
        // reads an omitted `limit` as "every doc from `offset` on", which is a
        // page that grows with the store — 42.7 KB for 51 docs, measured — so
        // the page is supplied HERE, where the payload limit lives, exactly as
        // above. An explicit `limit` is forwarded untouched, `limit: 0`
        // included: zero is a page of nothing a caller can mean on purpose,
        // and the engine answers it with `total` intact. A JSON `null` counts
        // as absent, the D32 reading this file already applies to `fields` and
        // `view`. The ROW narrowing is not here but in `present`: `memory.list`
        // has no `fields` param to express it as, so the transport does it to
        // the answer instead.
        if let Some(ListPage::Docs) = spec.prep.list_page {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("limit").is_none_or(Value::is_null) {
                    obj.insert("limit".to_string(), json!(MEMORY_LIST_PAGE));
                }
            }
        }
        fields_defaulted_by_us
    }

    /// Refuse an argument [`PINNED_ARGS`] pins for this tool.
    fn refuse_pinned_args(spec: &ToolSpec, args: &Value) -> Result<(), Value> {
        // PINNED_ARGS, for every tool and before anything below fills one
        // in: a pinned argument sent anyway is refused like any unknown key,
        // not silently overwritten — an agent that asked for `high`, or for
        // another tree, must learn it did not get it. The reason is the
        // table's own.
        if let Some(obj) = args.as_object() {
            if let Some((_, key, why)) = PINNED_ARGS
                .iter()
                .find(|(tool, arg, _)| *tool == spec.name && obj.contains_key(*arg))
            {
                return Err(tool_error(
                    "bad_request",
                    format!("unknown argument `{key}` for {}: {why}", spec.name),
                ));
            }
        }
        Ok(())
    }

    /// Read the consumed `view` argument (D146), refusing one it cannot read.
    fn parse_view(consumed: &Map<String, Value>) -> Result<View, Value> {
        // D146, and the one transport-only argument that is not a boolean.
        //
        // An unreadable value is REFUSED rather than defaulted, which is the
        // opposite of what the two booleans above do with a non-boolean — and
        // deliberately so: `include_json: "yes"` defaulted to the block the
        // caller was already getting, while `view: "table"` defaulted would
        // answer a request for a document with the view meant for a model, and
        // the agent finds out when a person reads a reflowed table in a pull
        // request. A JSON `null` counts as absent, the same D32 reading this
        // file already applies to `client` and `actor`, so a client that
        // serializes unset optionals as null keeps the default.
        let view = match consumed.get("view").filter(|v| !v.is_null()) {
            None => View::Markdown,
            Some(v) => match v.as_str() {
                Some("markdown") => View::Markdown,
                Some("card") => View::Card,
                _ => {
                    return Err(tool_error(
                        "bad_request",
                        format!(
                            "`view` takes \"markdown\" or \"card\", not {v}. \"markdown\" is \
                             the default, the rendered view an agent reads; \"card\" is the \
                             fixed-width box card for pasting in front of a person. Both \
                             render the same result, so nothing is lost by retrying with \
                             either one."
                        ),
                    ));
                }
            },
        };
        Ok(view)
    }

    /// The defaults filled in after the transport-only arguments are taken:
    /// the annotation page, the body cap, the add status, the self-report
    /// pins, the client stamp and the actor.
    fn fill_identity_and_caps(&self, spec: &ToolSpec, args: &mut Value) {
        // D220: the brief's task half is `task.get`'s result and takes the
        // same page, so the bisection over it has a ceiling to start from.
        if spec.prep.annotation_page {
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("annotations_limit") {
                    obj.insert("annotations_limit".to_string(), json!(ANNOTATION_PAGE));
                }
            }
        }
        // D148: the per-body cap, on both reads that carry annotation prose.
        // Inserted here and not defaulted in the engine for D63's reason — the
        // bound belongs to the transport that has a payload limit, and
        // `tasqx api` and the CLI keep answering whole bodies.
        //
        // A JSON `null` counts as absent, the D32 reading this file already
        // applies to `view` and `client`: a client that serializes unset
        // optionals as null must get the default, not an uncapped answer.
        // D241 addendum: the same cut on note bodies, smaller on the page.
        if let (Some(cap), Some(obj)) = (spec.prep.body_cap, args.as_object_mut()) {
            if obj.get("max_body_bytes").is_none_or(Value::is_null) {
                obj.insert("max_body_bytes".to_string(), json!(cap));
            }
        }

        // #12, the expected_rev pattern again: lifecycle calls are stamped
        // with the tool captured at initialize, so the start/done events name
        // who did the work even when the agent passes nothing. A caller that
        // supplies its own `client` is respected as-is — but an explicit
        // `client: null` counts as absent, matching the engine's D32 read
        // (clients that serialize unset optionals as null must not lose
        // attribution).
        // D238: an add that names no status takes the session's
        // `mcp.add_status`, and every add names the tool that proposed it.
        if spec.prep.add_status {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("status").is_none_or(Value::is_null) {
                    if let Some(status) = &self.add_status {
                        obj.insert("status".to_string(), json!(status));
                    }
                }
            }
        }
        // D167: `tasqx_add_tokens` records what `tasqx_complete_task`'s
        // self-report records and nothing an agent could raise; the pinned
        // `source` and `confidence` were refused from the caller above.
        // `tool` falls back to the handshake client, as on `task.done`.
        if spec.prep.pin_self_report {
            if let Some(obj) = args.as_object_mut() {
                obj.insert(
                    "source".to_string(),
                    json!(crate::tokens::SOURCE_SELF_REPORT),
                );
                obj.insert(
                    "confidence".to_string(),
                    json!(crate::tokens::CONFIDENCE_MEDIUM),
                );
            }
        }
        if let (Some(key), Some(obj)) = (spec.prep.stamp_client, args.as_object_mut()) {
            if obj.get(key).is_none_or(Value::is_null) {
                if let Some(label) = self.client_label() {
                    obj.insert(key.to_string(), Value::String(label));
                }
            }
        }
        // D140, the same pattern one field over: a caller that names its own
        // `actor` is respected as-is (a fleet with stable agent ids has better
        // names than a connection), and one that names none is stamped with
        // this connection's. D236: the same key is a claim's holder — for the
        // claim calls, for the reads that choose work, and for every call that
        // stops or closes a task another holder may have claimed. A restarted
        // server mints a new id, so its old claims are another holder's; an
        // agent that may reconnect passes a stable `actor`, and `force_claim`
        // is the way past a claim a dead connection left.
        // Derived from the method table: every method that takes `actor`
        // is stamped, so a method gaining one cannot be missed here.
        let takes_actor = crate::dispatch::PARAMS
            .iter()
            .any(|(m, keys, _)| *m == spec.method && keys.contains(&"actor"));
        if takes_actor {
            if let Some(obj) = args.as_object_mut() {
                if obj.get("actor").is_none_or(Value::is_null) {
                    obj.insert(
                        "actor".to_string(),
                        Value::String(self.connection_id.clone()),
                    );
                }
            }
        }
    }

    /// The card options every card this transport draws is drawn with (D146).
    ///
    /// Always `Borders::Unicode`, never read off a capability: `Borders::Ascii`
    /// exists for a destination that mangles box-drawing glyphs — a legacy
    /// console, a proportional font — and there is no such destination here.
    /// An MCP response is read in a chat surface, and this server has no
    /// terminal to ask about anyway. `now` is the caller's, stamped once in
    /// `present`, so a card and the detail view beside it cannot disagree
    /// about what "2 hours ago" means.
    fn card_opts(&self, now: jiff::Timestamp) -> crate::markdown::CardOpts {
        crate::markdown::CardOpts {
            detail: crate::markdown::DetailOpts {
                time: self.time_format,
                now,
            },
            borders: crate::markdown::Borders::Unicode,
        }
    }

    /// Fit the dispatch outcome into a tool response — the post-dispatch half
    /// of the seam `prepare_args` is the pre-dispatch half of.
    fn present(&self, spec: &ToolSpec, prepared: &PreparedCall, outcome: DispatchOutcome) -> Value {
        match outcome {
            Ok(result) => self.present_ok(spec, prepared, result),
            Err(e) => {
                let code = serde_json::to_value(e.code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "internal".to_string());
                let message = mcp_surface_message(e.message, e.data.as_ref());
                tool_error_with_data(&code, message, e.data)
            }
        }
    }

    /// [`Self::present`] for a call the engine answered.
    fn present_ok(&self, spec: &ToolSpec, prepared: &PreparedCall, mut result: Value) -> Value {
        // D154: the bm25 float, dropped from every hit unless the
        // caller asked for it. FIRST, before anything below measures
        // or renders: the brief hands its result to
        // `fit_brief_to_budget`, so a strip that ran afterwards would
        // leave the JSON block the caller paid for wider than the one
        // this is supposed to send. The re-dispatched candidates that
        // bisection measures need no strip of their own — they are
        // rendered and never serialized, and `markdown` prints no
        // `rank`.
        //
        // Keyed on the method, so the default of `false` for the
        // sixteen tools that do not advertise the argument can never
        // reach a result that has nothing to do with memory.
        if let (false, Some(at)) = (prepared.include_rank, spec.present.strip_rank_at) {
            strip_rank(result.pointer_mut(at));
        }
        // D222: the retrospective, on every completion. A read-scope
        // connection never gets here (the write gate above refuses the
        // tool), so the block is write-scope only by construction.
        if spec.present.retro && prepared.include_retro {
            result["retro"] = json!(RETRO);
        }
        if spec.present.closing_card && prepared.view == View::Card {
            return self.closing_card(result);
        }
        if let Some(render) = &spec.present.render {
            return self.rendered(render, prepared, result);
        }
        Self::narrow_rows(spec, prepared, &mut result);
        self.add_working_rulings(spec, prepared, &mut result);
        // D292: the budget holds for a page the caller sized too; an
        // explicit `limit` is a ceiling, not a promise, and `next_offset`
        // names the first row it did not send.
        if let Some(rows_key) = paged_rows(spec.method) {
            return self.fit_list_to_budget(result, &prepared.args, rows_key);
        }
        if spec.present.fit_body {
            return Self::fit_body_to_budget(&prepared.args, result);
        }
        // D186: the same addendum on the task a caller just created,
        // scoped to the project it actually landed in (`task.add`'s
        // own `project` field, D21) rather than the session's —
        // a task can be filed under a project the session is not in.
        if spec.present.created_rulings {
            let titles = self.rulings_titles(result["project"].as_str());
            if !titles.is_empty() {
                result["rulings"] = json!(titles);
            }
        }
        // D186: `tasqx_start_timer` gains the same memory half
        // `task.brief` computes, at a smaller page (D186's own
        // `START_MEMORY_LIMIT`) — the call an agent that skips
        // `task.brief` actually makes. A failed read-back (the ref
        // could not be re-resolved, which `task.start` above already
        // proved possible) is silently omitted rather than failing a
        // completed start, the same degradation D153's card read
        // uses.
        if spec.present.start_memory && prepared.include_memory {
            if let Ok(mut memory) = self
                .engine
                .task_start_memory(&prepared.args, Some(START_MEMORY_LIMIT))
            {
                // D154's own rank strip, inline: `tasqx_start_timer`
                // advertises no `include_rank` of its own — a caller
                // wanting the bm25 float already has `task.brief` and
                // `tasqx_search_memory` for it — so there is no
                // opt-in to check and the float is dropped every time.
                strip_rank(memory.get_mut("hits"));
                result["memory"] = memory;
            }
        }
        tool_ok(&result)
    }

    // D153: the closing card, drawn from the task as it is
    // AFTER completion, so it carries the Delivered row and the
    // check states. `task.done`'s frozen result has no task in it
    // to render, so the task is read back here with the same
    // annotation bounds the transport gives `task.get` — the card
    // is the one `tasqx_get_task view: "card"` would draw. A
    // failed re-read leaves the view empty, which
    // `tool_ok_with_view` degrades to the plain JSON: presentation
    // cannot make a completion that really happened look broken.
    //
    // No bisection: a card has no page to cut, its lines are fixed
    // 72-column geometry and only its row COUNT (checks, blockers,
    // dependents) can grow. So the budget is a single measure —
    // card plus JSON — and a card that would breach it is replaced
    // by a one-line notice naming the read that draws it. The JSON
    // is what must arrive, and a block the caller asked for is
    // never dropped silently (D72).
    fn closing_card(&self, result: Value) -> Value {
        let card_opts = self.card_opts(crate::clock::now());
        let read = json!({
            "ref": result["short_id"],
            "annotations_limit": ANNOTATION_PAGE,
            "max_body_bytes": ANNOTATION_BODY_CAP,
        });
        let mut card = dispatch(self.engine, "task.get", &read)
            .map(|task| fence(&crate::markdown::task_card(&task, &card_opts)))
            .unwrap_or_default();
        let json_len = serde_json::to_string(&result).map(|s| s.len()).unwrap_or(0);
        if card.len() + json_len > RESPONSE_BUDGET_BYTES {
            card = format!(
                "Closing card omitted: with the completion result it would exceed \
                     this tool's response budget. `tasqx_get_task` with `ref: {}` and \
                     `view: \"card\"` draws it.\n",
                result["short_id"]
            );
        }
        tool_ok_with_view(card, &result)
    }

    /// The three rendered surfaces: the brief, the pick and the task detail,
    /// each spelled as the caller asked and fitted to the budget.
    fn rendered(&self, render: &Render, prepared: &PreparedCall, result: Value) -> Value {
        match render {
            // The one rendered surface. Keyed on the method rather than the
            // tool name to match the `task.modify`/`task.start` checks
            // above; exactly one tool maps to `task.get`, so this is the
            // same set either way.
            Render::Brief => {
                let now = crate::clock::now();
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now,
                };
                let card_opts = self.card_opts(now);
                // Only the TASK half is a card. The tail — what each
                // prerequisite concluded, what this releases, what the
                // store remembers — is the markdown it always was, and is
                // appended OUTSIDE the fence, because a fence around prose
                // is a code block around sentences.
                let render = |r: &Value| match prepared.view {
                    View::Markdown => crate::markdown::task_brief(r, &opts),
                    View::Card => {
                        let card = fence(&crate::markdown::task_card(r, &card_opts));
                        card + &crate::markdown::brief_tail_text(r)
                    }
                };
                self.fit_brief_to_budget(result, &prepared.args, &render, prepared.include_json)
            }
            // D213: small by construction (one summary, at most five
            // 200-character notes and the active tasks), so no budget
            // bisection; the view leads and the JSON follows on request.
            Render::Next => {
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now: crate::clock::now(),
                };
                let view = crate::markdown::task_next(&result, &opts);
                if prepared.include_json {
                    tool_ok_with_view(view, &result)
                } else {
                    tool_ok_text(&view)
                }
            }
            Render::Detail => {
                // Stamped HERE, never inside the renderer: that is what
                // keeps `task_detail` and `task_card` pure and their golden
                // tests stable.
                let now = crate::clock::now();
                let opts = crate::markdown::DetailOpts {
                    time: self.time_format,
                    now,
                };
                let card_opts = self.card_opts(now);
                // D146: one renderer chosen here, then handed to the budget
                // whole, so D66's three steps run over whichever view the
                // caller asked for instead of being written twice.
                let render = |r: &Value| match prepared.view {
                    View::Markdown => crate::markdown::task_detail(r, &opts),
                    View::Card => fence(&crate::markdown::task_card(r, &card_opts)),
                };
                // The view-only answer (D151's default) runs the SAME
                // budget, and this is where it used to return early
                // instead: unbounded but for D148's body cap, which as an
                // opt-in was survivable and as the default would hand a
                // client a twenty-annotation page of 16 KB bodies. What it
                // does not get is the omission notice — nothing the caller
                // asked for was dropped, and saying "both blocks together
                // exceeded this tool's response budget" over a 400-byte
                // answer is a false sentence AND a ~300-byte bill.
                self.fit_to_budget(result, &prepared.args, &render, prepared.include_json)
            }
        }
    }

    /// The row narrowings this transport applies to an answer it widened or
    /// that the caller opted out of: the annotation body echo, the default
    /// task row's nulls and the browse page's doc rows.
    fn narrow_rows(spec: &ToolSpec, prepared: &PreparedCall, result: &mut Value) {
        // The opt-out half of D72/D75's echo: the caller already holds
        // every byte of `body` (it is right there in the request this
        // is a response to), so a caller who says so gets a length
        // rather than the bytes again. The frozen `annotation.add`
        // result itself is untouched by this — `dispatch` still
        // returns the full ANNOTATION shape D56 froze, and a caller of
        // `tasqx api` always gets it whole; only this transport's OWN
        // presentation of it is rewritten, on request.
        if spec.present.body_opt_out && !prepared.include_body {
            if let Some(body_len) = result["annotation"]["body"].as_str().map(str::len) {
                if let Some(obj) = result["annotation"].as_object_mut() {
                    obj.remove("body");
                    obj.insert("body_bytes".to_string(), json!(body_len));
                }
            }
        }
        // The other half of D152's default row: a key the caller
        // never named AND whose value is null says nothing, so it is
        // dropped. Before the budget below, not after, so the fit
        // counts the bytes actually sent. Rows under an explicit
        // `fields` are byte-identical to `dispatch`'s own, nulls
        // included — this transport narrows only what it widened.
        if prepared.fields_defaulted_by_us {
            if let Some(rows) = result.get_mut("tasks").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(obj) = row.as_object_mut() {
                        obj.retain(|_, v| !v.is_null());
                    }
                }
            }
        }
        // D154's row narrowing, D152's one relation over and done
        // HERE rather than in the arguments because `memory.list` has
        // no projection param to ask with: the four kept keys are what
        // a browse page is read for — which doc, what it is called,
        // where it came from, how fresh it is — and the five dropped
        // ones are `project`, `created`, `_rev` and the
        // 160-character `body_preview`/`body_truncated` pair that made
        // one call 42.7 KB. Unlike a default `task.list` row, a null
        // is KEPT: these four are the row's identity, and a shape that
        // changes with the data is one a caller has to probe. A doc is
        // read whole with `tasqx_get_memory`, which is what the tool
        // description says to do.
        if spec.present.narrow_docs && !prepared.include_preview {
            if let Some(rows) = result.get_mut("docs").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(obj) = row.as_object_mut() {
                        obj.retain(|k, _| {
                            matches!(k.as_str(), "id" | "title" | "source" | "modified")
                        });
                    }
                }
            }
        }
    }

    /// D186: the standing-rulings addendum on an `@working` task page.
    fn add_working_rulings(&self, spec: &ToolSpec, prepared: &PreparedCall, result: &mut Value) {
        // D186: the tiny standing-rulings addendum, on the one page
        // `tasqx_list_tasks` returns for picking work — the filter's
        // own `@working` keyword, not a second argument, is what asks
        // for it, so an agent gets it from the call `TRACK` already
        // tells it to make. Scoped to the SESSION's own project
        // (workdir or default, `session_rulings`'s own inference,
        // D157) rather than the union of whatever projects the page
        // happens to list — the same project `initialize`'s own
        // rulings section already answers for. Before the budget
        // below, like the two narrowings above, so an oversized page
        // spends this addendum's bytes on the same bisection.
        if spec.present.working_rulings
            && prepared
                .args
                .get("filter")
                .and_then(Value::as_str)
                .is_some_and(|f| f.contains("@working"))
        {
            // D235: the project alone — no standing doc is read
            // or verified for a task list.
            let project = self
                .engine
                .session_project(self.workdir().as_deref())
                .ok()
                .flatten()
                .map(|(name, _)| name);
            let titles = self.rulings_titles(project.as_deref());
            if !titles.is_empty() {
                result["rulings"] = json!(titles);
            }
        }
    }

    /// Fit a `task.get` response to [`RESPONSE_BUDGET_BYTES`], spending the
    /// duplicate JSON block before it spends any of the history.
    ///
    /// **Every answer, whatever page size it named (D148).** D66 exempted a
    /// caller who passed `annotations_limit`, on the argument that a request
    /// second-guessed is a caller who can never fetch a big page on purpose.
    /// Measured in the field, the exemption was not an escape hatch but the
    /// default failure: `{ref: 609, include_json: false, annotations_limit: 5}`
    /// answered 244,633 bytes against this 24,576-byte budget and the client
    /// refused the tool result, and the only way to discover the exemption was
    /// to trip it. The deliberate escape is now an argument that says what it
    /// does — `max_body_bytes`, named on the response that was cut — and a page
    /// the caller asked for is still answered in full whenever it fits, which
    /// is every ordinary read.
    ///
    /// # The order the budget spends in
    ///
    /// Under the default (D151) there is no JSON block to spend, so step 1 does
    /// not apply and the search starts at step 2 — the view alone at the page in
    /// hand, then a smaller page. `include_json` is the parameter that says
    /// which of the two runs; the steps themselves are the same either way.
    ///
    /// 1. both blocks at the page in hand — an ordinary task never notices this
    ///    function exists;
    /// 2. the view alone at that same page, because on a task whose bulk is
    ///    annotation prose the second block is that prose *again* (D49 renders
    ///    the same result twice, once formatted and once as escaped JSON), and
    ///    paying for a duplicate in history the reader never sees is the worse
    ///    trade;
    /// 3. the view alone, halving to a floor of one whole annotation.
    ///
    /// Dropping the JSON is a one-way door inside a single response: once gone
    /// it stays gone while the page shrinks, so the answer cannot flip shape
    /// halfway through its own search. D49's ordering is what makes this safe —
    /// the view leads *because* it is the block a model reads, so the block that
    /// survives is the one that was already doing the work.
    ///
    /// Bisection rather than extrapolation: bodies vary by orders of magnitude,
    /// so a size-per-row taken from the newest annotations is wrong in exactly
    /// the case that matters, while a measured yes/no per candidate is never
    /// wrong. Five dispatches is the worst case, each a read of one task from a
    /// local store, and only ever on a task already large enough to have failed
    /// outright.
    ///
    /// The floor is one whole annotation, and one annotation is now bounded
    /// too. D63 stopped here because the only lever below the floor was cutting
    /// a body, and prose that stops mid-sentence with nothing marking the cut is
    /// worse than an oversized answer — a judgement about an UNMARKED cut, and
    /// still the right one. [`ANNOTATION_BODY_CAP`] cuts with a marker carrying
    /// the body's real size and the exact call that returns every byte of it,
    /// so the floor sits under this budget by construction. It exceeds it only
    /// when the caller raised `max_body_bytes` themselves, which is the escape
    /// and is documented on that parameter.
    ///
    /// The bisection's upper bound is the page size in `args` — the caller's
    /// own, or the default this transport inserted — never the constant. Using
    /// [`ANNOTATION_PAGE`] would re-cut an explicit `annotations_limit: 40`
    /// down to 20 before measuring anything, turning the bound into a second
    /// page size the caller never asked for.
    ///
    /// `render` is a parameter rather than the fixed call to `task_detail` it
    /// once was, because D146 gave the answer a second spelling: the steps
    /// above are about how many BYTES a view costs and nothing about which view
    /// it is, so the card runs the identical budget instead of a second copy of
    /// it that would be the one nobody tests.
    fn fit_to_budget(
        &self,
        first: Value,
        args: &Value,
        render: &dyn Fn(&Value) -> String,
        include_json: bool,
    ) -> Value {
        let json_len = |result: &Value| serde_json::to_string(result).map(|s| s.len()).unwrap_or(0);

        // The finished text is what is measured and what is sent: the notice
        // only exists when a JSON block the caller ASKED FOR was dropped (D72,
        // D151). Measuring the bare view and appending the notice afterwards is
        // how a view landing just under the limit once produced a response just
        // over it — the payload bound defeated by the sentence explaining it.
        let finish = |view: &str| {
            if include_json {
                view_only_text(view)
            } else {
                view.to_string()
            }
        };
        let fits = |view: &str| finish(view).len() <= RESPONSE_BUDGET_BYTES;
        let close = |view: &str| tool_ok_text(&finish(view));

        let view = render(&first);
        if include_json && view.len() + json_len(&first) <= RESPONSE_BUDGET_BYTES {
            return tool_ok_with_view(view, &first);
        }
        // Step 2: the same page, without the duplicate.
        if fits(&view) {
            return close(&view);
        }

        // Step 3: the largest page that fits, found by BISECTION rather than by
        // halving until something works. Halving lands on a power-of-two
        // fraction of the starting page and stops there, which on the shape
        // that provoked all this — a handful of very long bodies — overshoots
        // by a factor of two: it would show two annotations where four fit.
        // Same number of dispatches, an answer that is actually the largest.
        //
        // `hi` is the page this answer was produced at — the caller's explicit
        // `annotations_limit` or the default inserted for them — because the
        // search is for the largest page that fits AT OR BELOW what was asked
        // for. A caller who named 0 asked for a task's fields without its
        // history, and there is no page left to cut: whatever the view costs is
        // the task itself, and step 2 has already answered it.
        let mut view = view;
        let mut lo = 1u64;
        let mut hi = args
            .get("annotations_limit")
            .and_then(Value::as_u64)
            .unwrap_or(ANNOTATION_PAGE);
        if hi == 0 {
            return if fits(&view) {
                close(&view)
            } else {
                too_large(
                    finish(&view).len(),
                    "the task's own fields",
                    TASK_FIELDS_LEVER,
                )
            };
        }
        let mut best: Option<String> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let mut retry = args.clone();
            match retry.as_object_mut() {
                Some(obj) => obj.insert("annotations_limit".to_string(), json!(mid)),
                // Unreachable for a real call — `args` is the tool's arguments
                // object — and a fall-through beats a panic in a presentation
                // path that must never make a working call look broken.
                None => break,
            };
            let Ok(candidate) = dispatch(self.engine, "task.get", &retry) else {
                break;
            };
            let rendered = render(&candidate);
            if fits(&rendered) {
                best = Some(rendered);
                lo = mid + 1;
            } else {
                // `mid` is the floor and it still does not fit: one whole
                // annotation is larger than the budget, and cutting into a body
                // is the one thing this will not do.
                if mid == 1 {
                    view = rendered;
                    break;
                }
                hi = mid - 1;
            }
        }
        // D148's escape stands: a caller who raised `max_body_bytes` past the
        // default asked for one whole note on purpose. Under the default cap a
        // floor still over the budget is the task's own fields (D292).
        let raised = args
            .get("max_body_bytes")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > ANNOTATION_BODY_CAP);
        match best {
            Some(best) => close(&best),
            None if raised || fits(&view) => close(&view),
            None => too_large(
                finish(&view).len(),
                "the task's own fields",
                TASK_FIELDS_LEVER,
            ),
        }
    }

    /// Fit a `task.brief` response to [`RESPONSE_BUDGET_BYTES`] (D136, D220).
    ///
    /// D66's steps, one method over: both blocks if they fit, then the rendered
    /// view alone, then the largest `memory_limit` that fits, then — with no
    /// memory left — the largest annotation page that fits, each found by
    /// bisection rather than by halving. Under D151's default there is no JSON
    /// block to spend, so the first step is skipped and the view alone is what
    /// is measured — `include_json` says which.
    ///
    /// Memory goes before history because the brief is read BEFORE starting:
    /// a search hit is a snippet of something stored elsewhere, while the
    /// task's own notes are what the work is. The neighbourhood is never cut —
    /// a brief that dropped the prerequisite's outcome for room would have
    /// dropped the more valuable half.
    ///
    /// A caller that named its own `memory_limit` keeps that page: a request
    /// second-guessed is a caller who can never ask for a big page on purpose.
    /// It is not an exemption from the budget (D220). The memory page was the
    /// only lever once, so the exemption sent an oversized brief whole, and
    /// so did a brief whose TASK half was the overflow — a long history left
    /// the bisection nothing to pull. The annotation page is that second
    /// lever, and the caller's own page is its ceiling, as on `task.get`
    /// (D148).
    ///
    /// The floor is the smallest candidate, never the first: zero memory hits
    /// and zero annotations, a brief that still carries the task, its
    /// Description and Delivered notes and what its prerequisites decided. If
    /// even that does not fit, the caller raised `max_body_bytes` themselves,
    /// which is the escape D148 documents.
    ///
    /// `render` is the caller's chosen view (D146), for `fit_to_budget`'s
    /// reason: the lever and the measurement are the same whichever way the
    /// task half is spelled.
    fn fit_brief_to_budget(
        &self,
        first: Value,
        args: &Value,
        render: &dyn Fn(&Value) -> String,
        include_json: bool,
    ) -> Value {
        let json_len = |result: &Value| serde_json::to_string(result).map(|s| s.len()).unwrap_or(0);
        // [`McpServer::fit_to_budget`]'s trio, for its reasons: the notice is
        // part of what is measured, and it exists only where a JSON block the
        // caller asked for was dropped (D72, D151).
        let finish = |view: &str| {
            if include_json {
                brief_view_only_text(view)
            } else {
                view.to_string()
            }
        };
        let fits = |view: &str| finish(view).len() <= RESPONSE_BUDGET_BYTES;
        let close = |view: &str| tool_ok_text(&finish(view));

        let view = render(&first);
        if view.len() + json_len(&first) <= RESPONSE_BUDGET_BYTES {
            // Fits whole: two blocks when asked for, the bare view otherwise —
            // with no notice either way, since nothing was dropped.
            return if include_json {
                tool_ok_with_view(view, &first)
            } else {
                tool_ok_text(&view)
            };
        }
        if fits(&view) {
            return close(&view);
        }

        // The largest value of `key` in `0..=hi` whose brief fits, or the
        // rendered floor when none does. Bisection for `fit_to_budget`'s
        // reason: a size per row extrapolated from a few is wrong exactly when
        // bodies vary, and a measured yes/no per candidate never is.
        let largest_fitting =
            |base: &Value, key: &str, hi: u64| -> Result<String, Option<String>> {
                let (mut lo, mut hi) = (0u64, hi);
                let mut best = None;
                while lo <= hi {
                    let mid = lo + (hi - lo) / 2;
                    let mut retry = base.clone();
                    match retry.as_object_mut() {
                        Some(obj) => obj.insert(key.to_string(), json!(mid)),
                        None => break,
                    };
                    let Ok(candidate) = dispatch(self.engine, "task.brief", &retry) else {
                        break;
                    };
                    let rendered = render(&candidate);
                    if fits(&rendered) {
                        best = Some(rendered);
                        lo = mid + 1;
                    } else if mid == 0 {
                        return best.ok_or(Some(rendered));
                    } else {
                        hi = mid - 1;
                    }
                }
                best.ok_or(None)
            };

        let mut base = args.clone();
        let named_own_limit = args.get("memory_limit").is_some_and(|v| !v.is_null());
        if !named_own_limit {
            // The ceiling is the page this bisection is shrinking: the
            // default, five since D154, because a caller who named one is not
            // on this branch. Bisecting from ten would spend two dispatches
            // measuring pages the engine was never asked for.
            match largest_fitting(&base, "memory_limit", crate::engine::BRIEF_MEMORY_LIMIT) {
                Ok(best) => return close(&best),
                Err(_) => {
                    if let Some(obj) = base.as_object_mut() {
                        obj.insert("memory_limit".to_string(), json!(0));
                    }
                }
            }
        }
        // `prepare_args` always inserts a page, so the fallback is for a call
        // that never went through it.
        let page = args
            .get("annotations_limit")
            .and_then(Value::as_u64)
            .unwrap_or(ANNOTATION_PAGE);
        match largest_fitting(&base, "annotations_limit", page) {
            Ok(best) => close(&best),
            Err(floor) => {
                let floor = floor.unwrap_or(view);
                if fits(&floor) {
                    close(&floor)
                } else {
                    too_large(
                        finish(&floor).len(),
                        "the brief with no memory and no annotations",
                        TASK_FIELDS_LEVER,
                    )
                }
            }
        }
    }

    /// Fit a paged read ([`paged_rows`]) to [`RESPONSE_BUDGET_BYTES`] by
    /// re-cutting the page in hand.
    ///
    /// For every caller, a named `limit` too (D292): the limit is a ceiling,
    /// and a cut page says where the rest starts in `next_offset`, so nothing
    /// is lost by cutting it.
    ///
    /// # Why this re-cuts instead of re-dispatching
    ///
    /// `limit` is a *prefix* of a fully determined order — `compare_by` ends on
    /// an unconditional `short_id`, so there are no ties left for a second
    /// query to resolve differently. The `k`-row answer is therefore
    /// byte-identical to what the engine would return for `limit: k`, and can
    /// be produced by truncating the array already in hand. D66's bisection
    /// re-dispatches because a `task.get` page is taken from the *newest* end
    /// and a shorter page is not a prefix of a longer one; here it is. The
    /// difference is worth the paragraph: the first version of this function
    /// did re-dispatch, which is up to seven whole-store scans per call to
    /// answer a question the first scan had already answered — invisible at
    /// 233 tasks (re-measured warm, both versions land at the same 38 ms for
    /// nine reads) and linear in the store from there. Re-cutting is not a
    /// speed trick either way; it is the version whose answer is exact by
    /// construction rather than by a second query agreeing with the first.
    ///
    /// `count` and `next_offset` are recomputed with the array, because a
    /// shortened page whose own count still describes the long one is the
    /// silent-drop shape this whole entry exists to remove. `total` is a
    /// property of the filter and does not move.
    ///
    /// There is no notice block and there does not need to be one:
    /// `task.list` answers `total` and `next_offset`, so a shortened response
    /// states the elision in its own machine-readable shape and names the
    /// offset that reaches the rest — where `task.get` had to say it in prose
    /// because a rendered view has nowhere else to put it. That also keeps
    /// this tool's single content block parseable as the frozen result, which
    /// the conformance guard reads.
    ///
    /// The floor is one whole row: below it the only lever left is cutting a
    /// row in half, and a row that stops mid-field is no answer. A page whose
    /// first row alone is over the budget is refused (D292), naming the
    /// projection that makes it fit ([`row_lever`]).
    fn fit_list_to_budget(&self, first: Value, args: &Value, rows_key: &str) -> Value {
        let size = |result: &Value| serde_json::to_string(result).map(|s| s.len()).unwrap_or(0);
        if size(&first) <= RESPONSE_BUDGET_BYTES {
            return tool_ok(&first);
        }

        let rows = match first.get(rows_key).and_then(Value::as_array) {
            Some(rows) if !rows.is_empty() => rows.clone(),
            // No row to cut: the answer's own fields are what is over.
            _ => {
                return too_large(
                    size(&first),
                    "the answer's own fields, such as the echoed query,",
                    "send a shorter `query` or `filter`",
                )
            }
        };
        // Every other key is carried through unchanged (#233): `total`,
        // `store_empty` and a search's `matched` describe the STORE or the
        // query, not this page, so re-cutting the array never changes them.
        // A cut page says where the rest starts (D292).
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let cut = |k: usize| -> Value {
            let mut page = first.clone();
            page[rows_key] = json!(rows[..k].to_vec());
            page["count"] = json!(k);
            if k < rows.len() {
                page["next_offset"] = json!(offset + k as u64);
                if let Some(was) = first.get("has_more").and_then(Value::as_bool) {
                    let cut_counted = rows[k..].iter().any(|h| counted_hit(h, &first, &rows));
                    page["has_more"] = json!(was || cut_counted);
                }
            }
            page
        };

        // Bisection rather than halving, for the reason D66 records: halving
        // lands on a power-of-two fraction of the page and stops there, which
        // on a store of few-and-enormous rows returns a fraction of what fits.
        // Each candidate here is a serialization, not a query.
        let (mut lo, mut hi) = (1usize, rows.len());
        let mut best: Option<Value> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let candidate = cut(mid);
            if size(&candidate) <= RESPONSE_BUDGET_BYTES {
                best = Some(candidate);
                lo = mid + 1;
            } else {
                if mid == 1 {
                    return row_too_large(rows_key, offset, size(&candidate), &rows[0]);
                }
                hi = mid - 1;
            }
        }
        tool_ok(&best.unwrap_or(first))
    }

    /// Fit a `memory.get` answer to [`RESPONSE_BUDGET_BYTES`] (D305).
    fn fit_body_to_budget(args: &Value, first: Value) -> Value {
        match fit_doc(args, first) {
            Ok(doc) => tool_ok(&doc),
            Err(refusal) => refusal,
        }
    }

    /// The captured clientInfo as one display string, `"<name> <version>"`
    /// (or just the name when the version is absent/empty). `None` until a
    /// client introduces itself with a non-empty name — injecting an empty
    /// string would trip the engine's D35 empty-string refusal.
    fn client_label(&self) -> Option<String> {
        let info = self.client_info.borrow();
        let name = info.as_ref()?.get("name")?.as_str()?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        match info.as_ref()?.get("version").and_then(Value::as_str) {
            Some(v) if !v.trim().is_empty() => Some(format!("{name} {v}")),
            _ => Some(name),
        }
    }

    /// Up to [`TASK_RULINGS_TITLES`] titles for `project` (D186): its standing
    /// docs if it has any, else its newest — the same "standing if there is
    /// one, else newest" `session_rulings` (#96/D157) already answers, run
    /// here through `memory.list` rather than a second SQL statement because
    /// the project this addendum scopes to is data a CALLER supplied
    /// (`task.add`'s own resolved `project`), not the workdir `session_rulings`
    /// infers. `None` skips the call rather than reading every project's
    /// standing docs: an unscoped result here would answer a wider question
    /// than the tiny one this addendum exists to answer.
    fn rulings_titles(&self, project: Option<&str>) -> Vec<String> {
        let Some(project) = project else {
            return Vec::new();
        };
        let read = |standing: Option<bool>| -> Vec<Value> {
            let mut params = json!({ "project": project, "limit": TASK_RULINGS_TITLES });
            if let Some(flag) = standing {
                params["standing"] = json!(flag);
            }
            dispatch(self.engine, "memory.list", &params)
                .ok()
                .and_then(|r| r["docs"].as_array().cloned())
                .unwrap_or_default()
        };
        let mut docs = read(Some(true));
        if docs.is_empty() {
            docs = read(None);
        }
        docs.iter()
            .filter_map(|d| d["title"].as_str())
            .map(str::to_string)
            .collect()
    }

    /// Read a task's current `_rev` via `task.get` for the optimistic-concurrency
    /// guard. Returns `None` if the ref is missing or does not resolve — the
    /// subsequent `task.modify` then surfaces the real error (e.g. `not_found`).
    fn current_rev(&self, ref_val: Option<&Value>) -> Option<i64> {
        let ref_val = ref_val?;
        let got = dispatch(self.engine, "task.get", &json!({ "ref": ref_val })).ok()?;
        got.get("_rev").and_then(Value::as_i64)
    }

    /// `memory.update`'s counterpart to [`Self::current_rev`]: read a doc's
    /// current `rev` by id, for the same server-side auto-pin.
    fn current_memory_rev(&self, read: &str, id_val: Option<&Value>) -> Option<i64> {
        let id_val = id_val?;
        let got = dispatch(self.engine, read, &json!({ "id": id_val })).ok()?;
        got.get("_rev").and_then(Value::as_i64)
    }
}

/// Serialize the tool registry into the `tools/list` array shape, including
/// read/write behavior hints so the host can apply its confirmation policy.
///
/// Scope-filtered: a read-only session advertises only the read tools, so a
/// read-only agent is never shown a write tool it would always be refused.
/// One `tools/list` entry.
fn tool_entry(
    name: &str,
    description: &str,
    schema: &Value,
    (write, destructive, idempotent): (bool, bool, bool),
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": {
            "title": name,
            "readOnlyHint": !write,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": false
        }
    })
}

/// The roster as this session lists it: the scope drops the writes, the
/// profile narrows to the core tools, and `legacy` adds the earlier names
/// the roster does not keep, each marked deprecated (D291).
fn tools_list(scope: Scope, profile: Profile, legacy: bool) -> Vec<Value> {
    let mut out: Vec<Value> = roster::FACADES
        .iter()
        .filter(|f| !f.write() || scope.allows_write())
        .filter(|f| profile == Profile::Full || f.core)
        .map(|f| {
            let schema = match (legacy, tool_specs().iter().find(|s| s.name == f.name)) {
                (true, Some(earlier)) => &with_earlier_keys(roster::schema_of(f), &earlier.schema),
                _ => roster::schema_of(f),
            };
            tool_entry(
                f.name,
                f.description,
                schema,
                (f.write(), f.destructive(), f.idempotent()),
            )
        })
        .collect();
    if legacy {
        for s in tool_specs()
            .iter()
            .filter(|s| !s.write || scope.allows_write())
            .filter(|s| roster::find(s.name).is_none())
        {
            let description = match roster::replacement(s.name) {
                Some((tool, how)) => format!("Deprecated: use `{tool}`{how}. {}", s.description),
                None => s.description.to_string(),
            };
            out.push(tool_entry(
                s.name,
                &description,
                &s.schema,
                (s.write, s.destructive, s.idempotent),
            ));
        }
    }
    out
}

/// D291: a roster tool that kept an earlier tool's name, listed under
/// `--legacy-tools` with the earlier keys it no longer lists at the top level
/// (`add_task`'s `estimate`, `complete_task`'s token counts). The calls were
/// always understood; a client written against the earlier listing now sees
/// them advertised again.
fn with_earlier_keys(schema: &Value, earlier: &Value) -> Value {
    let mut merged = schema.clone();
    if let (Some(props), Some(old)) = (
        merged["properties"].as_object_mut(),
        earlier["properties"].as_object(),
    ) {
        for (key, prop) in old {
            props.entry(key.clone()).or_insert_with(|| prop.clone());
        }
    }
    merged
}

/// Drop the fused `rank` and `score` from every hit in `hits` (D154, D196:
/// `score` is the same number, negated). Anything but an array is left alone.
fn strip_rank(hits: Option<&mut Value>) {
    for hit in hits.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(obj) = hit.as_object_mut() {
            obj.remove("rank");
            obj.remove("score");
        }
    }
}

/// A successful `tools/call` result: the core method's JSON result carried as
/// text content.
fn tool_ok(result: &Value) -> Value {
    json!({
        "content": [
            { "type": "text", "text": serde_json::to_string(result).unwrap_or_default() }
        ],
        "isError": false
    })
}

/// A successful `tools/call` result carrying a rendered human view ahead of the
/// machine-readable JSON.
///
/// Order is deliberate. Clients that surface only the first block prominently
/// then surface the readable one, and a model reading in order takes its cue
/// from what leads. An empty view degrades to [`tool_ok`]: presentation must
/// never be able to make a working call look broken.
fn tool_ok_with_view(view: String, result: &Value) -> Value {
    if view.is_empty() {
        return tool_ok(result);
    }
    json!({
        "content": [
            { "type": "text", "text": view },
            { "type": "text", "text": serde_json::to_string(result).unwrap_or_default() }
        ],
        "isError": false
    })
}

/// Wrap a block in a `text` code fence — D146's card, ready to be pasted.
///
/// The fence is not decoration. A 72-column box is a box only while its lines
/// are rendered in a monospaced run, and the surfaces this response is read in
/// render a text block as markdown: unfenced, the border glyphs join the
/// paragraph around them and the card becomes one long line of `│`. `text`
/// rather than a language name, because there is no language — a highlighter
/// handed one would colour the borders.
///
/// The card already ends in a newline and the closing fence must not be
/// preceded by a blank line, so the trailing one is taken off and put back:
/// exactly one `\n` inside the fence and exactly one after it, whatever the
/// block arrived with.
fn fence(block: &str) -> String {
    let body = block.strip_suffix('\n').unwrap_or(block);
    format!("```text\n{body}\n```\n")
}

/// One text block, verbatim. Since D151 this is the ordinary `task.get` and
/// `task.brief` answer — the rendered view, fitted to the budget, with no
/// omission to explain — and it also carries the view plus
/// [`view_only_text`]'s notice on the one path where a caller asked for both
/// blocks and the two did not fit.
fn tool_ok_text(text: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

/// The view plus the omission notice, as one block.
///
/// Only for the caller who passed `include_json: true` and was answered one
/// block anyway (D151): a response silently short of a block the caller ASKED
/// for is indistinguishable from a server that never sends JSON. The default
/// answer is the view alone and gets no notice, because nothing the caller
/// asked for was dropped and the view's own Annotations heading already says
/// what page it holds.
///
/// One function so the budget and the answer measure the same string. They did
/// not: `fit_to_budget` compared the bare view against
/// [`RESPONSE_BUDGET_BYTES`] and the notice was appended afterwards, so a view
/// landing just under the limit produced a response just over it — the payload
/// bound defeated by the sentence explaining the payload bound.
fn view_only_text(view: &str) -> String {
    format!(
        "{view}\n_Machine-readable JSON omitted: you asked for both blocks and together they \
         exceeded this tool's response budget, so the budget spent the JSON first. The \
         rendered view above carries the same annotations — its Annotations heading says how \
         much of the history it holds, and names the `annotations_offset` that reads the rest. \
         The budget applies to every answer, whatever `annotations_limit` you name; the \
         rendered view alone is the default, and `include_json: true` is what spends the \
         budget on this duplicate before it spends it on history. A body longer than \
         `max_body_bytes` (default 16384) is cut IN THIS RESPONSE ONLY, marked with its real \
         size and the call that reads it whole._\n"
    )
}

/// [`view_only_text`] for a brief (D220): the same omission, with the levers a
/// brief's budget actually pulls. The `task.get` sentence named only the
/// annotation page, while a brief spends its memory page first.
fn brief_view_only_text(view: &str) -> String {
    format!(
        "{view}\n_Machine-readable JSON omitted: you asked for both blocks and together they \
         exceeded this tool's response budget, so the budget spent the JSON first. The \
         rendered view above is the same brief. Past the budget the memory page is cut \
         first (unless you named `memory_limit`), then the task's annotation page, whose \
         heading names the `annotations_offset` that reads the rest. A body longer than \
         `max_body_bytes` (default 16384) is cut IN THIS RESPONSE ONLY, marked with its real \
         size and the call that reads it whole._\n"
    )
}

/// The engine's check refusals name the earlier keys (`check_id`,
/// `position`); through a roster action they name the key that action takes
/// instead, since it refuses the earlier ones (D291).
fn in_roster_terms(route: &roster::Route, mut result: Value) -> Value {
    const EARLIER: &str = "name one by `check_id` or by `position`";
    const NEITHER: &str = "name the check by exactly one of `check_id` or `position` (1-based, \
                           in the order task.get lists them)";
    let ours = route.args.iter().find_map(|a| match a {
        roster::Arg::StableId(from, "check_id", _) => Some((
            from,
            format!("name one by its `{from}`"),
            format!("name the check by its `{from}`, as `tasqx_get_task` lists it"),
        )),
        roster::Arg::Check(from) => Some((
            from,
            format!("name one by `{from}`"),
            format!(
                "name the check in `{from}`: its id, or its 1-based position in the order \
                 `tasqx_get_task` lists them"
            ),
        )),
        _ => None,
    });
    let Some((key, listed, neither)) = ours else {
        return result;
    };
    // Only a refused argument is reworded key by key: a `not_found` quotes the
    // task's own check bodies, which are not this server's words to change.
    let bad_argument =
        result.pointer("/structuredContent/error/code") == Some(&json!("bad_request"));
    let key = format!("`{key}`");
    let swap = |v: &mut Value| {
        let Some(text) = v.as_str() else { return };
        let mut text = text.replace(EARLIER, &listed);
        if bad_argument {
            text = text
                .replace(NEITHER, &neither)
                .replace("`check_id`", &key)
                .replace("`position`", &key)
                .replace("as task.get lists", "as `tasqx_get_task` lists");
        }
        *v = json!(text);
    };
    for block in result["content"].as_array_mut().into_iter().flatten() {
        swap(&mut block["text"]);
    }
    if let Some(msg) = result.pointer_mut("/structuredContent/error/message") {
        swap(msg);
    }
    result
}

/// D292: the row array of each paged read, the one [`McpServer::fit_list_to_budget`]
/// cuts to the byte budget.
fn paged_rows(method: &str) -> Option<&'static str> {
    match method {
        "task.list" => Some("tasks"),
        "memory.search" => Some("hits"),
        "memory.list" => Some("docs"),
        "note.list" => Some("notes"),
        "project.list" => Some("projects"),
        _ => None,
    }
}

/// What fits one oversized row of `rows_key`: a narrower projection, or the
/// read that fetches that row on its own, named by its id.
fn row_lever(rows_key: &str, offset: u64, row: &Value) -> String {
    let id = row["id"].as_str().unwrap_or_default();
    match (rows_key, row["kind"].as_str()) {
        ("tasks", _) => "pass `fields` naming fewer columns (`short_id` and `status` always fit), \
             or read the task with `tasqx_get_task`"
            .to_string(),
        ("notes", _) => format!(
            "pass a smaller `max_body_bytes`, or read note `{id}` with `tasqx_browse` `get_note`"
        ),
        ("hits", Some("annotation")) => {
            format!("read annotation `{id}` on its task with `tasqx_get_task`")
        }
        // No read answers one project, and nothing narrows its row.
        ("projects", _) => {
            let bytes = |field: &str| row[field].as_str().map_or(0, str::len);
            let over = if bytes("name") > bytes("description") {
                "name"
            } else {
                "description"
            };
            format!(
                "project `{id}` is too large because of its `{over}`; `offset: {}` reads on past it",
                offset + 1
            )
        }
        _ => format!("read doc `{id}` with `tasqx_browse` `get_memory`"),
    }
}

/// D292: a page whose first row alone is over [`RESPONSE_BUDGET_BYTES`].
/// Sent whole it would break the bound every page promises; cut mid-field
/// it would be no row at all.
fn row_too_large(rows_key: &str, offset: u64, bytes: usize, row: &Value) -> Value {
    tool_error_with_data(
        "response_too_large",
        format!(
            "the row at offset {offset} is {bytes} bytes alone, over the {RESPONSE_BUDGET_BYTES}-byte \
             response budget: {}.",
            row_lever(rows_key, offset, row)
        ),
        Some(json!({
            "offset": offset,
            "id": row.get("id").or_else(|| row.get("short_id")),
            "bytes": bytes,
            "budget": RESPONSE_BUDGET_BYTES,
        })),
    )
}

/// Whether a search hit counts toward `total` (#132), read from the page:
/// a hit that holds every word, or that meaning found too. In D193's
/// fallback (`relaxed`) with no meaning hit on the page, the any-word hits
/// ARE the answer and every one counts, which can only overstate `has_more`.
fn counted_hit(hit: &Value, result: &Value, page: &[Value]) -> bool {
    let by_meaning = |h: &Value| h["via"].as_str().is_some_and(|v| v != "lexical");
    if hit["partial"] != json!(true) || by_meaning(hit) {
        return true;
    }
    result["relaxed"] == json!(true) && !page.iter().any(by_meaning)
}

/// The lever for a task whose own fields are over the budget.
const TASK_FIELDS_LEVER: &str = "read the columns you need with `tasqx_list_tasks`, naming them \
     in `fields` and the task in `filter`";

/// D292: an answer with nothing left to cut under [`RESPONSE_BUDGET_BYTES`],
/// refused naming `what` is over and the `lever` that makes it fit.
/// `memory.get`'s answer cut to [`RESPONSE_BUDGET_BYTES`] by its real
/// serialized size (D305), or the `response_too_large` refusal when not even
/// one character of body fits beside the doc's own fields.
///
/// The default cap is [`ANNOTATION_BODY_CAP`] BYTES of body, and the budget is
/// bytes of escaped JSON: quotes, backslashes and control characters grow on
/// the wire, and unevenly, so a ratio taken over the whole slice misjudges a
/// body whose escapes cluster at one end. The cut is a bisection over the
/// slice's character boundaries instead, each candidate measured, and it never
/// re-reads the store: a shorter cut of this slice is the slice the engine
/// would answer for that cap. Any cut is a correct answer, because it names
/// `next_body_offset`, the read that continues where it stopped.
///
/// A caller who raised `max_body_bytes` past the default asked for the bytes
/// on purpose, D148's escape, and is answered as asked.
fn fit_doc(args: &Value, first: Value) -> Result<Value, Value> {
    let size = |r: &Value| serde_json::to_string(r).map_or(0, |s| s.len());
    let raised = args
        .get("max_body_bytes")
        .and_then(Value::as_u64)
        .is_some_and(|c| c > ANNOTATION_BODY_CAP);
    if raised || size(&first) <= RESPONSE_BUDGET_BYTES {
        return Ok(first);
    }
    let body = first["body"].as_str().unwrap_or_default().to_string();
    let start = first["body_offset"].as_u64().unwrap_or(0);
    let total = first["body_bytes"]
        .as_u64()
        .unwrap_or(start + body.len() as u64);
    let cut = |k: usize| -> Value {
        let mut doc = first.clone();
        doc["body"] = json!(&body[..k]);
        doc["body_truncated"] = json!(true);
        doc["next_body_offset"] = json!(start + k as u64);
        doc["body_bytes"] = json!(total);
        doc
    };
    // Every character end but the last: the whole slice is already over.
    let ends: Vec<usize> = body
        .char_indices()
        .map(|(i, c)| i + c.len_utf8())
        .filter(|&e| e < body.len())
        .collect();
    let floor = ends.first().map(|&k| cut(k));
    if floor
        .as_ref()
        .is_none_or(|f| size(f) > RESPONSE_BUDGET_BYTES)
    {
        return Err(too_large(
            floor.as_ref().map_or_else(|| size(&first), size),
            "this doc's own fields, such as its title,",
            "read it with `tasqx memory show`, which has no payload limit",
        ));
    }
    let (mut lo, mut hi) = (0usize, ends.len() - 1);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if size(&cut(ends[mid])) <= RESPONSE_BUDGET_BYTES {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(cut(ends[lo]))
}

fn too_large(bytes: usize, what: &str, lever: &str) -> Value {
    tool_error_with_data(
        "response_too_large",
        format!(
            "{what} is {bytes} bytes, over the {RESPONSE_BUDGET_BYTES}-byte response budget: {lever}."
        ),
        Some(json!({ "bytes": bytes, "budget": RESPONSE_BUDGET_BYTES })),
    )
}

/// An error `tools/call` result (scope denial, an invalid `action`, or a core
/// `ApiError`): the code + message as text content, flagged `isError`, with
/// no structured detail. Most refusals raised inside this module (an unknown
/// tool name, a scope denial) have none to carry; a dispatch `ApiError` goes
/// through [`tool_error_with_data`] instead.
fn tool_error(code: &str, message: impl Into<String>) -> Value {
    tool_error_with_data(code, message, None)
}

/// The same `tools/call` error shape as [`tool_error`], plus the `data` a core
/// `ApiError` carries — both as a `structuredContent.error` object beside the
/// text block.
///
/// Before this, `code` and `data` reached an MCP caller only as a substring of
/// prose (`error [not_found]: ...`), an undocumented wire format `code` had to
/// be regex-matched out of and `data` could not be recovered from at all —
/// while the same failure over `tasqx api` answers a machine-readable
/// `{code, message, data}` envelope. `structuredContent` is additive: the text
/// block is unchanged, so nothing that already parses `content[0].text` is
/// affected.
fn tool_error_with_data(code: &str, message: impl Into<String>, data: Option<Value>) -> Value {
    let message = message.into();
    let mut error = json!({ "code": code, "message": message });
    if let Some(d) = data {
        error["data"] = d;
    }
    json!({
        "content": [
            { "type": "text", "text": format!("error [{code}]: {message}") }
        ],
        "isError": true,
        "structuredContent": { "error": error }
    })
}

/// Engine error phrases naming a CLI verb or JSON-API method that has no MCP
/// tool of the same name, rewritten to the tool an MCP caller can actually
/// call.
///
/// Each entry is author-written prose emitted by exactly one call site (never
/// user input echoed back), so a substring replace cannot misfire on a task
/// title or filter value that happens to contain the same words. The engine
/// message stays exactly as written for `tasqx api` and the CLI, where
/// `task.start/stop/done` and `task.get` ARE the right names to print; only
/// what an MCP session sees is rewritten, here, at the transport boundary the
/// rest of this file already narrows through (`TRANSPORT_ONLY_ARGS`,
/// `UNEXPOSED_METHODS`).
const MCP_REMEDY_REWRITES: &[(&str, &str)] = &[
    (
        "use task.start/stop/done for other transitions",
        "use tasqx_start_task / tasqx_work stop / tasqx_complete_task for other transitions",
    ),
    (
        "read it with task.get on #",
        "read it with tasqx_get_task on #",
    ),
];

/// Apply [`MCP_REMEDY_REWRITES`], then the rewrites that need the error's own
/// `data` rather than a fixed phrase: a stale `expected_rev` (#613), and
/// `require_live_project`'s refusal
/// names `tasqx init NAME`, a CLI verb with no MCP equivalent and no shell to
/// run it in. `data.name` carries the same name the message embeds, so the
/// CLI-specific clause is replaced exactly rather than guessed at from prose.
fn mcp_surface_message(message: String, data: Option<&Value>) -> String {
    let mut out = message;
    for (from, to) in MCP_REMEDY_REWRITES {
        if out.contains(from) {
            out = out.replace(from, to);
        }
    }
    // #613: a stale `expected_rev` names the CLI's re-read and flag in the
    // core message. `data` carries the rev and the entity, so both clauses are
    // rebuilt exactly and replaced with the tool and parameter MCP has.
    if let Some(cur) = data.and_then(|d| d.get("current")).and_then(Value::as_i64) {
        let re_read = match data.map(|d| (&d["task"]["short_id"], &d["id"])) {
            Some((Value::Number(sid), _)) => Some((
                format!("re-read with `tasqx show {sid} --json`"),
                "re-read with tasqx_get_task",
            )),
            Some((_, Value::String(id))) => Some((
                format!("re-read it with `tasqx memory show {id} --json`"),
                "re-read it with tasqx_browse get_memory",
            )),
            _ => None,
        };
        let retry = format!("retry with --expected-rev {cur}");
        if let Some((cli, mcp)) = re_read {
            if out.contains(&cli) && out.contains(&retry) {
                out = out
                    .replace(&cli, mcp)
                    .replace(&retry, &format!("retry with expected_rev {cur}"));
            }
        }
    }
    if let Some(name) = data.and_then(|d| d.get("name")).and_then(Value::as_str) {
        let cli_clause = format!("(create it with `tasqx init {}`)", shell_quote(name));
        if out.contains(&cli_clause) {
            out = out.replace(
                &cli_clause,
                "(create it first with the `tasqx_project` tool with `action: \"create\"`)",
            );
        }
    }
    out
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// A message's `id` when it is one JSON-RPC lets a reply echo: a string or a
/// number. `null` and anything else cannot be answered at.
fn readable_id(msg: &Value) -> Option<Value> {
    msg.get("id")
        .filter(|id| id.is_string() || id.is_number())
        .cloned()
}

/// The freshness line for one sweep over `engine` (D180), `None` when it
/// refreshed and missed nothing or failed. D314: a free function so the sweep
/// thread can run it on its own connection.
fn refresh_line_of(engine: &Engine, dry_run: bool) -> Option<String> {
    refresh_line_from(
        engine.memory_refresh(&json!({ "dry_run": dry_run })),
        dry_run,
    )
}

/// The freshness line a `memory.refresh` outcome makes; an error is logged
/// and makes none.
fn refresh_line_from(
    result: Result<Value, crate::error::ApiError>,
    dry_run: bool,
) -> Option<String> {
    let result = match result {
        Ok(r) => r,
        Err(e) => {
            crate::log::line("mcp", &format!("memory refresh failed: {e}"));
            return None;
        }
    };
    let refreshed = result["refreshed"].as_array().map_or(0, Vec::len);
    // D255: a doc whose origin folder is absent here came from another
    // machine (D201); only a file gone from a folder that exists counts.
    let missing = result["missing"].as_array().map_or(0, |docs| {
        docs.iter()
            .filter(|d| {
                d["origin_path"]
                    .as_str()
                    .and_then(|p| std::path::Path::new(p).parent())
                    .is_some_and(std::path::Path::is_dir)
            })
            .count()
    });
    if refreshed == 0 && missing == 0 {
        return None;
    }
    let mut parts = Vec::new();
    if refreshed > 0 {
        let verb = if dry_run {
            "would be refreshed"
        } else {
            "refreshed"
        };
        parts.push(format!("{refreshed} doc(s) {verb} from disk"));
    }
    if missing > 0 {
        parts.push(format!(
            "{missing} source file(s) missing (tasqx memory import --refresh lists them)"
        ));
    }
    Some(format!("memory: {}.", parts.join(", ")))
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

/// D314: a JSON-RPC response — no `method`, and either an `id` with exactly
/// one of `result` and `error`, or an `error` alone, which 2025-11-25 lets a
/// peer send for a request it could not read — which a server receives only
/// as a reply to its own request.
fn is_response(msg: &Value) -> bool {
    let (result, error) = (msg.get("result").is_some(), msg.get("error").is_some());
    msg.get("jsonrpc") == Some(&json!("2.0"))
        && msg.get("method").is_none()
        && if msg.get("id").is_some() {
            result != error
        } else {
            error && !result
        }
}

/// D314: the local path a `file://` root URI names, or `None` for another
/// scheme, a remote host, bad percent-encoding, bytes that are not UTF-8 or a
/// path that is not absolute. On Windows `file:///C:/x` is `C:/x`, and the
/// decoded path must be drive-rooted, so no spelling reaches a UNC share or
/// a device path (`\\?\`, `\\.\`).
fn file_uri_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut it = path.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let mut path = String::from_utf8(bytes).ok()?;
    if cfg!(windows) {
        let b = path.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            path.remove(0);
        }
        let b = path.as_bytes();
        let drive_rooted = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\');
        if !drive_rooted {
            return None;
        }
    }
    let path = std::path::PathBuf::from(path);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{SUMMARY_GROUP_BY, SUMMARY_METRICS};
    use crate::types::Priority;

    /// D314: a root is a local directory only when its URI is `file://` with
    /// no host or `localhost`, decodes to UTF-8 and names an absolute path.
    #[test]
    fn a_file_uri_root_decodes_to_a_local_absolute_path() {
        let abs = |unix: &str, win: &str| {
            Some(std::path::PathBuf::from(if cfg!(windows) {
                win
            } else {
                unix
            }))
        };
        if cfg!(windows) {
            assert_eq!(
                file_uri_path("file:///C:/Users/me/My%20Repo"),
                abs("", "C:/Users/me/My Repo")
            );
            assert_eq!(file_uri_path("file://localhost/d:/x"), abs("", "d:/x"));
            // VS Code-style clients encode the drive colon.
            assert_eq!(file_uri_path("file:///c%3A/src/x"), abs("", "c:/src/x"));
            // Review round 1, finding 4: after decoding, only a drive-rooted
            // path is local; a UNC share, a device path and a path with no
            // drive are not, however the URI spelled them.
            for bad in [
                "file:////server/share/repo",
                "file://localhost//server/share",
                "file:///%5C%5Cserver%5Cshare",
                "file:///%5C%5C%3F%5CC:%5Crepo",
                "file:///%5C%5C.%5Cpipe%5Cx",
                "file:///%2F%2Fserver/share",
                "file:///repo",
                "file:///C:",
                "file:///C:repo",
            ] {
                assert_eq!(file_uri_path(bad), None, "{bad}");
            }
        } else {
            assert_eq!(
                file_uri_path("file:///home/me/My%20Repo"),
                abs("/home/me/My Repo", "")
            );
            assert_eq!(file_uri_path("file://localhost/srv/x"), abs("/srv/x", ""));
        }
        for bad in [
            "https://example.com/repo",
            "file://server/share/repo",
            "file://",
            "file:///tmp/%zz",
            "file:///tmp/%+f",
            "file:///tmp/%2",
            "file:///tmp/%ff",
            "/home/me/repo",
        ] {
            assert_eq!(file_uri_path(bad), None, "{bad}");
        }
    }

    /// Finding from the round-1 review: the stdio loop caught a panic around
    /// the whole batch, so a member that had already run (its write committed)
    /// got `-32603` instead of its result, and the members after the panic
    /// never ran, inviting a retry that repeats the write. Each member is now
    /// contained on its own.
    #[test]
    fn a_panicking_batch_member_costs_only_that_member() {
        let engine = Engine::open_in_memory().expect("in-memory store");
        let server = McpServer::new(&engine, Scope::Read);
        let ran = std::cell::RefCell::new(Vec::new());
        let reply = server
            .handle_batch_with(
                &[
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
                    json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
                    json!({ "jsonrpc": "2.0", "method": "notifications/x" }),
                    json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
                ],
                |m| {
                    ran.borrow_mut().push(m["id"].clone());
                    if m["id"] == json!(2) || m.get("id").is_none() {
                        panic!("simulated panic inside a batch member");
                    }
                    Some(rpc_result(m["id"].clone(), json!({})))
                },
            )
            .expect("answered");
        assert_eq!(
            reply,
            json!([
                { "jsonrpc": "2.0", "id": 1, "result": {} },
                { "jsonrpc": "2.0", "id": 2,
                  "error": { "code": -32603, "message": "internal error" } },
                { "jsonrpc": "2.0", "id": 3, "result": {} }
            ])
        );
        assert_eq!(
            ran.borrow().len(),
            4,
            "every member ran: {:?}",
            ran.borrow()
        );
    }

    /// Read the JSON-Schema `enum` array at `properties.<prop>[.items]` of a
    /// tool's `inputSchema`, as the strings an agent would actually see.
    ///
    /// The tests below deliberately go through the *published schema* rather
    /// than through the Rust constants it is built from. Asserting the schema
    /// equals the constant it is rendered from would be a tautology; asserting
    /// that every value the schema advertises is one the engine really honors
    /// is the property that was unguarded.
    fn schema_enum(tool: &str, prop: &str, in_items: bool) -> Vec<String> {
        let specs = tool_specs();
        let spec = specs.iter().find(|s| s.name == tool).expect("no such tool");
        let mut node = &spec.schema["properties"][prop];
        if in_items {
            node = &node["items"];
        }
        node["enum"]
            .as_array()
            .unwrap_or_else(|| panic!("{tool}.{prop} has no enum in its schema"))
            .iter()
            .map(|v| v.as_str().expect("enum values are strings").to_string())
            .collect()
    }

    fn engine() -> Engine {
        Engine::open_in_memory().expect("in-memory store")
    }

    /// Every `group_by` the `tasqx_summary` schema advertises must be an axis
    /// `report.summary` actually accepts, and the schema must not omit one it
    /// accepts.
    ///
    /// The failure this guards: the schema's enum was a hand-typed JSON copy of
    /// the engine's `matches!` arm. Drop `priority` from the JSON and an agent
    /// never groups by priority again — every existing test still passes,
    /// because a report that simply never gets asked for looks like no bug at
    /// all. Add a fourth value and every call using it fails at runtime only.
    #[test]
    fn summary_group_by_schema_matches_what_the_engine_accepts() {
        let e = engine();
        let advertised = schema_enum("tasqx_summary", "group_by", false);

        // Direction 1 — nothing advertised is rejected. This walks the values
        // an agent would actually pick out of the published schema.
        for axis in &advertised {
            let out = dispatch(&e, "report.summary", &json!({ "group_by": axis }));
            assert!(
                out.is_ok(),
                "schema advertises group_by `{axis}`, engine rejects it: {out:?}"
            );
        }

        // Direction 2 — nothing accepted is *hidden*. This is the direction a
        // behavioural loop cannot cover: an axis the schema omits is simply
        // never exercised, so every test still passes while the agent loses the
        // option. `SUMMARY_GROUP_BY` is the engine's own validation list, and
        // direction 3 below proves it is not itself a shrunken copy.
        assert_eq!(
            advertised,
            SUMMARY_GROUP_BY.map(String::from).to_vec(),
            "the MCP schema no longer advertises exactly the axes the engine validates against"
        );

        // Direction 3 — the list really is closed, so direction 2 is not
        // satisfied by an engine that accepts anything. `""` is deliberately
        // not probed: an empty `group_by` reads as "omitted" and takes the
        // default, which is a separate contract.
        for bogus in ["tag", "urgency", "Project", "due"] {
            assert!(
                dispatch(&e, "report.summary", &json!({ "group_by": bogus })).is_err(),
                "engine accepts group_by `{bogus}`, which the schema never advertises"
            );
        }
    }

    /// Every `metrics` value the schema advertises must produce a real field in
    /// the report, and a value outside the set must not.
    ///
    /// The failure this guards: the metric names live in a `match` inside
    /// `report_summary` whose `_ => {}` arm *silently ignores* anything it does
    /// not know. So a schema that advertises `est_hours` after the engine
    /// renamed it to `est_total` produces a successful, empty-looking report —
    /// no error, no failing test, just an agent that concludes tasqx cannot
    /// total estimates.
    #[test]
    fn summary_metrics_schema_matches_the_fields_the_engine_emits() {
        let e = engine();
        dispatch(&e, "task.add", &json!({ "title": "t", "estimate": "PT1H" })).unwrap();

        let advertised = schema_enum("tasqx_summary", "metrics", true);

        // A metric the schema *omits* is never exercised by the loop below, so
        // it would drop out of the agent's vocabulary in total silence. Pin the
        // published set against the engine's own list first.
        assert_eq!(
            advertised,
            SUMMARY_METRICS.map(String::from).to_vec(),
            "the MCP schema no longer advertises exactly the metrics the engine emits"
        );

        for metric in &advertised {
            let out = dispatch(
                &e,
                "report.summary",
                &json!({ "group_by": "status", "metrics": [metric] }),
            )
            .expect("report.summary");
            let group = &out["groups"][0];
            assert!(
                group.get(metric).is_some(),
                "schema advertises metric `{metric}`, but the report has no such field: {group}"
            );
        }
        // Pin that a name NOT in the schema really is unknown, so the check
        // above cannot be satisfied by an always-present field. This used to
        // assert the *drop* — the engine accepted `est_hours` and answered a
        // report without it — which is the bug the G1 cluster closed here too:
        // an unknown metric is now refused, so the assertion is that the engine
        // says so rather than that the column is quietly absent.
        let err = dispatch(
            &e,
            "report.summary",
            &json!({ "group_by": "status", "metrics": ["est_hours"] }),
        )
        .expect_err("`est_hours` is not a real metric; if it became one, the schema must list it");
        assert!(
            err.message.contains("est_hours"),
            "the refusal must name it: {}",
            err.message
        );
    }

    /// Every priority letter the `tasqx_add_task` schema advertises must be one
    /// `task.add` stores and reads back unchanged.
    ///
    /// The failure this guards: the schema's `["H","M","L"]` was a hand-copy of
    /// the `Priority` enum. It is now rendered from `Priority::ALL`, and this
    /// walks the rendered list through a real add/get round trip — so adding a
    /// variant without teaching the engine to persist it fails here rather than
    /// at an agent's call site.
    #[test]
    fn priority_schema_values_round_trip_through_the_engine() {
        let e = engine();
        let advertised = schema_enum("tasqx_add_task", "priority", false);
        assert_eq!(
            advertised.len(),
            Priority::ALL.len(),
            "schema lost a priority"
        );

        for p in &advertised {
            let added = dispatch(
                &e,
                "task.add",
                &json!({ "title": format!("p{p}"), "priority": p }),
            )
            .unwrap_or_else(|err| panic!("schema advertises priority `{p}`, add failed: {err:?}"));
            let got = dispatch(&e, "task.get", &json!({ "ref": added["short_id"] })).expect("get");
            assert_eq!(
                got["priority"].as_str(),
                Some(p.as_str()),
                "priority `{p}` did not survive a round trip"
            );
        }
    }

    /// The tool registry is what an agent enumerates before it can call
    /// anything, and every entry names a core dispatch method by string. A
    /// renamed method leaves the tool listed and permanently broken — the
    /// scope fence and the schema both still look fine, and nothing calls
    /// `dispatch` with that name until an agent does.
    #[test]
    fn every_tool_names_a_method_dispatch_actually_routes() {
        let e = engine();
        for spec in tool_specs() {
            let err = dispatch(&e, spec.method, &json!({}))
                .err()
                .map(|err| err.message)
                .unwrap_or_default();
            assert!(
                !err.starts_with("unknown method"),
                "tool `{}` maps onto `{}`, which dispatch does not route",
                spec.name,
                spec.method
            );
        }
    }

    /// The `required` list an agent reads must be the set the method really
    /// requires — in BOTH directions.
    ///
    /// The failure this guards, found by probing rather than by reading:
    /// `tasqx_list_tasks` declared `required: ["filter"]` and `tasqx_summary`
    /// declared `required: ["group_by"]`, while `task.list` and
    /// `report.summary` both answer a call with no arguments at all. So the
    /// schema forbade a call the engine honours, and an agent that wanted "every
    /// task" was forced to invent a filter — the two-surfaces-disagree shape
    /// pointing the other way from D33's, and just as invisible, because a call
    /// a client never makes cannot fail.
    ///
    /// Derived, not restated (D30): the arbiter is the engine's own answer to an
    /// empty params object, so a param that becomes required tomorrow turns this
    /// red the day it does. The message check is what stops a schema requiring
    /// the wrong key on a method that requires some other one.
    #[test]
    fn every_schema_required_list_matches_what_the_method_actually_requires() {
        let e = engine();
        for spec in tool_specs() {
            let required: Vec<String> = spec.schema["required"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|v| v.as_str().expect("a name").to_string())
                        .collect()
                })
                .unwrap_or_default();
            let empty = dispatch(&e, spec.method, &json!({}));
            match (required.is_empty(), empty) {
                (true, Ok(_)) => {}
                (false, Err(err)) => assert!(
                    required.iter().any(|k| err.message.contains(k)),
                    "tool `{}` declares required {required:?}, but {} refuses an empty call over \
                     something else entirely: {}",
                    spec.name,
                    spec.method,
                    err.message
                ),
                (true, Err(err)) => panic!(
                    "tool `{}` declares nothing required, but {} refuses a call with no arguments \
                     ({}) — an agent following the schema is refused for obeying it",
                    spec.name, spec.method, err.message
                ),
                (false, Ok(_)) => panic!(
                    "tool `{}` declares required {required:?}, but {} accepts a call with no \
                     arguments at all — the schema forbids a call the engine honours, so an agent \
                     invents a value the engine never needed",
                    spec.name, spec.method
                ),
            }
        }
    }

    /// Every key in a `required` list is refused BY NAME when it alone is
    /// missing from an otherwise-valid call.
    ///
    /// The test above dispatches `{}` and accepts a refusal naming any required
    /// key, so on a method with two or more only the first one read was ever
    /// probed. Found by probing: `check.set` reading `state` as optional with a
    /// `"passed"` default survived the whole workspace, so `check.set {ref,
    /// check_id}` would have silently marked a criterion met. Real fixtures, and
    /// the full call is asserted to succeed, so a refusal cannot pass for the
    /// wrong reason — a `not_found` on a made-up id is not "the key was missing".
    #[test]
    fn each_required_key_is_refused_by_name_when_only_it_is_missing() {
        for spec in tool_specs() {
            let required: Vec<&str> = spec.schema["required"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if required.is_empty() {
                continue;
            }
            // A fresh store per tool, so one tool's full call cannot spend a
            // fixture another tool's call needs.
            let e = engine();
            for title in ["a", "b", "c"] {
                dispatch(&e, "task.add", &json!({ "title": title })).expect("seed a task");
            }
            let check = dispatch(&e, "check.add", &json!({ "ref": 1, "body": "c" }))
                .expect("seed a check")["check"]["id"]
                .clone();
            let note = dispatch(&e, "annotation.add", &json!({ "ref": 1, "body": "n" }))
                .expect("seed a note")["annotation"]["id"]
                .clone();
            dispatch(&e, "dependency.add", &json!({ "ref": 3, "depends_on": 1 }))
                .expect("seed a dependency");
            dispatch(&e, "tag.add", &json!({ "ref": 1, "tags": ["x"] })).expect("seed a tag");
            dispatch(&e, "task.claim", &json!({ "ref": 2 })).expect("seed a claim");
            let doc = dispatch(&e, "memory.add", &json!({ "title": "t", "body": "b" }))
                .expect("seed a doc")["id"]
                .clone();

            let full = match spec.method {
                "task.get" | "task.brief" | "task.done" | "task.cancel" | "task.reopen"
                | "task.start" | "task.stop" | "task.claim" => json!({ "ref": 1 }),
                "task.release" => json!({ "ref": 2 }),
                "task.add" => json!({ "title": "t" }),
                "task.modify" => json!({ "ref": 1, "set": { "priority": "H" } }),
                "tag.add" => json!({ "ref": 1, "tags": ["y"] }),
                "tag.remove" => json!({ "ref": 1, "tags": ["x"] }),
                "check.add" | "annotation.add" => json!({ "ref": 1, "body": "b" }),
                "check.set" => json!({ "ref": 1, "check_id": check, "state": "passed" }),
                "check.remove" => json!({ "ref": 1, "check_id": check }),
                "annotation.remove" => json!({ "ref": 1, "annotation_id": note }),
                "annotation.move" => json!({ "ref": 1, "annotation_id": note, "to": 2 }),
                "dependency.add" => json!({ "ref": 1, "depends_on": 2 }),
                "dependency.remove" => json!({ "ref": 3, "depends_on": 1 }),
                "memory.search" => json!({ "query": "t" }),
                "annotation.update" => {
                    json!({ "ref": 1, "annotation_id": note, "body": "edited" })
                }
                "memory.get" | "memory.update" | "memory.remove" => json!({ "id": doc }),
                "memory.add" => json!({ "title": "t", "body": "b" }),
                "note.add" => json!({ "body": "b" }),
                "note.get" | "note.update" | "note.remove" => {
                    dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
                    json!({ "id": 1 })
                }
                "note.promote" => {
                    dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
                    json!({ "id": 1, "to": "task" })
                }
                "project.create" => json!({ "name": "p" }),
                "token.add" => json!({
                    "ref": 1, "tool": "t", "source": "self-report", "confidence": "medium"
                }),
                "task.adjust_tracked" => {
                    json!({ "ref": 1, "delta": "+30m", "reason": "forgot to start" })
                }
                "task.triage" => {
                    let id = dispatch(&e, "task.add", &json!({ "title": "p", "status": "triage" }))
                        .expect("seed a proposal")["short_id"]
                        .clone();
                    json!({ "ref": id, "action": "accept" })
                }
                other => panic!(
                    "tool `{}` requires {required:?} of `{other}`, which this fixture has no \
                     valid call for — extend it rather than skip the tool",
                    spec.name
                ),
            };
            for key in &required {
                let mut call = full.clone();
                call.as_object_mut().unwrap().remove(*key);
                let err = dispatch(&e, spec.method, &call).expect_err(&format!(
                    "tool `{}` declares `{key}` required, but {} accepts {call} without it",
                    spec.name, spec.method
                ));
                // The key as the refusal spells it, not a substring: a bare `id`
                // is inside "invalid" and `ref` inside "refused". The readers say
                // `(missing|missing or empty) required field: KEY`; `tag.add`
                // and `tag.remove` quote it as `` `tags` ``.
                let named = err.message.contains(&format!("required field: {key}"))
                    || err.message.contains(&format!("`{key}`"));
                assert!(
                    err.code == crate::error::ErrorCode::BadRequest && named,
                    "tool `{}`: {} without `{key}` was refused over something else: {:?} {}",
                    spec.name,
                    spec.method,
                    err.code,
                    err.message
                );
            }
            // Only meaningful with a second required key: with one, the
            // omission above is `{}` whatever the fixture says.
            if required.len() > 1 {
                dispatch(&e, spec.method, &full)
                    .unwrap_or_else(|err| panic!("{} {full}: {}", spec.method, err.message));
            }
        }
    }

    /// A numeric bound in a schema must be the engine's own floor, probed at the
    /// boundary from both sides.
    ///
    /// The failure this guards: `tasqx_list_tasks.limit` advertised
    /// `minimum: 1` while `opt_u64` accepts 0 — and the engine's own refusal
    /// message for a negative limit says "send 0 or more", so the schema
    /// contradicted the sentence the engine prints. `limit: 0` is a legitimate
    /// "just the count" call an agent could never make.
    ///
    /// A `minimum` on a tool that also has required arguments cannot be probed
    /// by this one-key call, so it FAILS rather than being skipped: a silent
    /// skip is how a guard goes vacuous, and the floor below would not catch it
    /// while any other bound remained probeable.
    #[test]
    fn every_numeric_minimum_in_a_schema_is_the_engine_s_own_floor() {
        let e = engine();
        // One real task, so a bound sitting behind a required `ref` is probed
        // against a live row rather than against a `not_found` that would pass
        // the "below the floor is refused" half for the wrong reason.
        e.task_add(&json!({ "title": "probe" }))
            .expect("seed a task");
        // And one note, for `tasqx_get_note`'s cap behind its required `id`.
        dispatch(&e, "note.add", &json!({ "body": "probe" })).expect("seed a note");
        // And one doc, for `tasqx_get_memory`'s cap and offset (D305).
        let doc = dispatch(
            &e,
            "memory.add",
            &json!({ "title": "probe", "body": "probe" }),
        )
        .expect("seed a doc")["id"]
            .clone();
        let mut probed = 0;
        for spec in tool_specs() {
            let required: Vec<&str> = spec.schema["required"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            for (name, node) in spec.schema["properties"]
                .as_object()
                .expect("an object schema")
            {
                let Some(min) = node.get("minimum").and_then(Value::as_i64) else {
                    continue;
                };
                // A bound behind a required argument is probed WITH that
                // argument rather than skipped: a skip is how a guard goes
                // vacuous with nothing to show for it. A required key this
                // fixture has no value for still fails, loudly — that is a
                // request to extend the fixture, not to drop the bound.
                let mut call = serde_json::Map::new();
                for key in &required {
                    match *key {
                        "ref" => {
                            call.insert("ref".to_string(), json!(1));
                        }
                        "query" => {
                            call.insert("query".to_string(), json!("probe"));
                        }
                        "id" if spec.method == "memory.get" => {
                            call.insert("id".to_string(), doc.clone());
                        }
                        "id" => {
                            call.insert("id".to_string(), json!(1));
                        }
                        other => panic!(
                            "tool `{}` bounds `{name}` at {min} behind a required `{other}` this \
                             guard has no fixture value for — give it one, do not skip the bound",
                            spec.name
                        ),
                    }
                }
                let with = |v: Value| {
                    let mut p = call.clone();
                    p.insert(name.clone(), v);
                    Value::Object(p)
                };
                probed += 1;
                assert!(
                    dispatch(&e, spec.method, &with(json!(min))).is_ok(),
                    "schema says `{}`.{name} accepts {min}; the engine refuses it",
                    spec.name
                );
                let below = min - 1;
                assert!(
                    dispatch(&e, spec.method, &with(json!(below))).is_err(),
                    "schema forbids `{}`.{name} below {min}, but the engine accepts {below} — an \
                     agent is denied a call that works",
                    spec.name
                );
            }
        }
        assert!(
            probed > 0,
            "no numeric bound was probed; this guard has gone vacuous"
        );
    }

    /// Every method `dispatch::PARAMS` carries either has a tool or is listed
    /// in [`UNEXPOSED_METHODS`] with a reason. Both directions.
    ///
    /// The failure this guards is not a bug in any one call — it is a surface
    /// that drifts by omission. Ten of the methods on this table had gone
    /// unexposed without anybody ruling on it, and with the internal ones set
    /// aside they were the corrective or destructive half of a pair that WAS
    /// exposed: tag and no untag, block and no unblock, close and no reopen,
    /// write a memory and no way to retract it. Nothing failed while that was
    /// true, because adding a tool is an edit and leaving one out is silence.
    ///
    /// So silence stops being an option. A method added tomorrow must ship a
    /// tool or say why not, and a reason that stops being true — the method is
    /// exposed after all, or deleted — fails here rather than sitting on as a
    /// note nobody re-reads. The repo already runs this shape over the docs
    /// pages (`docs.rs`'s `VERBS`/`METHODS` guards); this is the same guard
    /// pointed at the tool table.
    #[test]
    fn every_dispatch_method_is_exposed_or_listed_as_deliberately_unexposed() {
        let exposed: Vec<&str> = tool_specs().iter().map(|s| s.method).collect();
        let methods: Vec<&str> = crate::dispatch::PARAMS.iter().map(|(m, _, _)| *m).collect();
        assert_eq!(
            exposure_faults(&methods, &exposed, UNEXPOSED_METHODS),
            Vec::<String>::new()
        );
    }

    /// The invariant itself, as a function of its three tables, so it can be
    /// run against inconsistent ones.
    ///
    /// Split out for exactly one reason: a guard asserted only over the real
    /// tables is a guard nobody has seen fail. Delete its assertions and the
    /// suite stays green, which is the failure mode this project already has a
    /// rule about — a test watched red is the only test whose behaviour is
    /// known. `every_dispatch_method_is_exposed_or_listed_as_deliberately_unexposed`
    /// drives it with the shipping tables; the fixtures below drive it with
    /// broken ones and assert it complains.
    fn exposure_faults(
        methods: &[&str],
        exposed: &[&str],
        unexposed: &[(&str, &str)],
    ) -> Vec<String> {
        let mut faults = Vec::new();
        for method in methods {
            let has_tool = exposed.contains(method);
            let listed = unexposed.iter().any(|(m, _)| m == method);
            if !has_tool && !listed {
                faults.push(format!(
                    "`{method}` is in PARAMS, has no MCP tool, and is not in \
                     UNEXPOSED_METHODS. Expose it, or add it there with the reason — an \
                     omission nobody wrote down is how this surface became additive-only \
                     in the first place"
                ));
            }
            if has_tool && listed {
                faults.push(format!(
                    "`{method}` is BOTH exposed and listed as deliberately unexposed; the \
                     reason beside it is now false and the next reader will believe it"
                ));
            }
        }
        for (method, reason) in unexposed {
            if !methods.contains(method) {
                faults.push(format!(
                    "UNEXPOSED_METHODS names `{method}`, which is not a dispatch method — a \
                     renamed or deleted method leaves a reason behind that reads as current"
                ));
            }
            if reason.len() <= 40 {
                faults.push(format!(
                    "`{method}` is excused in {} characters. A reason short enough to be a \
                     label is a label, and the point of this table is the argument",
                    reason.len()
                ));
            }
        }
        faults
    }

    /// Each way the exposure table can be wrong, proved to be caught.
    ///
    /// Without this, the guard above is a test of the current tables rather
    /// than a test of the rule: it passes today, it passes with its assertions
    /// deleted, and nobody finds out until a method ships unreachable again.
    #[test]
    fn the_exposure_guard_catches_every_way_the_tables_can_disagree() {
        let long = "a reason long enough to clear the floor this guard sets on excuses";

        // A method with neither a tool nor a written reason: the original
        // defect, and the one that arrives by doing nothing at all.
        let faults = exposure_faults(&["task.add", "task.reopen"], &["task.add"], &[]);
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(faults[0].contains("task.reopen"), "{faults:?}");

        // A reason that has stopped being true because the method was exposed.
        let faults = exposure_faults(&["task.add"], &["task.add"], &[("task.add", long)]);
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(faults[0].contains("BOTH exposed and listed"), "{faults:?}");

        // A reason left behind by a method that no longer exists.
        let faults = exposure_faults(&["task.add"], &["task.add"], &[("task.ghost", long)]);
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(faults[0].contains("not a dispatch method"), "{faults:?}");

        // An excuse short enough to be a label.
        let faults = exposure_faults(&["task.add"], &[], &[("task.add", "internal")]);
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(
            faults[0].contains("short enough to be a label"),
            "{faults:?}"
        );

        // And consistent tables produce nothing, so the fixtures above are
        // failing for their own reason rather than because anything complains.
        assert_eq!(
            exposure_faults(
                &["task.add", "task.cancel"],
                &["task.add"],
                &[("task.cancel", long)]
            ),
            Vec::<String>::new()
        );
    }

    /// The response budget counts the notice the response adds.
    ///
    /// `fit_to_budget` measured the bare view and the JSON-omission sentence
    /// was appended afterwards, so a view landing within that sentence's
    /// length of the limit shipped over it — the payload bound defeated by the
    /// text explaining the payload bound. The window is narrower than any
    /// hand-written fixture would reliably hit, so the fixture is searched for.
    ///
    /// Driven with `include_json: true` since D151: the notice exists only on
    /// that path now, and this test is about the notice.
    #[test]
    fn a_view_that_only_fits_without_its_own_notice_is_still_shrunk() {
        let notice = view_only_text("").len();
        assert!(
            notice > 0,
            "the notice must cost something to be worth guarding"
        );

        // Two annotations: an old fat one and a new small one, with the fat
        // body sized so the two-annotation view lands in the danger window —
        // under the budget on its own, over it once the notice is added.
        let target = RESPONSE_BUDGET_BYTES - notice / 2;
        let (mut lo, mut hi) = (1usize, RESPONSE_BUDGET_BYTES);
        let mut fixture = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let e = engine();
            e.task_add(&json!({ "title": "boundary" })).expect("task");
            e.annotation_add(&json!({ "ref": 1, "body": "x".repeat(mid) }))
                .expect("the old fat one");
            e.annotation_add(&json!({ "ref": 1, "body": "the newest, and small" }))
                .expect("the new small one");
            let full = dispatch(&e, "task.get", &json!({ "ref": 1 })).expect("get");
            let len = crate::markdown::task_detail(&full, &iso_opts()).len();
            if len <= target {
                fixture = Some((mid, len));
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let (body, view_len) = fixture.expect("a body size landing under the budget exists");
        assert!(
            view_len > RESPONSE_BUDGET_BYTES - notice,
            "the search did not reach the window this guards: view {view_len}, budget \
             {RESPONSE_BUDGET_BYTES}, notice {notice}"
        );

        let e = engine();
        e.task_add(&json!({ "title": "boundary" })).expect("task");
        e.annotation_add(&json!({ "ref": 1, "body": "x".repeat(body) }))
            .expect("the old fat one");
        e.annotation_add(&json!({ "ref": 1, "body": "the newest, and small" }))
            .expect("the new small one");
        let server = McpServer::new(&e, Scope::Read);
        let out = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {
                    "name": "tasqx_get_task",
                    "arguments": { "ref": 1, "include_json": true }
                }
            }))
            .expect("tools/call is a request");
        let bytes: usize = out["result"]["result"]["content"]
            .as_array()
            .or_else(|| out["result"]["content"].as_array())
            .expect("content blocks")
            .iter()
            .map(|b| b["text"].as_str().unwrap_or("").len())
            .sum();
        assert!(
            bytes <= RESPONSE_BUDGET_BYTES,
            "the finished response is {bytes} bytes against a {RESPONSE_BUDGET_BYTES} budget: \
             the notice was added after the fit was decided"
        );
    }

    fn iso_opts() -> crate::markdown::DetailOpts {
        crate::markdown::DetailOpts {
            time: crate::markdown::TimeFormat::Iso,
            now: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    /// A tool's properties must be EXACTLY the params its method accepts.
    ///
    /// A property the engine refuses is the loud half: the agent reads the
    /// schema, sends the argument, and gets a `bad_request` for doing what it
    /// was told. The silent half is the one this used to allow — a param the
    /// engine accepts and the schema omits is an option no agent ever tries, so
    /// nothing fails and the capability simply does not exist for AI callers.
    /// `tasqx_add_task` hid `scheduled`, `wait`, `recurrence` and `remind`
    /// that way, `tasqx_list_tasks` hid `fields`, `tasqx_summary` hid `all` and
    /// `tasqx_start_timer` hid `keep`; the subset-only version of this test was
    /// green throughout.
    ///
    /// Equality, therefore, and against `PARAMS` — the same table the dispatch
    /// gate enforces and that its own drift guard pins to the code that reads
    /// the keys. Exposing a method now means exposing all of it, or recording
    /// why not (D30: derive it, do not keep two lists in sync).
    #[test]
    fn every_tool_advertises_exactly_the_params_its_method_accepts() {
        for spec in tool_specs() {
            let (_, accepted, _) = crate::dispatch::PARAMS
                .iter()
                .find(|(m, _, _)| *m == spec.method)
                .unwrap_or_else(|| panic!("tool `{}` names an unlisted method", spec.name));
            let mut advertised: Vec<&str> = spec.schema["properties"]
                .as_object()
                .expect("an object schema")
                .keys()
                .map(String::as_str)
                .collect();
            advertised.sort_unstable();
            let mut expected: Vec<&str> = accepted
                .iter()
                .copied()
                .filter(|p| {
                    !PINNED_ARGS
                        .iter()
                        .any(|(tool, arg, _)| *tool == spec.name && arg == p)
                })
                .collect();
            expected.extend(
                TRANSPORT_ONLY_ARGS
                    .iter()
                    .filter(|(tool, _, _)| *tool == spec.name)
                    .map(|(_, arg, _)| *arg),
            );
            expected.sort_unstable();
            assert_eq!(
                advertised, expected,
                "tool `{}` and {} disagree about the argument set: a property the method refuses \
                 fails every call that uses it, and a param the schema omits is a capability no \
                 agent will ever discover. An argument this server consumes instead of \
                 forwarding belongs in TRANSPORT_ONLY_ARGS, with the reason it is not the \
                 method's business",
                spec.name, spec.method
            );
        }
    }

    /// `TRANSPORT_ONLY_ARGS` is read in both directions, so neither half can
    /// drift: an entry naming a tool or a property that no longer exists fails
    /// here, exactly as `UNEXPOSED_METHODS` fails when a method it excuses gets
    /// exposed after all. A reason under forty characters is refused for the
    /// same reason it is there: a reason short enough to be a label is a label.
    #[test]
    fn every_transport_only_argument_is_real_and_argued_for() {
        let specs = tool_specs();
        for (tool, arg, why) in TRANSPORT_ONLY_ARGS {
            let spec = specs
                .iter()
                .find(|s| s.name == *tool)
                .unwrap_or_else(|| panic!("TRANSPORT_ONLY_ARGS names an unlisted tool `{tool}`"));
            assert!(
                spec.schema["properties"]
                    .as_object()
                    .expect("an object schema")
                    .contains_key(*arg),
                "`{tool}` no longer advertises `{arg}`, so this excuse is stale"
            );
            let (_, accepted, _) = crate::dispatch::PARAMS
                .iter()
                .find(|(m, _, _)| *m == spec.method)
                .expect("a listed method");
            assert!(
                !accepted.contains(arg),
                "`{arg}` IS a param of {} now — forward it and drop this entry",
                spec.method
            );
            assert!(
                why.len() >= 40,
                "`{tool}.{arg}` needs a reason, not a label: {why:?}"
            );
        }
    }

    /// Each date field must say what it *does*, not only what it takes.
    ///
    /// `due`, `scheduled` and `wait` shared one description — the grammar
    /// sentence and nothing else — so all three read identically to an agent
    /// choosing between them. An MCP client picked `scheduled` for "check back
    /// in four weeks" and put the work in `backlog`, invisible to `@working`
    /// until late September; it noticed only by reading `status` back out of
    /// the response. A field whose effect is discoverable only by inspecting
    /// what it did is this repo's recurring defect, one layer earlier.
    ///
    /// The shared grammar stays (D33: three sentences were three chances to
    /// advertise three grammars for one parser). What is asserted here is that
    /// the effect clause is *added* to it and differs per field.
    #[test]
    fn every_date_field_names_its_own_effect_beside_the_shared_grammar() {
        let specs = tool_specs();
        let add = specs
            .iter()
            .find(|s| s.name == "tasqx_add_task")
            .expect("tasqx_add_task");
        let describe = |field: &str| {
            add.schema["properties"][field]["description"]
                .as_str()
                .unwrap_or_else(|| panic!("`{field}` has no description"))
                .to_string()
        };
        let (due, scheduled, wait) = (describe("due"), describe("scheduled"), describe("wait"));

        for (field, text) in [("due", &due), ("scheduled", &scheduled), ("wait", &wait)] {
            assert!(
                text.contains(WHEN_GRAMMAR),
                "`{field}` dropped the shared grammar sentence: D33 exists because three \
                 hand-written grammars drifted into three different claims about one parser"
            );
            assert!(
                text.len() > WHEN_GRAMMAR.len(),
                "`{field}` says what it takes and not what it does — the grammar alone fits \
                 all three fields, which is exactly why a caller cannot choose between them"
            );
        }
        assert_ne!(due, scheduled, "`due` and `scheduled` read identically");
        assert_ne!(due, wait, "`due` and `wait` read identically");
        assert_ne!(scheduled, wait, "`scheduled` and `wait` read identically");

        // The two that move a task out of the working set must say so by name,
        // because `backlog` is the observable the client had to reverse-engineer.
        for (field, text) in [("scheduled", &scheduled), ("wait", &wait)] {
            assert!(
                text.contains("backlog"),
                "`{field}` holds a task in backlog until it passes \
                 (`types::effective_status`) and never says so"
            );
        }
        assert!(
            due.contains("urgency"),
            "`due` drives the urgency score and anchors relative reminders; the description \
             names neither"
        );
        assert!(
            add.description.contains("backlog"),
            "`tasqx_add_task` returns `status: \"backlog\"` for a future `scheduled` or `wait` \
             and its description never warns that a date can park the task"
        );
    }

    /// The date grammar offers a clock with no offset, and D132 reads that
    /// clock as UTC. An agent in Amsterdam sending `2026-07-20T17:00` from a
    /// description that never names the zone means 17:00 local and gets 19:00
    /// local — the one reader of this sentence who cannot see a `show` card's
    /// UTC marker is the one it must tell.
    #[test]
    fn the_date_grammar_says_an_offsetless_clock_is_utc() {
        assert!(
            WHEN_GRAMMAR.contains("UTC"),
            "the date grammar offers \"2026-07-20T17:00\" and never says the clock is UTC \
             (D132): {WHEN_GRAMMAR}"
        );
        assert!(
            WHEN_GRAMMAR.contains("offset"),
            "the date grammar says UTC without saying an explicit offset keeps its meaning: \
             {WHEN_GRAMMAR}"
        );
    }

    /// The rev pin is the one `Prep` rewrite with no observable effect outside
    /// a race, so it is pinned here on `prepare_args` itself.
    #[test]
    fn the_rev_pinning_tools_pin_an_omitted_expected_rev_and_keep_a_named_one() {
        let e = engine();
        dispatch(&e, "task.add", &json!({ "title": "t" })).expect("seed a task");
        dispatch(
            &e,
            "task.modify",
            &json!({ "ref": 1, "set": { "priority": "H" } }),
        )
        .expect("bump the task rev");
        let doc = dispatch(&e, "memory.add", &json!({ "title": "t", "body": "b" }))
            .expect("seed a doc")["id"]
            .clone();
        dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
        let server = McpServer::new(&e, Scope::Write);
        let rev_of =
            |method: &str, args: Value| dispatch(&e, method, &args).unwrap()["_rev"].clone();
        let cases = [
            (
                "tasqx_modify_task",
                json!({ "ref": 1 }),
                rev_of("task.get", json!({ "ref": 1 })),
            ),
            (
                "tasqx_update_annotation",
                json!({ "ref": 1 }),
                rev_of("task.get", json!({ "ref": 1 })),
            ),
            (
                "tasqx_update_memory",
                json!({ "id": doc }),
                rev_of("memory.get", json!({ "id": doc })),
            ),
            (
                "tasqx_update_note",
                json!({ "id": 1 }),
                rev_of("note.get", json!({ "id": 1 })),
            ),
        ];
        for (tool, args, rev) in cases {
            assert!(rev.is_i64(), "{tool}: the seeded entity has a rev");
            let spec = tool_specs().iter().find(|s| s.name == tool).expect("tool");
            let pinned = server
                .prepare_args(spec, &json!({ "arguments": args.clone() }))
                .unwrap_or_else(|_| panic!("{tool} prepares"));
            assert_eq!(
                pinned.args["expected_rev"], rev,
                "{tool} pins the current rev"
            );
            let mut named = args;
            named["expected_rev"] = json!(99);
            let kept = server
                .prepare_args(spec, &json!({ "arguments": named }))
                .unwrap_or_else(|_| panic!("{tool} prepares"));
            assert_eq!(
                kept.args["expected_rev"],
                json!(99),
                "{tool} keeps a named rev"
            );
        }
    }
}
