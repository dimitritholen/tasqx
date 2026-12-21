//! What `graph.query` accepts: its bounds, its `select` and its filters.

use super::projection::GraphFilters;
use super::*;

/// The relations read out of the store's own tables, named for what they assert
/// rather than for the table — the `source` on each edge names the table.
const GRAPH_STRUCTURAL_RELATIONS: [&str; 3] =
    ["depends_on", "has_annotation", "belongs_to_project"];

/// The relations computed per call and never written down (D160).
const GRAPH_INFERRED_RELATIONS: [&str; 2] = ["search_match", "shared_tag"];

/// The whole-store sets `graph.query`'s `select` names (D225).
#[derive(Clone, Copy)]
pub(super) enum GraphSelect {
    Blocked,
    Orphans,
}

impl GraphSelect {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            GraphSelect::Blocked => "blocked",
            GraphSelect::Orphans => "orphans",
        }
    }

    pub(super) fn accepted() -> &'static str {
        "blocked, orphans"
    }
}

/// `graph.query`'s `select`, or `None` when the call is a rooted walk.
pub(super) fn graph_select(p: &Value) -> Result<Option<GraphSelect>, ApiError> {
    Ok(match opt_str_nonempty(p, "select")?.as_deref() {
        None => None,
        Some("blocked") => Some(GraphSelect::Blocked),
        Some("orphans") => Some(GraphSelect::Orphans),
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "`{other}` is not a select — expected one of {}",
                GraphSelect::accepted()
            )))
        }
    })
}

/// Read one of `graph.query`'s integer bounds, defaulted and range-checked.
///
/// Refused by name rather than clamped: a caller who asked for depth 5 wants
/// five, and quietly serving two is an answer they cannot tell apart from the
/// graph really ending there. `link.list` clamps its `limit` for the opposite
/// reason — an oversized page is a caller asking for everything, and the useful
/// answer to that is the biggest page there is.
pub(super) fn graph_bound(
    p: &Value,
    key: &str,
    default: i64,
    low: i64,
    high: i64,
) -> Result<i64, ApiError> {
    let Some(n) = opt_i64(p, key)? else {
        return Ok(default);
    };
    match (low..=high).contains(&n) {
        true => Ok(n),
        false => Err(ApiError::bad_request(format!(
            "`{key}` must be between {low} and {high}, but {n} was given — omit it for the \
             default of {default}"
        ))),
    }
}

/// One RFC 3339 instant out of the params, or `None`.
///
/// RFC 3339 and not the `yesterday`/`2026-09-01` grammar the CLI's date fields
/// take: this is a machine-facing window on a projection, the two ends have to
/// mean the same instant in every timezone the caller might be in, and a
/// relative word would make the same request answer differently tomorrow.
fn graph_instant(p: &Value, key: &str) -> Result<Option<Timestamp>, ApiError> {
    let Some(s) = opt_str_nonempty(p, key)? else {
        return Ok(None);
    };
    parse_ts(&s).map(Some).ok_or_else(|| {
        ApiError::bad_request(format!(
            "`{key}` must be an RFC 3339 instant like 2026-09-01T00:00:00Z, but {s:?} was given"
        ))
    })
}

/// Parse `graph.query`'s filter params, refusing every unknown name by naming
/// the accepted set (D34).
///
/// Its own function and not a block inside the handler, because `dispatch`'s
/// accepted-key guard follows a helper that is handed the whole `p` — so these
/// seven keys are read here and declared in `PARAMS` once.
pub(super) fn graph_filters(p: &Value) -> Result<GraphFilters, ApiError> {
    let mut types = Vec::new();
    for name in opt_str_array(p, "node_types")? {
        let Some(ty) = NodeType::parse(&name) else {
            return Err(ApiError::bad_request(format!(
                "`{name}` is not a node type — expected one of {}",
                NodeType::accepted()
            )));
        };
        types.push(ty);
    }
    let mut relations = Vec::new();
    for name in opt_str_array(p, "relation_types")? {
        let known = GRAPH_STRUCTURAL_RELATIONS.contains(&name.as_str())
            || LINK_RELATIONS.contains(&name.as_str())
            || GRAPH_INFERRED_RELATIONS.contains(&name.as_str());
        if !known {
            return Err(ApiError::bad_request(format!(
                "`{name}` is not a graph relation — expected one of {}",
                GRAPH_STRUCTURAL_RELATIONS
                    .iter()
                    .chain(LINK_RELATIONS.iter())
                    .chain(GRAPH_INFERRED_RELATIONS.iter())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        relations.push(name);
    }
    let project = opt_str_nonempty(p, "project")?;
    let status = opt_str_nonempty(p, "status")?;
    if let Some(s) = &status {
        if Status::parse(s).is_none() {
            return Err(ApiError::bad_request(format!(
                "`{s}` is not a status — expected one of {}",
                Status::accepted()
            )));
        }
    }
    Ok(GraphFilters {
        types,
        relations,
        project,
        status,
        tags: opt_str_array(p, "tags")?,
        after: graph_instant(p, "modified_after")?,
        before: graph_instant(p, "modified_before")?,
    })
}
