//! Which entries a pass compares, and the order their similarity gives them.

use std::collections::HashSet;

use super::cache::Entry;
use crate::embed::{self, QueryVector};

/// What a vector belongs to. Ordered as the words sort, so a tie on
/// similarity breaks the same way D196's `(kind, id)` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Annotation,
    Doc,
}

impl Kind {
    #[cfg(test)]
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Annotation => "annotation",
            Kind::Doc => "doc",
        }
    }
}

/// Which entries the semantic list is drawn from, with the lexical arms'
/// meaning in `engine/memory/lexical.rs`: a doc's project is its own column, an
/// annotation's is its task's; `include_unscoped` widens a project to
/// entries with none; `exclude_task` drops that task's own annotations.
#[derive(Clone, Debug)]
pub(crate) struct SemanticFilter<'a> {
    /// One of [`super::MEMORY_SCOPES`].
    pub scope: &'a str,
    pub project: Option<&'a str>,
    pub include_unscoped: bool,
    pub exclude_task: Option<&'a str>,
    /// D240: when set, only these docs (and no annotation) — the ids a
    /// `source_prefix` admits, read from `docs` by the caller.
    pub doc_ids: Option<&'a HashSet<String>>,
    /// The floor, compared with the similarity after rounding.
    pub min_similarity: f64,
    /// How many hits to return, best first.
    pub depth: usize,
}

/// One entry's best chunk.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SemanticHit {
    pub kind: Kind,
    pub owner_id: String,
    /// The chunk's index in what [`crate::embed::chunk`] cuts from the
    /// entry's text, which [`Engine::semantic_snippet`] cuts again.
    pub chunk: i64,
    /// Cosine to the query, rounded to three decimals.
    pub similarity: f64,
}

fn in_filter(e: &Entry, f: &SemanticFilter<'_>) -> bool {
    let scoped = match f.scope {
        "docs" => e.kind == Kind::Doc,
        "annotations" => e.kind == Kind::Annotation,
        _ => true,
    };
    let in_project = match f.project {
        None => true,
        Some(p) => match e.project.as_deref() {
            Some(q) => q == p,
            None => f.include_unscoped,
        },
    };
    let excluded = f.exclude_task.is_some() && e.task_id.as_deref() == f.exclude_task;
    let admitted = f.doc_ids.is_none_or(|ids| ids.contains(&e.owner_id));
    scoped && in_project && !excluded && admitted
}

/// The best chunk of `e` for `query`, by rounded similarity, the lowest
/// chunk index on a tie.
pub(super) fn best(e: &Entry, query: &QueryVector) -> (i64, f64) {
    let mut top = (i64::MAX, f64::NEG_INFINITY);
    for (ix, s) in &e.chunks {
        let sim = embed::round_similarity(s.similarity(query));
        if sim > top.1 || (sim == top.1 && *ix < top.0) {
            top = (*ix, sim);
        }
    }
    top
}

/// The entries in `filter` at or above its floor, best first, then by
/// `(kind, id)`, the first `filter.depth` of them; and how many entries in
/// the filter were compared. An entry scores its best chunk against the
/// best of `queries` (one for a search; a new doc's chunks for D237), the
/// lowest chunk index on a tie.
pub(super) fn rank(
    entries: &[Entry],
    queries: &[QueryVector],
    filter: &SemanticFilter<'_>,
) -> (Vec<SemanticHit>, usize) {
    let mut compared = 0;
    let mut hits: Vec<SemanticHit> = entries
        .iter()
        .filter(|e| in_filter(e, filter))
        .filter_map(|e| {
            compared += 1;
            let (chunk, similarity) = queries.iter().map(|q| best(e, q)).fold(
                (i64::MAX, f64::NEG_INFINITY),
                |top, (ix, sim)| {
                    if sim > top.1 || (sim == top.1 && ix < top.0) {
                        (ix, sim)
                    } else {
                        top
                    }
                },
            );
            (similarity >= filter.min_similarity).then(|| SemanticHit {
                kind: e.kind,
                owner_id: e.owner_id.clone(),
                chunk,
                similarity,
            })
        })
        .collect();
    hits.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then(a.kind.cmp(&b.kind))
            .then_with(|| a.owner_id.cmp(&b.owner_id))
    });
    hits.truncate(filter.depth);
    (hits, compared)
}
