//! One search, from its lists to its answer.

use super::fusion::{fuse, page_of, HitKey, Via};
use super::hit_rows::PageRow;
use super::meaning::SemanticSide;
use super::search::{AnyWord, Fusion, MatchMode};
use super::search_params::SearchWindow;
use super::*;

impl Engine {
    /// One search as `f` describes it: its lists, fused, and the page cut
    /// from the fusion. Only the page's rows are read whole.
    pub(super) fn search_fused(&self, p: &Value, f: &Fusion<'_>) -> Result<Value, ApiError> {
        let window = SearchWindow::parse(p, f.exclude_task, f.refs)?;

        // The meaning side runs only for a content word (an identifier is
        // looked up by its characters), and — #838's vocabulary gate — only
        // when the model knows at least half of the query's content words as
        // whole tokens: text it spells out in pieces, or has no words for,
        // embeds to a direction near everything, and its "matches" are noise
        // above the floor. It counts as having run only when it compared
        // something; `semantic_skipped` says why when it did not.
        //
        // Content words are the search's own ([`content_words`], three
        // letters or more), and each is asked of the model on its own, so the
        // counts always agree with whether meaning was worth running.
        let profile = Self::meaning_profile(f.meaning);
        let (query_vector, mut semantic_skipped) = Self::query_vector(f.meaning, profile);
        // Caps are the hybrid fusion's alone: every other search ranks every
        // match, as D41 always has.
        let hybrid = f.any_word == AnyWord::Fused;
        // D240: the docs the prefix admits, read with the lexical side's own
        // compare, so the meaning side narrows before it ranks and counts.
        let doc_ids = self.prefix_doc_ids(&window, query_vector.is_some())?;
        let mut semantic_pass = query_vector.as_ref().map(|q| {
            self.semantic_pass(
                q,
                &vectors::SemanticFilter {
                    scope: &window.scope,
                    project: window.project.as_deref(),
                    include_unscoped: window.include_unscoped,
                    exclude_task: f.exclude_task,
                    doc_ids: doc_ids.as_ref(),
                    min_similarity: f.floor,
                    depth: usize::MAX,
                },
            )
        });
        let semantic = semantic_pass
            .as_mut()
            .filter(|pass| pass.compared > 0)
            .map(|pass| SemanticSide::new(std::mem::take(&mut pass.hits)));
        if let (Some(pass), None) = (&semantic_pass, &semantic) {
            semantic_skipped = if pass.failed {
                Self::skipped(
                    profile,
                    "unavailable",
                    "the meaning index could not be read this time",
                )
            } else {
                Self::skipped(profile, "no_vectors", "nothing indexed to compare against")
            };
        }
        let cap = |n: usize| hybrid.then_some(n);

        // #93: the lists and the page answer from one point in time.
        let snapshot = self.search_snapshot()?;
        let (all_words, any_word, fell_back) = self.lexical_lists(p, f, &window, hybrid)?;
        #[cfg(test)]
        search_tests::after_lexical_rank();

        let all_set: HashSet<&HitKey> = all_words.iter().flat_map(|l| l.rowids.keys()).collect();
        let any_set: HashSet<&HitKey> = any_word.iter().flat_map(|l| l.rowids.keys()).collect();
        let sem_set: HashSet<&HitKey> = semantic.iter().flat_map(|s| &s.keys).collect();
        // `total` counts what every word and meaning matched. An entry that
        // holds only some of the words fills a page beyond them but is not
        // counted — unless nothing else matched, when the any-word matches
        // ARE the answer (D193's fallback).
        let counted: HashSet<&HitKey> = if all_set.is_empty() && sem_set.is_empty() {
            any_set.clone()
        } else {
            all_set.union(&sem_set).copied().collect()
        };
        let total = counted.len();

        let lists = Self::ranked_lists(
            all_words.as_ref(),
            any_word.as_ref(),
            semantic.as_ref(),
            cap,
        );
        // `via` is read from every match, not from the capped lists the
        // fusion ranks: an entry past a cap that another side found is still
        // `both`.
        let via_of = |k: &HitKey| {
            let lexical = all_set.contains(k) || any_set.contains(k);
            match (lexical, sem_set.contains(k)) {
                (true, true) => Via::Both,
                (true, false) => Via::Lexical,
                _ => Via::Semantic,
            }
        };
        let (page, has_more, next_offset) =
            page_of(fuse(&lists, &via_of), window.offset, window.limit, &counted);

        // Whole rows for the page alone, each snippet cut by the expression
        // that found it: all the words when it holds them, any word when not.
        let partial = |k: &HitKey| !all_set.contains(k) && any_set.contains(k);
        // One MATCH pass for every lexical row on the page: the any-word
        // expression matches whatever the all-words one does, so it cuts a
        // snippet for both kinds of hit. It reads each lexical hit at its
        // full-text rowid, from whichever list matched it: both expressions
        // match the same table, so a row has one.
        let lexical_rowids: Vec<i64> = page
            .iter()
            .map(|h| &h.key)
            .filter(|k| all_set.contains(k) || any_set.contains(k))
            .filter_map(|k| {
                [&all_words, &any_word]
                    .into_iter()
                    .flatten()
                    .find_map(|l| l.rowids.get(k).copied())
            })
            .collect();
        let mut rows: HashMap<HitKey, PageRow> = match (&any_word, &all_words) {
            (Some(l), _) => self.lexical_rows(&window, &l.expr, false, &lexical_rowids)?,
            (None, Some(l)) => {
                let raw = matches!(f.lexical, Some(MatchMode::Raw));
                self.lexical_rows(&window, &l.expr, raw, &lexical_rowids)?
            }
            (None, None) => HashMap::new(),
        };
        let below_floor = match (&query_vector, &semantic_pass) {
            (Some(q), Some(pass)) if semantic.is_some() => {
                self.below_floor_similarities(q, pass, &page, &sem_set)
            }
            _ => HashMap::new(),
        };

        let mut hits = Vec::with_capacity(page.len());
        let mut files = Vec::new();
        for fused in &page {
            let row = match rows.remove(&fused.key) {
                Some(row) => Some(row),
                None => self.semantic_only_row(&fused.key, semantic.as_ref(), window.refs)?,
            };
            // An entry deleted between the list and the row has no row;
            // this connection cannot race itself, but a row is not assumed.
            let Some((mut row, file)) = row else { continue };
            let similarity = semantic
                .as_ref()
                .and_then(|s| s.similarity.get(&fused.key).copied())
                .or_else(|| {
                    below_floor
                        .get(&(fused.key.kind, fused.key.id.as_str()))
                        .copied()
                });
            let is_partial = partial(&fused.key);
            row["via"] = json!(fused.via.as_str());
            row["partial"] = json!(is_partial);
            row["similarity"] = json!(similarity);
            row["score"] = json!(fused.score);
            // D154's contract: a number, lower is better, not a threshold.
            // Negated, so a client sorting ascending gets the result's order.
            row["rank"] = json!(-fused.score);
            files.extend(file.map(|file| (hits.len(), file)));
            hits.push(row);
        }
        drop(snapshot);
        self.check_page_files(&mut hits, files, f.refs.flatten());

        // D69: `matched` is the words expression that decided the words
        // side — D193's OR when it stood in for the all-words search, as it
        // always has; null when no words expression ran (`mode: semantic`).
        let any_word_ran = any_word.is_some();
        let matched = if fell_back {
            any_word.as_ref().map(|l| l.expr.clone())
        } else {
            all_words.as_ref().map(|l| l.expr.clone())
        };
        Ok(json!({
            "count": hits.len(),
            "total": total,
            // Whether a COUNTED match was left behind (#132): partial hits
            // past `total` fill a page without making it longer.
            "has_more": has_more,
            "next_offset": next_offset,
            "hits": hits,
            "matched": matched,
            // The any-word expression, when it ran (#838).
            "matched_any": any_word.map(|l| l.expr),
            // D193: no entry held every word, and the any-word list ran —
            // a fact about the store, not about which hits the page holds.
            "relaxed": fell_back || (all_set.is_empty() && any_word_ran),
            // D196: the meaning side's model and floor, or null when it did
            // not run or compared nothing.
            "semantic": semantic.as_ref().map(|_| json!({
                "model": crate::embed::MODEL_ID,
                "min_similarity": f.floor,
            })),
            // #838: why meaning did not run when it was asked for — null
            // when it ran, and when it was not asked (`mode: lexical`).
            "semantic_skipped": semantic_skipped,
        }))
    }

    /// The snapshot a search's lexical lists and page reads share (#93, D288),
    /// or `None` when the caller's own transaction already is one.
    ///
    /// Without it a non-merge `store.import` committing between the two moved
    /// a match to a new full-text rowid, and the page read by the rowid the
    /// list ranked found nothing. DEFERRED, as `task.get`'s, so it never takes
    /// the write lock; opened after the semantic pass, so that pass can still
    /// store what it embedded. A caller already inside a transaction
    /// (`task.brief`) owns the snapshot, and `unchecked_transaction` is not
    /// reentrant.
    fn search_snapshot(&self) -> Result<Option<rusqlite::Transaction<'_>>, ApiError> {
        Ok(self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?)
    }
}
