//! What the rest of the engine asks the index: ranked entries, the similarity
//! of given ones, and a hit's snippet.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, OptionalExtension};

use super::cache::{indexed, read_key, Entry};
use super::rank::{best, rank, Kind, SemanticFilter, SemanticHit};
use super::reconcile::Reconciled;
use super::stored::load;
use crate::embed::{self, QueryVector};
use crate::engine::Engine;

/// The semantic list: the first `depth` hits, and how many entries in the
/// filter were at or above the floor.
#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SemanticHits {
    pub hits: Vec<SemanticHit>,
    pub total: usize,
}

/// One semantic pass: the hits at or above the floor (the first `depth`),
/// and how many entries were compared at all.
pub(crate) struct SemanticPass {
    pub hits: Vec<SemanticHit>,
    pub compared: usize,
    /// The reconcile failed, so nothing could be compared this time — not
    /// the same answer as an index with nothing in scope.
    pub failed: bool,
    /// The entries a pass inside a caller's transaction computed for itself,
    /// which [`Engine::semantic_similarities`] reads in place of the copy.
    this_call: Option<Vec<Entry>>,
}

impl Engine {
    /// D196's semantic list: every entry in `filter` whose best chunk's
    /// similarity to `query`, rounded to three decimals, is at or above
    /// `filter.min_similarity`, best first, then by `(kind, id)`; the first
    /// `filter.depth` of them, and how many there were. Reconciles the
    /// index first. Empty when the query has no known token.
    #[cfg(test)]
    pub(crate) fn semantic_candidates(
        &self,
        query: &str,
        filter: &SemanticFilter<'_>,
    ) -> SemanticHits {
        let Some(q) = embed::embed(query) else {
            return SemanticHits::default();
        };
        let all = SemanticFilter {
            depth: usize::MAX,
            ..filter.clone()
        };
        let mut hits = self.semantic_pass(&QueryVector::new(&q), &all).hits;
        let total = hits.len();
        hits.truncate(filter.depth);
        SemanticHits { hits, total }
    }

    /// [`Self::semantic_candidates`] for a query already embedded, which
    /// also says how many entries in the filter had a vector to compare:
    /// none means the semantic side had nothing to answer from (nothing
    /// indexed, or a reconcile that failed), which is not the
    /// same as comparing and finding nothing close.
    pub(crate) fn semantic_pass(
        &self,
        q: &QueryVector,
        filter: &SemanticFilter<'_>,
    ) -> SemanticPass {
        let reconciled = self.reconcile_vectors();
        let cache = self.vectors.borrow();
        let entries: &[Entry] = match &reconciled {
            Reconciled::Copy => &cache.entries,
            Reconciled::ThisCall(e) => e,
            Reconciled::Failed => &[],
        };
        let (hits, compared) = rank(entries, std::slice::from_ref(q), filter);
        drop(cache);
        SemanticPass {
            hits,
            compared,
            failed: matches!(reconciled, Reconciled::Failed),
            this_call: match reconciled {
                Reconciled::ThisCall(e) => Some(e),
                _ => None,
            },
        }
    }

    /// D237's pass over what is stored: [`Self::semantic_pass`] without the
    /// reconcile. The copy is brought to the stored vectors at the current
    /// generation when it is behind, and nothing is embedded or written; an
    /// entry with no stored vector is simply not compared. A later search
    /// at the same generation embeds only what is still missing.
    pub(crate) fn stored_pass(
        &self,
        queries: &[QueryVector],
        filter: &SemanticFilter<'_>,
    ) -> rusqlite::Result<Vec<SemanticHit>> {
        let mut cache = self.vectors.borrow_mut();
        let snapshot = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Deferred,
        )?;
        let indexed = indexed(&snapshot)?;
        let key = read_key(&snapshot, indexed)?;
        if cache.key != Some(key) {
            cache.reset_copy();
            cache.entries = load(&snapshot, indexed)?;
            #[cfg(test)]
            {
                cache.loads += 1;
            }
            cache.key = Some(key);
        }
        snapshot.commit()?;
        Ok(rank(&cache.entries, queries, filter).0)
    }

    /// The rounded similarity to `q` of each of `keys` that has a vector in
    /// the copy, below the floor or not: what a hit the words found says
    /// about its meaning. Reads the copy as the last pass left it, without
    /// reconciling again.
    pub(crate) fn semantic_similarities<'k>(
        &self,
        q: &QueryVector,
        keys: &HashSet<(Kind, &'k str)>,
        pass: &SemanticPass,
    ) -> HashMap<(Kind, &'k str), f64> {
        // Keyed by position so a lookup with the copy's own `&str` finds a
        // caller's key without cloning either.
        let wanted: Vec<(Kind, &'k str)> = keys.iter().copied().collect();
        let index: HashMap<(Kind, &str), usize> =
            wanted.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let cache = self.vectors.borrow();
        let entries: &[Entry] = pass.this_call.as_deref().unwrap_or(&cache.entries);
        entries
            .iter()
            .filter_map(|e| {
                let i = *index.get(&(e.kind, e.owner_id.as_str()))?;
                Some((wanted[i], best(e, q).1))
            })
            .collect()
    }

    /// The text of chunk `chunk` of an entry, cut again from its source row
    /// the way it was cut to embed it: a semantic hit's snippet. `None` when
    /// the entry or the chunk is gone.
    pub(crate) fn semantic_snippet(
        &self,
        kind: Kind,
        owner_id: &str,
        chunk: i64,
    ) -> Option<String> {
        let chunks = match kind {
            Kind::Doc => {
                let (title, body): (String, String) = self
                    .conn
                    .query_row(
                        "SELECT title, search_body FROM docs WHERE id = ?1",
                        params![owner_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .ok()??;
                embed::chunk::chunk_doc(&title, &body)
            }
            Kind::Annotation => {
                let body: String = self
                    .conn
                    .query_row(
                        "SELECT body FROM annotations WHERE id = ?1 AND removed IS NULL",
                        params![owner_id],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()??;
                embed::chunk::chunk_annotation(&body)
            }
        };
        usize::try_from(chunk)
            .ok()
            .and_then(|ix| chunks.into_iter().nth(ix))
    }
}
