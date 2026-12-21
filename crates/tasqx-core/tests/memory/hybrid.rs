//! Hybrid search (D196): what the word lists and the meaning list each bring, and
//! how the fused page is ordered, marked with `via` and counted.

use crate::common::{call, engine};
use crate::support::{hit_titles, hits, meaning_store, search};
use serde_json::{json, Value};

/// The case D196 exists for: the note says "login errors", the agent asks
/// about "authentication problems", and bm25 has no word to hold on to.
#[test]
fn hybrid_finds_a_paraphrase_that_lexical_misses() {
    let e = meaning_store();
    let lexical = search(
        &e,
        json!({ "query": "authentication problems", "mode": "lexical" }),
    );
    assert_eq!(lexical["count"], json!(0), "{lexical}");
    assert_eq!(lexical["semantic"], Value::Null, "{lexical}");

    let hybrid = search(&e, json!({ "query": "authentication problems" }));
    let first = &hits(&hybrid)[0];
    assert_eq!(first["title"], json!("incident log"), "{hybrid}");
    assert_eq!(first["via"], json!("semantic"), "{first}");
    let sim = first["similarity"].as_f64().expect("similarity");
    assert!(sim >= 0.30, "{first}");
    assert!(
        first["snippet"]
            .as_str()
            .expect("snippet")
            .contains("login"),
        "a semantic hit's snippet is its best chunk: {first}"
    );
    assert!(
        hits(&hybrid).iter().all(|h| h["via"] == json!("semantic")),
        "no word matched, so every hit came from meaning: {hybrid}"
    );
    assert_eq!(
        hybrid["semantic"]["min_similarity"],
        json!(0.3),
        "the floor that applied is echoed: {hybrid}"
    );
    assert!(hybrid["semantic"]["model"].is_string(), "{hybrid}");
}

/// An identifier has no content word, so it is looked up by its characters
/// alone: the semantic side does not run and the exact hit ranks first.
#[test]
fn an_identifier_query_stays_lexical() {
    let e = meaning_store();
    let t = call(&e, "task.add", json!({ "title": "brief exclusions" })).expect("task");
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the brief for #607 excludes the task's own notes" }),
    )
    .expect("annotate");
    for query in ["D41", "#607"] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic"], Value::Null, "{query}: {out}");
        assert_eq!(out["count"], json!(1), "{query}: {out}");
        let hit = &hits(&out)[0];
        assert_eq!(hit["via"], json!("lexical"), "{hit}");
        assert_eq!(
            hit["similarity"],
            Value::Null,
            "no semantic side ran, so there is no similarity: {hit}"
        );
    }
}

/// A query about nothing in the store: meaning finds nothing above the
/// floor, and the any-word list finds nothing either.
#[test]
fn an_unrelated_query_finds_nothing_by_meaning() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "zeppelin hangar maintenance" }));
    assert!(out["semantic"].is_object(), "the semantic side ran: {out}");
    assert!(
        hits(&out).iter().all(|h| h["via"] == json!("lexical")),
        "no semantic hit on an unrelated query: {out}"
    );
    assert_eq!(out["count"], json!(0), "{out}");
    assert_eq!(
        out["matched_any"],
        json!("\"zeppelin\" OR \"hangar\" OR \"maintenance\""),
        "the any-word list ran: {out}"
    );
    assert_eq!(
        out["relaxed"],
        json!(true),
        "no entry held every word, and the any-word list ran: {out}"
    );
}

/// D196 (#838 tuning): in hybrid mode the any-word OR always runs, as a third
/// list, and a hit it alone found says `partial: true` — D193's promise that a
/// hit holding some of the words is never passed off as one holding them all.
/// `mode: lexical` keeps D193 as it was: the OR is a fallback.
#[test]
fn hybrid_runs_the_any_word_list_and_marks_what_it_alone_found() {
    let e = meaning_store();
    e.memory_add(&json!({ "title": "printer", "body": "paper jam problems in tray two" }))
        .expect("doc");

    let lexical = search(
        &e,
        json!({ "query": "authentication problems", "mode": "lexical" }),
    );
    assert_eq!(lexical["relaxed"], json!(true), "{lexical}");
    assert_eq!(
        lexical["matched"],
        json!("\"authentication\" OR \"problems\"")
    );
    assert_eq!(hit_titles(&lexical), vec!["printer".to_string()]);
    assert_eq!(hits(&lexical)[0]["partial"], json!(true), "{lexical}");

    let hybrid = search(&e, json!({ "query": "authentication problems" }));
    assert_eq!(
        hybrid["matched"],
        json!("\"authentication\" \"problems\""),
        "the all-words expression: {hybrid}"
    );
    assert_eq!(
        hybrid["matched_any"],
        json!("\"authentication\" OR \"problems\""),
        "the any-word expression beside it: {hybrid}"
    );
    let by_title = |t: &str| {
        hits(&hybrid)
            .iter()
            .find(|h| h["title"] == json!(t))
            .unwrap_or_else(|| panic!("{t} missing: {hybrid}"))
            .clone()
    };
    let printer = by_title("printer");
    assert_eq!(printer["partial"], json!(true), "{printer}");
    assert_ne!(printer["via"], json!("semantic"), "{printer}");
    let incident = by_title("incident log");
    assert_eq!(incident["via"], json!("semantic"), "{incident}");
    assert_eq!(incident["partial"], json!(false), "{incident}");
    assert_eq!(
        hybrid["relaxed"],
        json!(true),
        "a partial hit came back: {hybrid}"
    );
}

/// Review #838: meaning answering used to suppress the OR, and with it an
/// exact id the query carried beside words nothing held.
#[test]
fn an_exact_id_beside_unmatched_words_is_still_found() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "D41 vector index" }));
    let hit = hits(&out)
        .iter()
        .find(|h| h["title"] == json!("rulings"))
        .unwrap_or_else(|| panic!("the D41 ruling is gone: {out}"));
    assert_eq!(hit["partial"], json!(true), "{hit}");
    assert_eq!(out["relaxed"], json!(true), "{out}");
}

/// A hit that holds every word is not partial, and no partial hit on the
/// page means `relaxed: false` even though the any-word list ran.
#[test]
fn an_all_words_hit_is_not_partial() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "login errors" }));
    assert_eq!(
        out["matched_any"],
        json!("\"login\" OR \"errors\""),
        "{out}"
    );
    let first = &hits(&out)[0];
    assert_eq!(first["title"], json!("incident log"));
    assert_eq!(first["via"], json!("both"), "{first}");
    assert_eq!(first["partial"], json!(false), "{first}");
    assert_eq!(out["relaxed"], json!(false), "{out}");
    // One word has no any-word list to run.
    let one = search(&e, json!({ "query": "login" }));
    assert_eq!(one["matched_any"], Value::Null, "{one}");
}

/// Review of 3da3f52: `total` counts what every word and meaning matched;
/// entries holding only some of the words fill a page beyond them without
/// inflating `total`, and `relaxed` says whether any entry held every word
/// — neither moves with what the page happens to hold.
#[test]
fn partial_hits_fill_the_page_but_are_not_counted_while_every_word_matched() {
    let e = meaning_store();
    for i in 0..6 {
        e.memory_add(&json!({ "title": format!("noise {i}"), "body": format!("unrelated errors number {i}") }))
            .expect("doc");
    }
    // A floor nothing reaches keeps meaning out, so what is counted is
    // exactly what every word matched: the incident log.
    let out = search(
        &e,
        json!({ "query": "login errors", "limit": 50, "min_similarity": 0.95 }),
    );
    let partial = hits(&out)
        .iter()
        .filter(|h| h["partial"] == json!(true))
        .count();
    assert_eq!(partial, 6, "the any-word list filled the page: {out}");
    assert_eq!(out["count"], json!(7), "{out}");
    assert_eq!(out["total"], json!(1), "{out}");
    assert_eq!(out["has_more"], json!(false), "{out}");
    assert_eq!(
        out["relaxed"],
        json!(false),
        "an entry held every word: {out}"
    );

    // When neither every word nor meaning found anything, the any-word
    // matches are the answer, and they are counted (D193's fallback).
    let out = search(
        &e,
        json!({ "query": "errors zeppelin", "limit": 2, "min_similarity": 0.95 }),
    );
    assert_eq!(out["relaxed"], json!(true), "{out}");
    assert_eq!(out["total"], json!(7), "six noise docs and the log: {out}");
    assert_eq!(out["has_more"], json!(true), "{out}");
}

/// Review of 3da3f52: "every word" means every CONTENT word in hybrid mode.
/// A hit holding all of them is never partial for lacking a "the", and one
/// content word runs no any-word list.
#[test]
fn stopwords_never_make_a_hit_partial() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "the login errors" }));
    assert_eq!(out["matched"], json!("\"login\" \"errors\""), "{out}");
    let first = &hits(&out)[0];
    assert_eq!(first["title"], json!("incident log"), "{out}");
    assert_eq!(first["partial"], json!(false), "{first}");
    let one = search(&e, json!({ "query": "the login" }));
    assert_eq!(one["matched_any"], Value::Null, "{one}");
    // Mode lexical keeps the words as typed (D193 as it was).
    let lexical = search(
        &e,
        json!({ "query": "the login errors", "mode": "lexical" }),
    );
    assert_eq!(
        lexical["matched"],
        json!("\"the\" \"login\" \"errors\""),
        "{lexical}"
    );
}

/// Review of 3da3f52: the any-word list is capped at a fixed depth by bm25,
/// so it neither scans a whole store nor moves with `limit`.
#[test]
fn the_any_word_list_is_capped() {
    let e = engine();
    for i in 0..210 {
        e.memory_add(&json!({ "title": format!("z{i}"), "body": format!("zebra sighting {i}") }))
            .expect("doc");
    }
    // No entry holds both words, and a floor nothing reaches keeps meaning
    // out: the any-word list alone reaches the page, at exactly its cap.
    let out = search(
        &e,
        json!({ "query": "zebra quagga", "limit": 500, "min_similarity": 1 }),
    );
    assert_eq!(out["count"], json!(200), "{}", out["total"]);
    assert_eq!(out["total"], json!(210), "every match is counted");
    assert!(hits(&out).iter().all(|h| h["partial"] == json!(true)));
}

/// Review #838: `via`, `partial` and `score` are read from every match, not
/// from the rows a page's depth fetched, so they do not move with `limit`.
#[test]
fn via_and_score_do_not_depend_on_limit() {
    let e = engine();
    for i in 0..70 {
        e.memory_add(&json!({
            "title": format!("ledger note {i}"),
            "body": format!("the ledger reconciliation for account {i} {}", "and more words ".repeat(i % 7)),
        }))
        .expect("doc");
    }
    let small = search(&e, json!({ "query": "ledger accounts", "limit": 5 }));
    let large = search(&e, json!({ "query": "ledger accounts", "limit": 100 }));
    for h in hits(&small) {
        let same = hits(&large)
            .iter()
            .find(|l| l["id"] == h["id"])
            .unwrap_or_else(|| panic!("{h} is not on the larger page"));
        for key in ["via", "partial", "score", "similarity"] {
            assert_eq!(h[key], same[key], "{key} moved with limit: {h} vs {same}");
        }
    }
    assert_eq!(
        &hits(&large)[..5],
        &hits(&small)[..],
        "the pages agree on order"
    );
}

/// `total` is the union of both sides' matches, so `has_more` keeps #132's
/// meaning at every limit, below and above the fusion depth of 50.
#[test]
fn total_and_has_more_count_the_union() {
    let e = engine();
    for i in 0..60 {
        e.memory_add(&json!({
            "title": format!("ledger note {i}"),
            "body": format!("the ledger reconciliation for account {i}"),
        }))
        .expect("doc");
    }
    for (limit, count, more) in [(5, 5, true), (55, 55, true), (70, 60, false)] {
        let out = search(&e, json!({ "query": "ledger", "limit": limit }));
        assert_eq!(out["total"], json!(60), "limit {limit}: {out}");
        assert_eq!(out["count"], json!(count), "limit {limit}");
        assert_eq!(out["has_more"], json!(more), "limit {limit}");
    }
}

/// D154's contract survives: `rank` is a number, lower is better, and the
/// hits are in ascending `rank` order — the negated fused `score`.
#[test]
fn rank_ascending_is_the_result_order() {
    let e = meaning_store();
    e.memory_add(&json!({ "title": "sso", "body": "the SSO login flow and its errors" }))
        .expect("doc");
    let out = search(&e, json!({ "query": "login errors" }));
    let hs = hits(&out);
    assert!(hs.len() >= 2, "{out}");
    let ranks: Vec<f64> = hs.iter().map(|h| h["rank"].as_f64().unwrap()).collect();
    let mut sorted = ranks.clone();
    sorted.sort_by(f64::total_cmp);
    assert_eq!(ranks, sorted, "{out}");
    for h in hs {
        assert_eq!(
            h["rank"].as_f64().unwrap(),
            -h["score"].as_f64().unwrap(),
            "{h}"
        );
    }
    assert!(
        hs.iter().any(|h| h["via"] == json!("both")),
        "an entry both sides found says so: {out}"
    );
}

/// A lexical-only hit still says how close it is in meaning when it has a
/// vector and the semantic side ran; a semantic-only hit carries every
/// field a lexical one does.
#[test]
fn every_hit_says_why_it_is_there() {
    let e = meaning_store();
    call(&e, "project.create", json!({ "name": "ops" })).expect("project");
    e.memory_add(&json!({
        "title": "sign-on runbook",
        "body": "login errors: what to do when users cannot sign in",
        "project": "ops",
        "standing": true,
    }))
    .expect("doc");
    let out = search(&e, json!({ "query": "authentication problems" }));
    for h in hits(&out) {
        for key in [
            "via",
            "similarity",
            "score",
            "rank",
            "standing",
            "project",
            "stale",
        ] {
            assert!(h.get(key).is_some(), "{key} missing on {h}");
        }
    }
    let runbook = hits(&out)
        .iter()
        .find(|h| h["title"] == json!("sign-on runbook"))
        .expect("the runbook, by meaning");
    assert_eq!(runbook["via"], json!("semantic"), "{runbook}");
    assert_eq!(runbook["standing"], json!(true));
    assert_eq!(runbook["project"], json!("ops"));
    assert_eq!(runbook["stale"], Value::Null);
    assert_eq!(runbook["source"], Value::Null);

    // A floor nothing reaches: the words find the kitchen doc alone, and
    // it still says how close it is in meaning, below the floor.
    let out = search(
        &e,
        json!({ "query": "coffee machine", "min_similarity": 1 }),
    );
    let kitchen = &hits(&out)[0];
    assert_eq!(kitchen["via"], json!("lexical"), "{out}");
    let sim = kitchen["similarity"]
        .as_f64()
        .expect("a vector, and the side ran");
    assert!(sim < 1.0, "{kitchen}");
}

/// Equal bm25 scores fall to `(kind, id)`, so two identical notes keep their
/// order through an export and import that renumbers their rowids.
#[test]
fn equal_scores_break_ties_by_kind_then_id() {
    let e = engine();
    // Rowids ascending, ids descending: the order an import can leave.
    for id in [
        "0199aaaa-0000-7000-8000-000000000004",
        "0199aaaa-0000-7000-8000-000000000003",
        "0199aaaa-0000-7000-8000-000000000002",
        "0199aaaa-0000-7000-8000-000000000001",
    ] {
        e.conn()
            .execute(
                "INSERT INTO docs (id, title, body, search_body, created, modified) \
                 VALUES (?1, 'twin', 'identical ledger text', 'identical ledger text', 't', 't')",
                [id],
            )
            .expect("doc");
    }
    for mode in ["lexical", "hybrid"] {
        let out = search(&e, json!({ "query": "ledger", "mode": mode }));
        let ids: Vec<&str> = hits(&out)
            .iter()
            .map(|h| h["id"].as_str().unwrap())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "{mode}: {out}");
    }
}

/// `via` is read from every match, not from the capped lists the fusion
/// ranks: an entry past the all-words cap that meaning found is still
/// `both`, and so is one past the semantic cap that the words found.
#[test]
fn via_reads_every_match_past_either_cap() {
    let e = engine();
    for i in 0..1100 {
        e.memory_add(&json!({ "title": format!("l{i}"), "body": format!("ledger line {i}") }))
            .expect("doc");
    }
    let out = search(&e, json!({ "query": "ledger", "limit": 2000 }));
    assert!(out["count"].as_u64().unwrap() > 1000, "{}", out["count"]);
    for h in hits(&out) {
        assert_ne!(
            h["via"],
            json!("semantic"),
            "every entry holds the word: {h}"
        );
        if h["similarity"].as_f64().is_some_and(|s| s >= 0.3) {
            assert_eq!(h["via"], json!("both"), "meaning found it too: {h}");
        }
    }
}
