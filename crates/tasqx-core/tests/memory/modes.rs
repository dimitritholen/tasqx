//! One side of a search alone: the `lexical` and `semantic` modes, the
//! `min_similarity` floor, and the gate that skips meaning for a query whose words
//! the model does not know.

use crate::common::{call, engine};
use crate::support::{hit_titles, hits, meaning_store, search};
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

/// Review #838: `semantic` says the meaning side ran only when it compared
/// something; a store with no vectors to compare echoes null.
#[test]
fn semantic_is_null_when_nothing_was_compared() {
    let e = engine();
    let out = search(&e, json!({ "query": "authentication problems" }));
    assert_eq!(out["semantic"], Value::Null, "{out}");
}

#[test]
fn raw_is_refused_beside_hybrid_or_semantic() {
    let e = meaning_store();
    for mode in ["hybrid", "semantic"] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "login", "raw": true, "mode": mode }),
        )
        .expect_err("raw with a meaning mode");
        assert_eq!(err.code, ErrorCode::BadRequest, "{mode}");
        assert!(err.message.contains("lexical"), "{}", err.message);
    }
    // `raw` alone is lexical.
    let out = search(&e, json!({ "query": "login", "raw": true }));
    assert_eq!(out["semantic"], Value::Null, "{out}");
    assert_eq!(out["count"], json!(1), "{out}");
}

/// `mode: semantic` is the meaning list alone: no lexical expression runs,
/// so `matched` is null and nothing is relaxed; scope and project still hold.
#[test]
fn semantic_mode_is_the_meaning_list_alone() {
    let e = meaning_store();
    call(&e, "project.create", json!({ "name": "auth" })).expect("project");
    e.memory_add(&json!({
        "title": "scoped", "body": "login errors for users after the identity provider change",
        "project": "auth",
    }))
    .expect("doc");
    let out = search(&e, json!({ "query": "login errors", "mode": "semantic" }));
    assert_eq!(out["matched"], Value::Null, "{out}");
    assert_eq!(out["relaxed"], json!(false), "{out}");
    assert!(out["semantic"].is_object(), "{out}");
    assert!(!hits(&out).is_empty(), "{out}");
    assert!(
        hits(&out).iter().all(|h| h["via"] == json!("semantic")),
        "{out}"
    );
    let scoped = search(
        &e,
        json!({ "query": "login errors", "mode": "semantic", "project": "auth" }),
    );
    assert_eq!(hit_titles(&scoped), vec!["scoped".to_string()], "{scoped}");
    let annotations = search(
        &e,
        json!({ "query": "login errors", "mode": "semantic", "scope": "annotations" }),
    );
    assert_eq!(annotations["count"], json!(0), "{annotations}");
}

#[test]
fn min_similarity_and_mode_are_validated() {
    let e = meaning_store();
    for bad in [json!(-1), json!(2), json!("x"), json!(1.5)] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "login", "min_similarity": bad }),
        )
        .expect_err("out of range");
        assert_eq!(err.code, ErrorCode::BadRequest, "{bad}");
        assert!(err.message.contains("0 to 1"), "{}", err.message);
    }
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "login", "mode": "fuzzy" }),
    )
    .expect_err("unknown mode");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("hybrid, lexical, semantic"),
        "{}",
        err.message
    );
    // D33: a floor on a search that has no semantic side changes nothing.
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "login", "mode": "lexical", "min_similarity": 0.5 }),
    )
    .expect_err("a floor with no semantic side");
    assert_eq!(err.code, ErrorCode::BadRequest);

    // The bounds themselves are accepted, and a floor of 1 admits nothing
    // but an exact match.
    search(&e, json!({ "query": "login", "min_similarity": 0 }));
    let strict = search(
        &e,
        json!({ "query": "authentication problems", "min_similarity": 1 }),
    );
    assert!(
        hits(&strict).iter().all(|h| h["via"] != json!("semantic")),
        "{strict}"
    );
    assert_eq!(strict["semantic"]["min_similarity"], json!(1.0));
}

/// The contract `mode: lexical` owes: exactly D41/D69/D193's answer — the
/// same hits in bm25 order, the same total, `matched` and `relaxed` — read
/// against the FTS index directly rather than through the code under test.
#[test]
fn lexical_mode_reproduces_the_bm25_answer() {
    let e = meaning_store();
    let t = call(&e, "task.add", json!({ "title": "incident" })).expect("task");
    for body in [
        "login errors again after the rollout",
        "the SSO change broke the login page",
        "budget for the login work",
    ] {
        call(
            &e,
            "annotation.add",
            json!({ "ref": t["short_id"], "body": body }),
        )
        .expect("annotate");
    }
    let bm25 = |expr: &str| -> Vec<String> {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT id, s FROM (\
                 SELECT d.id AS id, bm25(docs_fts) AS s FROM docs_fts \
                 JOIN docs d ON d.rowid = docs_fts.rowid WHERE docs_fts MATCH ?1 \
                 UNION ALL SELECT a.id, bm25(annotations_fts) FROM annotations_fts \
                 JOIN annotations a ON a.rowid = annotations_fts.rowid \
                 WHERE annotations_fts MATCH ?1) ORDER BY s",
            )
            .unwrap();
        stmt.query_map([expr], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    for (query, expr, relaxed) in [
        ("login", "\"login\"", false),
        ("login errors", "\"login\" \"errors\"", false),
        ("login zeppelin", "\"login\" OR \"zeppelin\"", true),
    ] {
        let out = search(&e, json!({ "query": query, "mode": "lexical", "limit": 2 }));
        let want = bm25(expr);
        let got: Vec<String> = hits(&out)
            .iter()
            .map(|h| h["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, want[..want.len().min(2)].to_vec(), "{query}: {out}");
        assert_eq!(out["total"], json!(want.len()), "{query}");
        assert_eq!(out["matched"], json!(expr), "{query}");
        assert_eq!(out["relaxed"], json!(relaxed), "{query}");
        assert!(
            hits(&out).iter().all(|h| h["partial"] == json!(relaxed)),
            "a fallback page is partial throughout, an all-words page nowhere: {out}"
        );
        let any = if relaxed { json!(expr) } else { Value::Null };
        assert_eq!(out["matched_any"], any, "{query}");
        assert!(hits(&out).iter().all(|h| h["via"] == json!("lexical")));
        assert!(hits(&out).iter().all(|h| h["similarity"].is_null()));
    }
}

/// The meaning side runs only when the model knows at least half of the
/// query's content words whole: text it has no words for embeds to noise
/// that lands above the floor on anything.
#[test]
fn the_meaning_side_skips_a_query_the_model_does_not_know() {
    let e = meaning_store();
    for query in [
        "asdfghjkl qwertyuiop",
        "kubernetesoperatorreconciler",
        "onweersbui vanavond",
        "данных",
        "数据库迁移失败，需要回滚。",
        "寿司の作り方。",
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic"], Value::Null, "{query}: {out}");
        assert!(
            hits(&out).iter().all(|h| h["via"] != json!("semantic")),
            "{query}: {out}"
        );
        let skipped = &out["semantic_skipped"];
        assert!(skipped["reason"].is_string(), "{query}: {out}");
        assert!(
            skipped["known_words"].as_u64().unwrap() * 2
                < skipped["content_words"].as_u64().unwrap()
                || skipped["content_words"] == json!(0),
            "{query}: {out}"
        );
    }
    for query in ["sign-in failures", "when do we ship releases"] {
        let out = search(&e, json!({ "query": query }));
        assert!(out["semantic"].is_object(), "{query}: {out}");
        assert_eq!(out["semantic_skipped"], Value::Null, "{query}: {out}");
    }
    // An identifier says why too, and `mode: lexical` asked for no meaning.
    let id = search(&e, json!({ "query": "D41" }));
    assert!(id["semantic_skipped"]["reason"].is_string(), "{id}");
    let lexical = search(&e, json!({ "query": "login", "mode": "lexical" }));
    assert_eq!(lexical["semantic_skipped"], Value::Null, "{lexical}");
}

/// `-0.0` is a floor of zero, and says so.
#[test]
fn a_negative_zero_floor_is_zero() {
    let e = meaning_store();
    let out = search(
        &e,
        json!({ "query": "login errors", "min_similarity": -0.0 }),
    );
    assert_eq!(
        serde_json::to_string(&out["semantic"]["min_similarity"]).unwrap(),
        "0.0",
        "{out}"
    );
}

/// The caps are the hybrid fusion's alone: `mode: lexical` is D41 as it
/// was, every match rankable, so `limit` 3000 returns 3000.
#[test]
fn lexical_mode_has_no_cap() {
    let e = engine();
    for i in 0..3005 {
        e.memory_add(&json!({ "title": format!("l{i}"), "body": format!("ledger line {i}") }))
            .expect("doc");
    }
    let out = search(
        &e,
        json!({ "query": "ledger", "mode": "lexical", "limit": 3000 }),
    );
    assert_eq!(out["count"], json!(3000), "{}", out["total"]);
    assert_eq!(out["total"], json!(3005));
    assert_eq!(out["has_more"], json!(true));
}

/// An identifier beside a word the model knows: the identifiers are not
/// content words, so they do not count against the vocabulary gate.
#[test]
fn identifiers_do_not_count_against_the_vocabulary_gate() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "D196 D41 vector" }));
    assert!(out["semantic"].is_object(), "{out}");
}

/// `semantic_skipped` carries a stable `code` beside its reason, and says
/// truthfully when there was nothing to compare against.
#[test]
fn a_skipped_meaning_side_names_a_stable_code() {
    let e = meaning_store();
    for (query, code) in [
        ("onweersbui vanavond", "unknown_words"),
        ("D41", "no_content_word"),
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(
            out["semantic_skipped"]["code"],
            json!(code),
            "{query}: {out}"
        );
    }
    let empty = engine();
    let out = search(&empty, json!({ "query": "authentication problems" }));
    assert_eq!(
        out["semantic_skipped"]["code"],
        json!("no_vectors"),
        "{out}"
    );
}

/// #838 review: the gate's content words are `memory.search`'s own —
/// whitespace words of three letters or more — so `content_words` always
/// agrees with whether meaning was worth running, and `unknown_words` never
/// comes with zero content words.
#[test]
fn the_gate_counts_the_same_content_words_the_search_does() {
    let e = meaning_store();
    for (query, code, content) in [
        ("认证问题", "unknown_words", 1),
        ("인증", "no_content_word", 0),
    ] {
        let out = search(&e, json!({ "query": query }));
        let skipped = &out["semantic_skipped"];
        assert_eq!(skipped["code"], json!(code), "{query}: {out}");
        assert_eq!(skipped["content_words"], json!(content), "{query}: {out}");
    }
}

/// #838 review: a content word the tokenizer splits on punctuation is known
/// when every piece is — `rate-limiting` is two known words, not an unknown
/// one — while noise joined by a hyphen still skips.
#[test]
fn a_hyphenated_or_quoted_content_word_is_known_by_its_pieces() {
    let e = meaning_store();
    for query in [
        "rate-limiting",
        "error-handling",
        "don't retry",
        // Not `retry-logic cache-miss backoff`: the vocabulary has neither
        // `retry` nor `backoff` whole, so that query is one known word in
        // three and rightly skips.
        "rate-limiting cache-miss",
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic_skipped"], Value::Null, "{query}: {out}");
    }
    let out = search(&e, json!({ "query": "asdf-qwer" }));
    assert_eq!(
        out["semantic_skipped"]["code"],
        json!("unknown_words"),
        "{out}"
    );
}
