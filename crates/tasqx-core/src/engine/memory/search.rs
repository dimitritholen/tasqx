//! `memory.search`: which sides a search runs.

use super::search_params::{min_similarity, refs_root, SearchMode};
use super::*;

/// How `memory.search`'s lexical MATCH expression is made from `query`.
/// D193's any-word expression is not a mode of its own: tasqx builds it
/// ([`any_word_expr`]) and runs it as a plain one.
pub(super) enum MatchMode {
    /// Every word a required phrase ([`phrase_escape`]).
    Plain,
    /// The caller's own FTS5 expression; its errors are theirs.
    Raw,
}

/// When D193's any-word list runs beside a plain query's all-words one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AnyWord {
    /// Never: `raw`, the brief's derived expression, the graph's edges.
    Never,
    /// Only when the all-words search found nothing, and then in its place:
    /// D193 as it was, under `mode: lexical`.
    Fallback,
    /// Always, as a third list fused beside the other two (D196, #838).
    Fused,
}

/// How one search runs its sides.
pub(super) struct Fusion<'a> {
    /// How the lexical expression is made; `None` runs no lexical side.
    pub(super) lexical: Option<MatchMode>,
    pub(super) any_word: AnyWord,
    /// The text the semantic side embeds; `None` runs no semantic side.
    pub(super) meaning: Option<&'a str>,
    pub(super) floor: f64,
    pub(super) exclude_task: Option<&'a str>,
    /// D235: the checkout a doc hit's cited code is checked against —
    /// `None` for no check, `Some(None)` outside a work tree.
    pub(super) refs: Option<Option<&'a crate::memory_doc::RefRoot>>,
}

impl Engine {
    /// `memory.search` — ranked retrieval over docs and annotations, by words
    /// and by meaning (D196). Params: `query`, `limit` (default 10), `scope`
    /// (one of [`MEMORY_SCOPES`], default `all`), `raw`, optional `project`
    /// (#134) and `include_unscoped` (D136), `source_prefix` (D240), `mode` (one of
    /// [`MEMORY_SEARCH_MODES`], default `hybrid`) and `min_similarity` (0 to
    /// 1, default [`MEMORY_MIN_SIMILARITY`]).
    ///
    /// The words side is D41's: `raw:false` (the default) escapes the query
    /// into FTS5 phrases, so ordinary text containing `-` or `:` is a search
    /// rather than a syntax error, and `raw:true` hands the FTS5 operator
    /// grammar to the caller, who then owns its errors — which is why a
    /// refused raw query is `bad_request` and not `internal`. `raw` is
    /// lexical by definition, so beside `mode: hybrid` or `semantic` it is
    /// refused rather than half-honoured.
    ///
    /// In hybrid mode three lists are fused (`fuse`): every word required,
    /// D193's any word, and meaning. A hit only the any-word list found says
    /// `partial: true`, and `relaxed` is true when one is on the page, so a
    /// hit holding some of the words is never passed off as one holding them
    /// all. Under `mode: lexical` D193 is as it was: the any-word OR runs only
    /// when no entry holds every word, in its place, and says `relaxed`.
    /// `raw` never widens: the caller wrote the grammar.
    ///
    /// The semantic side (`Engine::semantic_pass`) runs only when the query
    /// has a content word — three letters or more, not a stopword — so an
    /// identifier such as `D41` or `#607` is looked up by its characters
    /// alone.
    ///
    /// #132: `total` is the size of the union of every list's matches before
    /// the window, and `has_more` is `total` against what came back.
    pub fn memory_search(&self, p: &Value) -> Result<Value, ApiError> {
        let raw = opt_bool(p, "raw")?.unwrap_or(false);
        let mode = match opt_str(p, "mode")? {
            None if raw => SearchMode::Lexical,
            None => SearchMode::Hybrid,
            Some(m) => SearchMode::parse(&m)?,
        };
        if raw && mode != SearchMode::Lexical {
            return Err(ApiError::bad_request(format!(
                "`raw` is an FTS5 expression, which only the words side runs: it takes \
                 `mode: lexical` (or no `mode`), not `mode: {}` (D196)",
                mode.as_str()
            )));
        }
        let floor = min_similarity(p)?;
        if floor.is_some() && mode == SearchMode::Lexical {
            // D33: a value that changes nothing is refused, not ignored.
            return Err(ApiError::bad_request(
                "`min_similarity` is the floor of the meaning side, which `mode: lexical` \
                 (and `raw`) does not run — use `mode: hybrid` or `semantic`, or drop it",
            ));
        }
        let query = req_str(p, "query")?;
        let root = refs_root(p)?;
        self.search_fused(
            p,
            &Fusion {
                lexical: match mode {
                    SearchMode::Semantic => None,
                    _ if raw => Some(MatchMode::Raw),
                    _ => Some(MatchMode::Plain),
                },
                any_word: match mode {
                    _ if raw => AnyWord::Never,
                    SearchMode::Hybrid => AnyWord::Fused,
                    SearchMode::Lexical => AnyWord::Fallback,
                    SearchMode::Semantic => AnyWord::Never,
                },
                meaning: (mode != SearchMode::Lexical).then_some(query.as_str()),
                floor: floor.unwrap_or(MEMORY_MIN_SIMILARITY),
                exclude_task: None,
                refs: root.as_ref().map(Option::as_ref),
            },
        )
    }

    /// The engine's own path into `memory.search`, widened with two things
    /// no public param exposes: a task whose own annotations are excluded
    /// from every list before the limit and the count run, not after, and a
    /// meaning query separate from the lexical expression.
    ///
    /// `task.brief`'s `derived_memory` passes its raw OR expression as
    /// `query` and the task's title, tags and project as `meaning` — the
    /// refusal of `raw` beside hybrid is for callers, and here the engine
    /// wrote both halves (D196). The task's own notes are not knowledge FOUND
    /// for it (#607), and a caller-visible `exclude_task` parameter would be
    /// one more thing `memory.search` documents for a filter nobody outside
    /// this one caller has a reason to ask for. Filtering the ALREADY-LIMITED
    /// page instead (the first cut of this fix) undercounted both the page
    /// and `total` whenever the task's own notes were dense enough to fill
    /// the slots a sibling's ruling needed — the exact D69 problem D147
    /// itself was ruled against — so the exclusion has to run inside the
    /// queries the limit and the count both read.
    ///
    /// `graph.query` passes no `meaning`: its edges claim the title's words,
    /// so it searches by words alone, all of them, with no any-word list.
    pub(crate) fn memory_search_excluding(
        &self,
        p: &Value,
        exclude_task_id: Option<&str>,
        meaning: Option<&str>,
    ) -> Result<Value, ApiError> {
        let raw = opt_bool(p, "raw")?.unwrap_or(false);
        self.search_fused(
            p,
            &Fusion {
                lexical: Some(if raw {
                    MatchMode::Raw
                } else {
                    MatchMode::Plain
                }),
                any_word: AnyWord::Never,
                meaning,
                floor: MEMORY_MIN_SIMILARITY,
                exclude_task: exclude_task_id,
                refs: None,
            },
        )
    }
}
