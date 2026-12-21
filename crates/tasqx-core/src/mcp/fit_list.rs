//! The byte budget of a paged list.

use serde_json::{json, Value};

use super::{
    answer::{too_large, tool_error_with_data, tool_ok},
    budget,
    limits::RESPONSE_BUDGET_BYTES,
    McpServer,
};

impl McpServer<'_> {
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
    pub(super) fn fit_list_to_budget(&self, first: Value, args: &Value, rows_key: &str) -> Value {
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
                    return row_too_large(rows_key, args, size(&candidate), &rows[0]);
                }
                hi = mid - 1;
            }
        }
        tool_ok(&best.unwrap_or(first))
    }
}

/// D292: the row array of each paged read, the one [`McpServer::fit_list_to_budget`]
/// cuts to the byte budget.
pub(super) fn paged_rows(method: &str) -> Option<&'static str> {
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
fn row_lever(rows_key: &str, args: &Value, row: &Value) -> String {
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
            // Serialized, the unit the budget counts: a newline is two bytes.
            let bytes = |field: &str| budget::json_size(&row[field]);
            let over = if bytes("name") > bytes("description") {
                "name"
            } else {
                "description"
            };
            let offset = args["offset"].as_u64().unwrap_or(0);
            // The caller's own arguments: another list has another row there.
            let mut only = args.clone();
            only["offset"] = json!(offset);
            only["limit"] = json!(1);
            format!(
                "project `{id}` is too large because of its `{over}`; `offset: {}` in this same call reads on past it; \
                 to read it whole, {}",
                offset + 1,
                budget::api_call("project.list", &only)
            )
        }
        _ => format!("read doc `{id}` with `tasqx_browse` `get_memory`"),
    }
}

/// D292: a page whose first row alone is over [`RESPONSE_BUDGET_BYTES`].
/// Sent whole it would break the bound every page promises; cut mid-field
/// it would be no row at all.
fn row_too_large(rows_key: &str, args: &Value, bytes: usize, row: &Value) -> Value {
    let offset = args["offset"].as_u64().unwrap_or(0);
    tool_error_with_data(
        "response_too_large",
        format!(
            "the row at offset {offset} is {bytes} bytes alone, over the {RESPONSE_BUDGET_BYTES}-byte \
             response budget: {}.",
            row_lever(rows_key, args, row)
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
