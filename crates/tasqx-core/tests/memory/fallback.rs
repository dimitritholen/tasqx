//! D193: a plain query that no entry matches with every word falls back to any
//! word.

use crate::common::{call, engine};
use crate::support::hit_titles;
use serde_json::json;

/// The field report: an agent asked `SDK 3.0 release` and got 0 hits, because
/// the store held a doc saying "SDK release" and an annotation saying "3.0
/// release" and neither holds all three words. It did not retry. The AND
/// still runs first; when it finds nothing, the same phrase terms joined with
/// OR answer instead, and the result says so.
#[test]
fn a_plain_query_with_no_all_words_hit_falls_back_to_any_word() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Version bump" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the 3.0 release waits on the migration" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0 release", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 2, "{out}");
    assert_eq!(out["total"], 2, "{out}");
    assert_eq!(hit_titles(&out), ["Version bump", "sdk notes"]);
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(
        out["matched"], "\"SDK\" OR \"3.0\" OR \"release\"",
        "`matched` is the expression that produced the hits"
    );
}

/// An all-words hit is the answer, even where OR would find more.
#[test]
fn an_all_words_hit_never_falls_back() {
    let e = engine();
    for (title, body) in [
        ("both", "the SDK release is cut from the tag"),
        ("one", "the release train leaves on Monday"),
    ] {
        call(&e, "memory.add", json!({ "title": title, "body": body })).unwrap();
    }
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK release", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(hit_titles(&out), ["both"], "{out}");
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "\"SDK\" \"release\"");
}

/// `raw` hands the caller the grammar, so tasqx never rewrites it.
#[test]
fn a_raw_query_never_falls_back() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK AND canary", "raw": true }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "SDK AND canary");
}

/// One word has no weaker form: its miss is a miss.
#[test]
fn a_single_word_miss_does_not_fall_back() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0);
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "\"canary\"");
}

/// When no entry holds even one of the words, the answer names the widest
/// expression that ran — the OR — so the caller sees that dropping words
/// cannot help, rather than being told every word was required.
#[test]
fn a_miss_on_every_word_reports_the_any_word_expression() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "zeppelin canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0);
    assert_eq!(out["total"], 0);
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\" OR \"canary\"");
}

/// Review of D193: a filler word in the query is in nearly every entry, so
/// an OR that kept it answered a miss with noise and lost D69's "nothing is
/// stored about this". The fallback drops the stopwords the brief's derived
/// query drops, and on a store with nothing on the subject still finds nothing.
#[test]
fn the_fallback_drops_filler_words_so_a_miss_stays_a_miss() {
    let e = engine();
    for (title, body) in [
        ("deploy", "the deploy runs on the main branch"),
        ("review", "the reviewer signs off on the diff"),
    ] {
        call(&e, "memory.add", json!({ "title": title, "body": body })).unwrap();
    }
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "the zeppelin hangar", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "filler words became noise: {out}");
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\" OR \"hangar\"");

    // One content word left is still a different search from the AND that
    // also required "the", so it runs, and `matched` is exactly that.
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "the zeppelin", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\"");
}

/// Nothing to relax: a word repeated (in any case), or nothing but filler,
/// leaves no any-word search that differs from the AND that ran.
#[test]
fn no_fallback_when_the_any_word_terms_are_the_and_terms_or_none() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "deploy", "body": "the deploy runs on the main branch" }),
    )
    .unwrap();
    for (query, matched) in [
        ("release Release", "\"release\" \"Release\""),
        ("of the with", "\"of\" \"the\" \"with\""),
    ] {
        let out = call(
            &e,
            "memory.search",
            json!({ "query": query, "mode": "lexical" }),
        )
        .unwrap();
        assert_eq!(out["relaxed"], false, "{query}: {out}");
        assert_eq!(out["matched"], matched, "{query}");
        assert_eq!(out["count"], 0, "{query}: {out}");
    }
}

/// Words FTS5 folds together are one term in the OR, not two.
#[test]
fn the_fallback_dedupes_words_case_insensitively() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "the SDK release is cut from the tag" }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK sdk canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"SDK\" OR \"canary\"");
    assert_eq!(hit_titles(&out), ["sdk notes"]);
}

/// The fallback widens the words, never the scope: a project scope and a
/// `scope` both hold, and hits outside them stay out.
#[test]
fn the_fallback_keeps_the_scope_it_was_asked_for() {
    let e = engine();
    for (title, project) in [("alpha sdk", Some("alpha")), ("beta sdk", Some("beta"))] {
        let mut params = json!({ "title": title, "body": "the SDK is versioned" });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        call(&e, "memory.add", params).unwrap();
    }
    call(
        &e,
        "memory.add",
        json!({ "title": "global release", "body": "every release is tagged" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Carrier" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "SDK release notes pending" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0", "project": "alpha", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(hit_titles(&out), ["alpha sdk"], "{out}");

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0", "scope": "docs", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(hit_titles(&out), ["alpha sdk", "beta sdk"], "{out}");
}
