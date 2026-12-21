//! The meaning side of a search: whether it runs, and what it found.

use super::fusion::{Fused, HitKey};
use super::match_expr::{content_words, is_content};
use super::search_params::SearchWindow;
use super::*;

/// The semantic side of one search, when it compared anything.
pub(super) struct SemanticSide {
    /// Every entry at or above the floor, best first.
    pub(super) keys: Vec<HitKey>,
    pub(super) similarity: HashMap<HitKey, f64>,
    pub(super) chunk: HashMap<HitKey, i64>,
}

impl SemanticSide {
    pub(super) fn new(hits: Vec<vectors::SemanticHit>) -> SemanticSide {
        let mut side = SemanticSide {
            keys: Vec::with_capacity(hits.len()),
            similarity: HashMap::with_capacity(hits.len()),
            chunk: HashMap::with_capacity(hits.len()),
        };
        for h in hits {
            let key = HitKey {
                kind: h.kind,
                id: h.owner_id,
            };
            side.similarity.insert(key.clone(), h.similarity);
            side.chunk.insert(key.clone(), h.chunk);
            side.keys.push(key);
        }
        side
    }
}

impl Engine {
    /// The meaning query's content words and how many of them the model
    /// knows as whole tokens (#838's vocabulary gate), or `None` when no
    /// meaning was asked for.
    pub(super) fn meaning_profile(meaning: Option<&str>) -> Option<(usize, usize)> {
        meaning.map(|m| {
            let words: Vec<String> = content_words(m)
                .filter(|(_, bare)| is_content(bare))
                .map(|(_, bare)| bare)
                .collect();
            let known = words
                .iter()
                .filter(|w| crate::embed::is_known_word(w))
                .count();
            (words.len(), known)
        })
    }

    /// A `semantic_skipped` value: why meaning did not run, with the counts.
    pub(super) fn skipped(profile: Option<(usize, usize)>, code: &str, reason: &str) -> Value {
        let (content, known) = profile.unwrap_or((0, 0));
        json!({
            "code": code,
            "reason": reason,
            "content_words": content,
            "known_words": known,
        })
    }

    /// The embedded meaning query, or `None` with the `semantic_skipped`
    /// reason when the vocabulary gate refuses it or nothing embeds.
    pub(super) fn query_vector(
        meaning: Option<&str>,
        profile: Option<(usize, usize)>,
    ) -> (Option<crate::embed::QueryVector>, Value) {
        let mut semantic_skipped = Value::Null;
        let query_vector = match (meaning, profile) {
            (Some(_), Some((0, _))) => {
                semantic_skipped = Self::skipped(
                    profile,
                    "no_content_word",
                    "no word of three letters or more",
                );
                None
            }
            (Some(_), Some((content, known))) if known * 2 < content => {
                semantic_skipped =
                    Self::skipped(profile, "unknown_words", "not enough words the model knows");
                None
            }
            (Some(m), Some(_)) => match crate::embed::embed_query(m) {
                Some(v) => Some(crate::embed::QueryVector::new(&v)),
                None => {
                    semantic_skipped =
                        Self::skipped(profile, "unknown_words", "no word the model knows");
                    None
                }
            },
            _ => None,
        };
        (query_vector, semantic_skipped)
    }

    /// D240: the docs a source prefix admits, read only when the meaning
    /// side will run and has to narrow before it ranks.
    pub(super) fn prefix_doc_ids(
        &self,
        window: &SearchWindow,
        meaning_runs: bool,
    ) -> Result<Option<HashSet<String>>, ApiError> {
        Ok(match (&window.source_prefix, meaning_runs) {
            (Some(prefix), true) => {
                let mut stmt = self
                    .conn
                    .prepare("SELECT id FROM docs WHERE substr(source, 1, length(?1)) = ?1")?;
                let ids = stmt
                    .query_map(params![prefix], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                Some(ids)
            }
            _ => None,
        })
    }

    /// The similarity of each page entry the meaning side did not match,
    /// read below the floor so the row can still say how close it was.
    pub(super) fn below_floor_similarities<'k>(
        &self,
        q: &crate::embed::QueryVector,
        pass: &vectors::SemanticPass,
        page: &'k [Fused],
        sem_set: &HashSet<&HitKey>,
    ) -> HashMap<(vectors::Kind, &'k str), f64> {
        let keys: HashSet<(vectors::Kind, &str)> = page
            .iter()
            .filter(|h| !sem_set.contains(&h.key))
            .map(|h| (h.key.kind, h.key.id.as_str()))
            .collect();
        if keys.is_empty() {
            HashMap::new()
        } else {
            self.semantic_similarities(q, &keys, pass)
        }
    }
}
