//! Reciprocal-rank fusion (D196): ranked lists of hits in, one list and its
//! page out.

use super::lexical::LexicalList;
use super::meaning::SemanticSide;
use super::*;

/// Reciprocal-rank fusion's constant: a hit at rank `r` of a list scores
/// `weight / (FUSION_K + r)` (D196, tuned in #838).
pub(super) const FUSION_K: f64 = 20.0;

/// Each list's weight in the fusion (D196, tuned in #838): the all-words
/// list, D193's any-word list, and the semantic list.
pub(super) const WEIGHT_ALL_WORDS: f64 = 1.0;

pub(super) const WEIGHT_ANY_WORD: f64 = 0.35;

pub(super) const WEIGHT_SEMANTIC: f64 = 1.3;

/// How deep the all-words list (and D193's fallback under `mode: lexical`)
/// takes part in the fusion, by bm25, and the semantic list by similarity: a
/// constant, so fusion work is bounded and nothing a hit says moves with
/// `limit`. `total`, `via` and `partial` still read every match (#838).
pub(super) const ALL_WORDS_DEPTH: usize = 1000;

/// How deep D193's any-word list is taken in hybrid mode, by bm25: a
/// constant, so which hits it finds — and so `via` and `partial` — never
/// move with `limit`, and a common word never scans a whole store (#838).
pub(super) const ANY_WORD_DEPTH: usize = 200;

/// A hit's identity across the lists. Ordered `(kind, id)`, the tie order
/// D196 ends on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct HitKey {
    pub(super) kind: vectors::Kind,
    pub(super) id: String,
}

impl HitKey {
    pub(super) fn parse(kind: &str, id: String) -> HitKey {
        HitKey {
            kind: if kind == "doc" {
                vectors::Kind::Doc
            } else {
                vectors::Kind::Annotation
            },
            id,
        }
    }
}

/// Which side found a fused hit. Declared in D196's tie order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Via {
    Both,
    Lexical,
    Semantic,
}

impl Via {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Via::Both => "both",
            Via::Lexical => "lexical",
            Via::Semantic => "semantic",
        }
    }
}

/// One ranked list going into the fusion, and its weight.
pub(super) struct Ranked<'a> {
    pub(super) keys: &'a [HitKey],
    pub(super) weight: f64,
}

/// One hit of the fused list.
#[derive(Debug)]
pub(super) struct Fused {
    pub(super) key: HitKey,
    pub(super) via: Via,
    pub(super) score: f64,
}

/// Weighted reciprocal-rank fusion (D196): a hit scores Σ weight/(k + rank)
/// over the lists it is on, ranks counted from 1 over each WHOLE list — so a
/// hit's score, and which side found it, never depend on how many hits the
/// caller asked for. Best first; a tie goes to `both` before `lexical`
/// before `semantic`, then to `(kind, id)`. One list alone keeps its order.
pub(super) fn fuse(lists: &[Ranked<'_>], via_of: &dyn Fn(&HitKey) -> Via) -> Vec<Fused> {
    let mut acc: HashMap<&HitKey, f64> = HashMap::new();
    for list in lists {
        for (i, k) in list.keys.iter().enumerate() {
            *acc.entry(k).or_insert(0.0) += list.weight / (FUSION_K + (i + 1) as f64);
        }
    }
    let mut out: Vec<Fused> = acc
        .into_iter()
        .map(|(key, score)| Fused {
            key: key.clone(),
            via: via_of(key),
            score,
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.via.cmp(&b.via))
            .then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// D292: the page of `fused` from `offset`, whether a counted match is left
/// in the pool after it, and the `next_offset` that names the entry after
/// the page while any is left (null once none is, and for a count-only
/// `limit: 0` page). Both answer for the pool the fusion ranked: a hybrid
/// search ranks each list to its depth ([`ALL_WORDS_DEPTH`],
/// [`ANY_WORD_DEPTH`]), so a cursor reaches that far while `total` counts
/// every match.
pub(super) fn page_of(
    fused: Vec<Fused>,
    offset: usize,
    limit: usize,
    counted: &HashSet<&HitKey>,
) -> (Vec<Fused>, bool, Option<usize>) {
    let len = fused.len();
    let reached = offset.saturating_add(limit).min(len);
    let has_more = fused.iter().skip(reached).any(|h| counted.contains(&h.key));
    let page: Vec<Fused> = fused.into_iter().skip(offset).take(limit).collect();
    let reached = offset.saturating_add(page.len());
    let next = (limit > 0 && page.len() == limit && reached < len).then_some(reached);
    (page, has_more, next)
}

impl Engine {
    /// The ranked lists the fusion reads, each at its weight and cap.
    pub(super) fn ranked_lists<'a>(
        all_words: Option<&'a LexicalList>,
        any_word: Option<&'a LexicalList>,
        semantic: Option<&'a SemanticSide>,
        cap: impl Fn(usize) -> Option<usize>,
    ) -> Vec<Ranked<'a>> {
        let mut lists = Vec::new();
        if let Some(l) = all_words {
            lists.push(Ranked {
                keys: &l.keys,
                weight: WEIGHT_ALL_WORDS,
            });
        }
        if let Some(l) = any_word {
            lists.push(Ranked {
                keys: &l.keys,
                // In D193's fallback the any-word list is the only one, and
                // its weight moves nothing.
                weight: WEIGHT_ANY_WORD,
            });
        }
        if let Some(s) = semantic {
            lists.push(Ranked {
                // The same constant depth as the all-words list: the fusion
                // does bounded work, and `total` still counts every match.
                keys: &s.keys[..s.keys.len().min(cap(ALL_WORDS_DEPTH).unwrap_or(usize::MAX))],
                weight: WEIGHT_SEMANTIC,
            });
        }
        lists
    }
}
