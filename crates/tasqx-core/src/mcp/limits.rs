//! How much one answer carries: the default pages, the body caps and the byte
//! budget they serve.

/// How many annotations `tasqx_get_task` returns when the caller names no page
/// size.
///
/// Sized against the failure it exists to prevent rather than by taste: a task
/// whose annotations had accumulated over five days of real work returned tens
/// of kilobytes and exceeded an MCP client's tool-output limit. The regression
/// test in `tests/mcp/history.rs` builds a history of that shape and asserts the whole
/// response against a byte budget, so this number is answerable rather than
/// merely chosen — re-run it before changing the value.
///
/// It bounds ROWS, and rows are not the unit the problem is expressed in, which
/// is why [`RESPONSE_BUDGET_BYTES`] sits beside it: the task that produced the
/// field report carried eleven enormous annotations rather than two hundred
/// small ones, so this number alone returned every one of them and bounded
/// nothing.
pub(super) const ANNOTATION_PAGE: u64 = 20;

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
pub(super) const ANNOTATION_BODY_CAP: u64 = 16_384;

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
pub(super) const NOTE_LIST_BODY_CAP: u64 = 640;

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
/// in `default_list_page` still exists — it is what drives
/// [`Self::fit_list_to_budget`]'s byte-shrink, which `task_list` itself has no
/// notion of — but the NUMBER is now decided once, at the engine, so the CLI
/// and `tasqx api` share it instead of falling back to "no limit" behind this transport's back.
pub(super) const LIST_PAGE: u64 = crate::engine::task::DEFAULT_TASK_LIST_LIMIT;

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
pub(super) const MEMORY_LIST_PAGE: u64 = 20;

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
pub(super) const LIST_DEFAULT_FIELDS: &[&str] = &[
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
pub(super) const RESPONSE_BUDGET_BYTES: usize = 24_576;
