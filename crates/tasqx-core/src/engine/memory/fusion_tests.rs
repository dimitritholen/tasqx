//! The order and the page of fused hits.

use super::fusion::{
    fuse, page_of, Fused, HitKey, Ranked, Via, FUSION_K, WEIGHT_ALL_WORDS, WEIGHT_ANY_WORD,
    WEIGHT_SEMANTIC,
};

fn pool(n: usize) -> Vec<Fused> {
    (0..n)
        .map(|i| Fused {
            key: HitKey::parse("doc", format!("d{i}")),
            via: Via::Lexical,
            score: 1.0,
        })
        .collect()
}

/// D292: the hybrid fusion ranks a bounded pool, while `total` counts
/// every match. `has_more` speaks for the pool a cursor can reach: past
/// its end it is false, as `next_offset` is null, however many matches
/// lie beyond the depth.
#[test]
fn has_more_and_next_offset_agree_at_the_end_of_a_capped_pool() {
    let fused = pool(3);
    // Five counted matches, of which the pool holds three.
    let keys: Vec<HitKey> = (0..5)
        .map(|i| HitKey::parse("doc", format!("d{i}")))
        .collect();
    let counted = keys.iter().collect();
    let (page, has_more, next) = page_of(fused, 2, 5, &counted);
    assert_eq!(page.len(), 1);
    assert!(!has_more);
    assert_eq!(next, None);

    let (page, has_more, next) = page_of(pool(3), 0, 2, &counted);
    assert_eq!(page.len(), 2);
    assert!(has_more);
    assert_eq!(next, Some(2));

    // A count-only page names no next offset.
    let (page, has_more, next) = page_of(pool(3), 0, 0, &counted);
    assert!(page.is_empty());
    assert!(has_more);
    assert_eq!(next, None);
}

/// [`fuse`] with `via` read from which lists hold a key: `true` marks a
/// words list.
fn fuse_lists(lists: &[(Ranked<'_>, bool)]) -> Vec<Fused> {
    let on = |lexical: bool| -> std::collections::HashSet<&HitKey> {
        lists
            .iter()
            .filter(|(_, l)| *l == lexical)
            .flat_map(|(r, _)| r.keys)
            .collect()
    };
    let (lex, sem) = (on(true), on(false));
    let ranked: Vec<Ranked<'_>> = lists
        .iter()
        .map(|(r, _)| Ranked {
            keys: r.keys,
            weight: r.weight,
        })
        .collect();
    fuse(&ranked, &|k| match (lex.contains(k), sem.contains(k)) {
        (true, true) => Via::Both,
        (true, false) => Via::Lexical,
        _ => Via::Semantic,
    })
}

fn key(kind: &str, id: &str) -> HitKey {
    HitKey::parse(kind, id.to_string())
}

fn words(keys: &[HitKey]) -> (Ranked<'_>, bool) {
    (
        Ranked {
            keys,
            weight: WEIGHT_ALL_WORDS,
        },
        true,
    )
}

fn any(keys: &[HitKey]) -> (Ranked<'_>, bool) {
    (
        Ranked {
            keys,
            weight: WEIGHT_ANY_WORD,
        },
        true,
    )
}

fn meaning(keys: &[HitKey]) -> (Ranked<'_>, bool) {
    (
        Ranked {
            keys,
            weight: WEIGHT_SEMANTIC,
        },
        false,
    )
}

/// D196's tie order: equal fused scores go to `both`, then `lexical`,
/// then `semantic`, then `(kind, id)` — never to whichever the map
/// happened to yield first.
#[test]
fn fusion_ties_go_to_both_then_lexical_then_semantic_then_kind_and_id() {
    // Equal weights make a tie: first on the words list and first on an
    // equally weighted meaning list.
    let l = [key("doc", "z-lex")];
    let m = [key("annotation", "a-sem")];
    let fused = fuse_lists(&[
        words(&l),
        (
            Ranked {
                keys: &m,
                weight: WEIGHT_ALL_WORDS,
            },
            false,
        ),
    ]);
    let order: Vec<(&str, Via)> = fused.iter().map(|f| (f.key.id.as_str(), f.via)).collect();
    assert_eq!(
        order,
        [("z-lex", Via::Lexical), ("a-sem", Via::Semantic)],
        "lexical wins a tie with semantic, whatever the ids"
    );
    assert_eq!(fused[0].score, fused[1].score);

    // Two lists over the same two keys in crossed order and equal
    // weight: every score ties, so the tie falls to (kind, id).
    let l = [key("doc", "b"), key("annotation", "c")];
    let m = [key("annotation", "c"), key("doc", "b")];
    let fused = fuse_lists(&[
        words(&l),
        (
            Ranked {
                keys: &m,
                weight: WEIGHT_ALL_WORDS,
            },
            false,
        ),
    ]);
    let order: Vec<&str> = fused.iter().map(|f| f.key.id.as_str()).collect();
    assert_eq!(order, ["c", "b"], "annotation sorts before doc");
    assert!(fused.iter().all(|f| f.via == Via::Both));
}

/// #838's tuned weights: meaning outweighs words at the same rank, and
/// the any-word list is a tiebreaker, never a rival — its first hit
/// scores below the all-words list's tenth.
#[test]
fn the_tuned_weights_rank_meaning_then_every_word_then_any_word() {
    let l: Vec<HitKey> = (0..10).map(|i| key("doc", &format!("w{i}"))).collect();
    let a = [key("doc", "a0")];
    let m = [key("doc", "m0")];
    let fused = fuse_lists(&[words(&l), any(&a), meaning(&m)]);
    let order: Vec<&str> = fused.iter().map(|f| f.key.id.as_str()).collect();
    assert_eq!(order.first(), Some(&"m0"));
    assert_eq!(order.last(), Some(&"a0"));
    assert_eq!(fused[0].score, WEIGHT_SEMANTIC / (FUSION_K + 1.0));
    // An entry on both lexical lists and the meaning list is `both`.
    let fused = fuse_lists(&[words(&l[..1]), any(&l[..1]), meaning(&l[..1])]);
    assert_eq!(fused[0].via, Via::Both);
    assert_eq!(
        fused[0].score,
        WEIGHT_ALL_WORDS / (FUSION_K + 1.0)
            + WEIGHT_ANY_WORD / (FUSION_K + 1.0)
            + WEIGHT_SEMANTIC / (FUSION_K + 1.0)
    );
}

/// A list of one side alone keeps its own order, so `mode: lexical`
/// returns bm25's.
#[test]
fn fusion_of_one_list_keeps_its_order() {
    let keys: Vec<HitKey> = ["q", "a", "m", "b"].iter().map(|i| key("doc", i)).collect();
    let fused = fuse_lists(&[words(&keys)]);
    let order: Vec<&str> = fused.iter().map(|f| f.key.id.as_str()).collect();
    assert_eq!(order, ["q", "a", "m", "b"]);
}
