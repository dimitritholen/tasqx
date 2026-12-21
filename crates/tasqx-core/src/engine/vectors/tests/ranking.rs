//! What the filter admits, the order of the hits, and their snippets.

use serde_json::json;

use super::super::rank::{Kind, SemanticFilter};
use super::super::retrieval::SemanticHits;
use super::fixtures::{add_doc, add_note, add_task, everything, id, GIRAFFE, VOLCANO};
use crate::embed;
use crate::Engine;

/// The enum orders as its words do, which is the `(kind, id)` tie-break.
#[test]
fn kinds_order_as_their_names() {
    assert!(Kind::Annotation < Kind::Doc);
    assert!(Kind::Annotation.as_str() < Kind::Doc.as_str());
}

#[test]
fn the_filter_matches_the_lexical_arms() {
    let e = Engine::open_in_memory().unwrap();
    // Before any project exists, so it inherits no default project.
    let loose_task = add_task(&e, "lt");
    e.project_create(&json!({ "name": "zoo" })).unwrap();
    e.project_create(&json!({ "name": "farm" })).unwrap();
    let zoo_doc = id(&e
        .memory_add(&json!({ "title": "Z", "body": GIRAFFE, "project": "zoo" }))
        .unwrap());
    let farm_doc = id(&e
        .memory_add(&json!({ "title": "F", "body": GIRAFFE, "project": "farm" }))
        .unwrap());
    let global_doc = add_doc(&e, "G", GIRAFFE);
    let zoo_task = id(&e
        .task_add(&json!({ "title": "zt", "project": "zoo" }))
        .unwrap());
    let zoo_note = add_note(&e, &zoo_task, GIRAFFE);
    let loose_note = add_note(&e, &loose_task, GIRAFFE);

    let ids = |f: SemanticFilter<'_>| -> Vec<String> {
        let mut v: Vec<String> = e
            .semantic_candidates(GIRAFFE, &f)
            .hits
            .into_iter()
            .map(|h| h.owner_id)
            .collect();
        v.sort();
        v
    };
    let sorted = |mut v: Vec<&String>| -> Vec<String> {
        v.sort();
        v.into_iter().cloned().collect()
    };
    let base = everything();
    assert_eq!(
        ids(base.clone()),
        sorted(vec![
            &zoo_doc,
            &farm_doc,
            &global_doc,
            &zoo_note,
            &loose_note
        ])
    );
    assert_eq!(
        ids(SemanticFilter {
            scope: "docs",
            ..base.clone()
        }),
        sorted(vec![&zoo_doc, &farm_doc, &global_doc])
    );
    assert_eq!(
        ids(SemanticFilter {
            scope: "annotations",
            ..base.clone()
        }),
        sorted(vec![&zoo_note, &loose_note])
    );
    assert_eq!(
        ids(SemanticFilter {
            project: Some("zoo"),
            ..base.clone()
        }),
        sorted(vec![&zoo_doc, &zoo_note]),
        "a note's project is its task's"
    );
    assert_eq!(
        ids(SemanticFilter {
            project: Some("zoo"),
            include_unscoped: true,
            ..base.clone()
        }),
        sorted(vec![&zoo_doc, &global_doc, &zoo_note, &loose_note]),
        "widened to entries with no project, never to another project's"
    );
    assert_eq!(
        ids(SemanticFilter {
            exclude_task: Some(&zoo_task),
            ..base.clone()
        }),
        sorted(vec![&zoo_doc, &farm_doc, &global_doc, &loose_note]),
        "the task's own notes go"
    );
}

#[test]
fn hits_are_ordered_floored_rounded_and_cut_to_depth() {
    let e = Engine::open_in_memory().unwrap();
    let a = add_doc(&e, "A", GIRAFFE);
    let b = add_doc(&e, "B", GIRAFFE);
    let task = add_task(&e, "t");
    let n = add_note(&e, &task, GIRAFFE);
    let far = add_doc(&e, "Geology", VOLCANO);
    let mut f = SemanticFilter {
        min_similarity: 0.0,
        ..everything()
    };
    let all = e.semantic_candidates(GIRAFFE, &f);
    for w in all.hits.windows(2) {
        assert!(
            w[0].similarity > w[1].similarity
                || (w[0].similarity == w[1].similarity
                    && (w[0].kind, &w[0].owner_id) < (w[1].kind, &w[1].owner_id)),
            "best first, then (kind, id): {:?}",
            all.hits
        );
    }
    for h in &all.hits {
        assert_eq!(h.similarity, embed::round_similarity(h.similarity as f32));
        assert_eq!((h.similarity * 1000.0).round() / 1000.0, h.similarity);
    }
    assert_eq!(all.total, all.hits.len());
    let far_sim = all
        .hits
        .iter()
        .find(|h| h.owner_id == far)
        .expect("a zero floor admits everything")
        .similarity;

    f.min_similarity = far_sim + 0.001;
    let floored = e.semantic_candidates(GIRAFFE, &f);
    assert!(
        floored.hits.iter().all(|h| h.owner_id != far),
        "below the floor"
    );
    f.min_similarity = far_sim;
    let at = e.semantic_candidates(GIRAFFE, &f);
    assert!(
        at.hits.iter().any(|h| h.owner_id == far),
        "at the floor is in"
    );

    f.depth = 2;
    f.min_similarity = 0.9;
    let cut = e.semantic_candidates(GIRAFFE, &f);
    assert_eq!(cut.total, 3, "total counts past the depth");
    assert_eq!(cut.hits.len(), 2);
    // The three copies tie; the note sorts first by kind, then docs by id.
    let mut docs = [a, b];
    docs.sort();
    assert_eq!(
        cut.hits
            .iter()
            .map(|h| h.owner_id.clone())
            .collect::<Vec<_>>(),
        [n, docs[0].clone()]
    );
}

#[test]
fn a_query_with_no_known_token_finds_nothing() {
    let e = Engine::open_in_memory().unwrap();
    add_doc(&e, "Wildlife", GIRAFFE);
    let f = SemanticFilter {
        min_similarity: 0.0,
        ..everything()
    };
    assert_eq!(e.semantic_candidates("🙂", &f), SemanticHits::default());
}

#[test]
fn the_snippet_is_the_best_chunk_cut_again_from_the_row() {
    let e = Engine::open_in_memory().unwrap();
    let body = format!("# Animals\n\n{GIRAFFE}\n\n# Rocks\n\n{VOLCANO}");
    let doc = add_doc(&e, "Field guide", &body);
    let hit = e
        .semantic_candidates(
            VOLCANO,
            &SemanticFilter {
                min_similarity: 0.0,
                ..everything()
            },
        )
        .hits
        .into_iter()
        .find(|h| h.owner_id == doc)
        .unwrap();
    let chunks = embed::chunk::chunk_doc("Field guide", &body);
    assert!(!chunks.is_empty());
    let snippet = e.semantic_snippet(Kind::Doc, &doc, hit.chunk).unwrap();
    assert_eq!(Some(&snippet), chunks.get(hit.chunk as usize));
    assert!(snippet.contains("Volcanic"), "{snippet}");

    let task = add_task(&e, "t");
    let note = add_note(&e, &task, GIRAFFE);
    assert_eq!(
        e.semantic_snippet(Kind::Annotation, &note, 0).as_deref(),
        Some(GIRAFFE)
    );
    assert_eq!(e.semantic_snippet(Kind::Annotation, &note, 1), None);
    assert_eq!(e.semantic_snippet(Kind::Doc, &note, 0), None);
}
