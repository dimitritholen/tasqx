//! The params of `memory.search`, validated once, and the closed lists they
//! are checked against.

use super::*;

/// D235: the `workdir` param a caller names for its checkout, resolved once
/// to the git toplevel cited code is checked against: `None` when absent (no
/// check, `stale_refs` null), `Some(None)` outside a work tree. Never the
/// engine process's own directory, which under a daemon is not the caller's;
/// so a relative path, which would resolve against it, is refused.
pub(super) fn refs_root(p: &Value) -> Result<Option<Option<crate::memory_doc::RefRoot>>, ApiError> {
    let Some(dir) = opt_str(p, "workdir")? else {
        return Ok(None);
    };
    let dir = std::path::Path::new(&dir);
    if !dir.is_absolute() {
        return Err(ApiError::bad_request(
            "`workdir` must be an absolute path: the caller's own checkout, never one this \
             process resolves (D235)",
        ));
    }
    Ok(Some(crate::memory_doc::RefRoot::at(dir)))
}

/// The closed `scope` vocabulary for `memory.search`. **First entry is the
/// default.** Source of truth in the [`SUMMARY_GROUP_BY`] sense: the engine
/// validates against it, builds its refusal from it, and the MCP tool schema
/// renders its JSON-Schema `enum` from it.
pub const MEMORY_SCOPES: [&str; 3] = ["all", "docs", "annotations"];

/// The closed `mode` vocabulary for `memory.search` (D196). **First entry is
/// the default.** The engine validates against it and builds its refusal
/// from it, and the MCP tool schema renders its JSON-Schema `enum` from it.
pub const MEMORY_SEARCH_MODES: [&str; 3] = ["hybrid", "lexical", "semantic"];

/// `min_similarity`'s default: the floor a semantic hit's best chunk must
/// reach (D196). Static embeddings separate related from unrelated text
/// weakly, so the floor trades some paraphrase recall for silence on a
/// query about nothing the store holds.
pub const MEMORY_MIN_SIMILARITY: f64 = 0.30;

/// The three `mode`s of [`MEMORY_SEARCH_MODES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SearchMode {
    Hybrid,
    Lexical,
    Semantic,
}

impl SearchMode {
    pub(super) fn parse(s: &str) -> Result<SearchMode, ApiError> {
        match s {
            "hybrid" => Ok(SearchMode::Hybrid),
            "lexical" => Ok(SearchMode::Lexical),
            "semantic" => Ok(SearchMode::Semantic),
            _ => Err(ApiError::bad_request(format!(
                "unknown mode `{s}` — accepted: {}",
                MEMORY_SEARCH_MODES.join(", ")
            ))),
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            SearchMode::Hybrid => "hybrid",
            SearchMode::Lexical => "lexical",
            SearchMode::Semantic => "semantic",
        }
    }
}

/// `min_similarity` when the caller named one: a number from 0 to 1.
pub(super) fn min_similarity(p: &Value) -> Result<Option<f64>, ApiError> {
    match p.get("min_similarity") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_f64() {
            // `+ 0.0`: a floor of `-0.0` is zero, and echoes as `0.0`.
            Some(x) if (0.0..=1.0).contains(&x) => Ok(Some(x + 0.0)),
            _ => Err(ApiError::bad_request(format!(
                "`min_similarity` must be a number from 0 to 1 (default \
                 {MEMORY_MIN_SIMILARITY:.2}), not {v}"
            ))),
        },
    }
}

/// `include_unscoped` (D136), shared by `memory.search` and `memory.list`
/// (D250): true only with a `project` to widen from.
pub(super) fn include_unscoped_flag(p: &Value, has_project: bool) -> Result<bool, ApiError> {
    let flag = opt_bool(p, "include_unscoped")?.unwrap_or(false);
    if flag && !has_project {
        // D33: a value that changes nothing is refused rather than
        // accepted and ignored.
        return Err(ApiError::bad_request(
            "`include_unscoped` widens a `project` scope to documents that have no \
             project, so it needs a `project` to widen from",
        ));
    }
    Ok(flag)
}

/// What one `memory.search` looks through and how much it hands back: the
/// params every side reads, validated once.
pub(super) struct SearchWindow<'a> {
    pub(super) limit: usize,
    /// D292: fused entries skipped before the page.
    pub(super) offset: usize,
    pub(super) scope: String,
    pub(super) project: Option<String>,
    pub(super) include_unscoped: bool,
    /// D240: only docs whose stored `source` starts with this, literally.
    pub(super) source_prefix: Option<String>,
    pub(super) exclude_task: Option<&'a str>,
    /// D235's work tree, as on [`Fusion`]: what a doc row stages for
    /// `stale_refs`.
    pub(super) refs: Option<Option<&'a crate::memory_doc::RefRoot>>,
}

impl<'a> SearchWindow<'a> {
    pub(super) fn parse(
        p: &Value,
        exclude_task: Option<&'a str>,
        refs: Option<Option<&'a crate::memory_doc::RefRoot>>,
    ) -> Result<SearchWindow<'a>, ApiError> {
        // Checked: a value above i64::MAX once wrapped negative, and SQLite
        // reads a negative LIMIT as UNLIMITED — the exact opposite of the
        // bound the caller asked for (review finding).
        let limit = opt_u64(p, "limit")?.unwrap_or(crate::engine::MEMORY_SEARCH_LIMIT);
        if i64::try_from(limit).is_err() {
            return Err(ApiError::bad_request(format!(
                "`limit` must be at most {}, or omitted for the default",
                i64::MAX
            )));
        }
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let offset = usize::try_from(opt_u64(p, "offset")?.unwrap_or(0)).unwrap_or(usize::MAX);
        let mut scope = opt_str(p, "scope")?.unwrap_or_else(|| MEMORY_SCOPES[0].to_string());
        if !MEMORY_SCOPES.contains(&scope.as_str()) {
            return Err(ApiError::bad_request(format!(
                "unknown scope `{scope}` — accepted: {}",
                MEMORY_SCOPES.join(", ")
            )));
        }
        let source_prefix = opt_str_nonempty(p, "source_prefix")?;
        if source_prefix.is_some() {
            // D240: an annotation has no stored source, so a prefix keeps
            // docs alone — and beside `scope: annotations` it would keep
            // nothing, a value the caller cannot mean (D33).
            if scope == "annotations" {
                return Err(ApiError::bad_request(
                    "`source_prefix` matches a doc's stored source, which annotations do \
                     not have — drop it, or search `scope: docs`",
                ));
            }
            scope = "docs".to_string();
        }
        let project = opt_str_nonempty(p, "project")?;
        // D136: a document with no project is GLOBAL knowledge — `tasqx memory
        // import docs/` sets no project on anything it imports, so a strict
        // project scope hides every ADR a reader fed the store. Opt-in and
        // additive, because D115's strict scope stays the right answer when a
        // caller is asking about one project's own notes.
        let include_unscoped = include_unscoped_flag(p, project.is_some())?;
        Ok(SearchWindow {
            limit,
            offset,
            scope,
            project,
            include_unscoped,
            source_prefix,
            exclude_task,
            refs,
        })
    }
}
