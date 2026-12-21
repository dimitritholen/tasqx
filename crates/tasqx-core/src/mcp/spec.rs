//! What one tool declares: the method it runs, its hints, its schema, and which
//! rewrites its arguments and its answer take.

use std::sync::LazyLock;

use serde_json::Value;

use super::cut_body::CutBodyRead;

/// One exposed MCP tool: its name, the core method it maps onto 1:1, whether it
/// is a write (destructive) tool, a model-facing description, and its
/// JSON-Schema `inputSchema`.
pub(super) struct ToolSpec {
    pub(super) name: &'static str,
    pub(super) method: &'static str,
    pub(super) write: bool,
    /// Whether this call can destroy or overwrite information the store
    /// already holds — the MCP `destructiveHint`, and the thing a host's
    /// confirmation policy keys off (§7, D64).
    ///
    /// It is a per-tool fact and not `write` restated. Derived from the write
    /// flag it said the same thing twice and therefore said nothing: creating
    /// a task, appending an annotation and opening a timer carried the label
    /// reserved for permanently deleting a memory doc, so an operator gating
    /// on it gated all fourteen writes or none, and turned the gate off.
    pub(super) destructive: bool,
    /// Whether repeating the call with identical arguments leaves the store in
    /// the state one call left it in — the MCP `idempotentHint`.
    ///
    /// A refusal is not an effect: `tasqx_stop_timer` on an already-stopped
    /// task conflicts and writes nothing, which is idempotent by this
    /// definition. Reads are trivially true.
    pub(super) idempotent: bool,
    /// What `prepare_args` does to this tool's arguments before dispatch.
    pub(super) prep: Prep,
    /// What `present` does to this tool's result after dispatch.
    pub(super) present: Present,
    pub(super) description: &'static str,
    pub(super) schema: LazyLock<Value>,
}

/// The per-tool argument rewrites `prepare_args` performs, one field per
/// rewrite, so every row of [`TOOL_SPECS`] states which of them it takes.
pub(super) struct Prep {
    /// Pin an omitted `expected_rev` to the entity's current rev.
    pub(super) pin_rev: Option<RevPin>,
    /// Refuse a `body` that is a strict prefix of the stored one, read
    /// through this `tasqx_browse` action.
    pub(super) refuse_cut_body: Option<CutBodyRead>,
    /// Supply the transport's page for an omitted `limit`.
    pub(super) list_page: Option<ListPage>,
    /// Send this server's launch directory as `workdir`.
    pub(super) session_workdir: bool,
    /// Supply [`ANNOTATION_PAGE`] for an omitted `annotations_limit`.
    pub(super) annotation_page: bool,
    /// Supply this `max_body_bytes` when the caller sent none.
    pub(super) body_cap: Option<u64>,
    /// Supply the session's `mcp.add_status` for an omitted `status`.
    pub(super) add_status: bool,
    /// Pin `source` and `confidence` to an agent's self-report.
    pub(super) pin_self_report: bool,
    /// Stamp the handshake client label into this key when the caller sent none.
    pub(super) stamp_client: Option<&'static str>,
}

impl Prep {
    pub(super) const NONE: Prep = Prep {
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
pub(super) struct Present {
    /// Drop `rank` and `score` from the hits at this JSON pointer unless the
    /// caller sent `include_rank: true`.
    pub(super) strip_rank_at: Option<&'static str>,
    /// Add the [`RETRO`] block unless the caller sent `include_retro: false`.
    pub(super) retro: bool,
    /// Lead with the completed task's card when the caller asked for
    /// `view: "card"`.
    pub(super) closing_card: bool,
    /// Answer with this rendered view instead of the JSON result.
    pub(super) render: Option<Render>,
    /// Replace the echoed annotation `body` with `body_bytes` when the caller
    /// sent `include_body: false`.
    pub(super) body_opt_out: bool,
    /// Narrow each `docs` row to its four identifying keys unless the caller
    /// sent `include_preview: true`.
    pub(super) narrow_docs: bool,
    /// Add the session project's rulings titles to an `@working` page.
    pub(super) working_rulings: bool,
    /// Add the rulings titles of the project the new task landed in.
    pub(super) created_rulings: bool,
    /// Add the task's memory half unless the caller sent
    /// `include_memory: false`.
    pub(super) start_memory: bool,
    /// Cut a doc or note body further until the answer fits the budget (D305).
    pub(super) fit_body: bool,
}

impl Present {
    pub(super) const NONE: Present = Present {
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
pub(super) enum Render {
    /// `markdown::task_brief` or its card, fitted by `fit_brief_to_budget`.
    Brief,
    /// `markdown::task_next`, with no budget bisection.
    Next,
    /// `markdown::task_detail` or its card, fitted by `fit_to_budget`.
    Detail,
}

/// Whose `_rev` an omitted `expected_rev` is pinned to.
pub(super) enum RevPin {
    /// The task named by `ref`.
    Task,
    /// The doc named by `id`, read through this method.
    Doc(&'static str),
}

/// Which transport page an omitted `limit` gets.
pub(super) enum ListPage {
    /// [`LIST_PAGE`] rows narrowed to [`LIST_DEFAULT_FIELDS`].
    Tasks,
    /// [`MEMORY_LIST_PAGE`] docs.
    Docs,
}
