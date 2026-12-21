//! The arguments of a call before dispatch: what this server refuses, what it
//! reads and keeps, and what it forwards.

use serde_json::{json, Map, Value};

use super::{
    answer::tool_error,
    cut_body,
    server_args::{PINNED_ARGS, TRANSPORT_ONLY_ARGS},
    spec::ToolSpec,
    McpServer,
};

/// The arguments as they will be dispatched, plus the transport decisions
/// taken while rewriting them — the facts `present` needs to fit the answer.
pub(super) struct PreparedCall {
    pub(super) args: Value,
    /// Whether the `task.get`/`task.brief` answer carries the machine block
    /// beside the rendered view. False unless the caller said otherwise
    /// (D151): the model reads the view, and the JSON is the same result
    /// again. It also decides what the budget spends first and whether an
    /// over-budget answer explains itself (D49/D66).
    pub(super) include_json: bool,
    /// D146: which rendering the one rendered block is spelled in.
    pub(super) view: View,
    /// Whether the `annotation.add` answer echoes the stored body back
    /// (D72/D75's default) or a `body_bytes` length in its place.
    pub(super) include_body: bool,
    /// Whether a memory hit carries the bm25 `rank` it was ranked by (D154).
    /// False unless the caller said otherwise: `hits` arrives sorted
    /// best-first, so the float restates the order it is printed in.
    pub(super) include_rank: bool,
    /// Whether a `memory.list` row is the engine's own (D154). False unless
    /// the caller said otherwise, in which case the row is narrowed to the
    /// four fields that identify a doc — the same narrowing
    /// `fields_defaulted_by_us` performs one tool over, with no `fields` param
    /// on the method to express it as.
    pub(super) include_preview: bool,
    /// Whether THIS transport supplied the `task.list` projection (D152).
    /// When it did — and only then — a null-valued key is dropped from every
    /// row on the way out, because a default row nobody asked for should not
    /// spend bytes saying a field is unset.
    pub(super) fields_defaulted_by_us: bool,
    /// Whether `tasqx_start_timer`'s answer carries a `memory` block (D186).
    /// True unless the caller said otherwise: the whole point is that a
    /// session which never calls `task.brief` still sees it.
    pub(super) include_memory: bool,
    /// Whether `tasqx_complete_task`'s answer carries the `retro` block (D222).
    /// True unless the caller said otherwise, like `include_memory`.
    pub(super) include_retro: bool,
    /// The fields a padded `set` sent as `null` (D325), for [`McpServer::nulls_hint`].
    pub(super) padding: Vec<String>,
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
pub(super) enum View {
    /// `markdown::task_detail` / `markdown::task_brief` — the table views, and
    /// what a caller that says nothing has always got.
    Markdown,
    /// D146's 72-column box card, inside a `text` fence.
    Card,
}

impl McpServer<'_> {
    /// Everything this transport does to the arguments BEFORE dispatch, in one
    /// place. `tools_call` used to interleave these five rewrites with the
    /// lookup, the fence and the response fitting, and every new tool behavior
    /// landed as another inline `if spec.method == ...` in the middle of it.
    ///
    /// `Err` is a finished `tools/call` result (an `isError` text block), not a
    /// transport error: the only refusal raised here is a transport-only
    /// argument whose VALUE this server cannot read, which the engine will
    /// never see because the key never reaches it.
    pub(super) fn prepare_args(
        &self,
        spec: &ToolSpec,
        params: &Value,
    ) -> Result<PreparedCall, Value> {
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
        cut_body::refuse_cut_body(self.engine, spec, &args)?;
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
            padding: Vec::new(),
        })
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
        // server already applies to `client` and `actor`, so a client that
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
}
