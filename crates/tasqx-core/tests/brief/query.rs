//! The memory query a brief derives from the task's own words.

use crate::common::{add_with as add, call, engine};
use crate::{brief, hit_titles};
use serde_json::json;

#[test]
fn a_task_word_that_matches_one_document_finds_it() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({
            "title": "Idempotency keys on payments",
            "body": "Every payment write carries an idempotency key; retries must not double-charge.",
            "source": "docs/adr/014.md"
        }),
    )
    .expect("doc");
    // Five words, only one of which the document contains. Handed to
    // `memory.search` as a plain query this is five ANDed phrases and comes
    // back empty — which is the failure D136 exists to remove, and it is
    // silent: an empty result is byte-identical to a store with nothing in it.
    let t = add(&e, "Audit the payments retry path", json!({}));

    let out = brief(&e, t);
    assert_eq!(
        out["memory"]["count"], 1,
        "one shared word is a hit: {}",
        out["memory"]
    );
    assert_eq!(hit_titles(&out), ["Idempotency keys on payments"]);
}

#[test]
fn the_expression_that_ran_is_named() {
    let e = engine();
    let t = add(&e, "Audit the payments retry path", json!({}));
    let out = brief(&e, t);
    let matched = out["memory"]["matched"]
        .as_str()
        .expect("the derived expression is reported, never left to be guessed");
    assert!(
        matched.contains("payments"),
        "the task's own words are in it: {matched}"
    );
    assert!(
        matched.contains(" OR "),
        "a derived query is a disjunction — ANDing a title's words answers \
         `count: 0` on a store that holds the document: {matched}"
    );
}

/// D193's any-word fallback belongs to a plain `memory.search`. The brief's
/// derived expression is already a disjunction run raw, so there is nothing
/// to relax and no `relaxed` to report: the brief's own shape is unchanged,
/// on a hit and on a miss alike.
#[test]
fn the_derived_search_never_reports_relaxed() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Idempotency keys on payments", "body": "retries must not double-charge" }),
    )
    .expect("doc");
    for title in ["Audit the payments retry path", "Paint the zeppelin hangar"] {
        let t = add(&e, title, json!({}));
        let out = brief(&e, t);
        assert!(
            out["memory"].get("relaxed").is_none(),
            "the brief grew a `relaxed` it has no fallback to explain: {}",
            out["memory"]
        );
    }
}

#[test]
fn tags_and_the_project_join_the_title_in_the_query() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "checkout" })).expect("project");
    call(
        &e,
        "memory.add",
        json!({
            "title": "Webhook replay",
            "body": "Stripe replays webhooks; the handler must be idempotent.",
            "project": "checkout"
        }),
    )
    .expect("doc");
    // The title shares nothing with the document. The tag does.
    let t = add(
        &e,
        "Fix the thing",
        json!({ "project": "checkout", "tags": ["webhook"] }),
    );

    let out = brief(&e, t);
    assert_eq!(
        out["memory"]["count"], 1,
        "a tag is part of what the task is about: {}",
        out["memory"]
    );
}

#[test]
fn a_title_with_nothing_searchable_in_it_answers_empty_rather_than_failing() {
    let e = engine();
    // Function words only, no tags, no project: there is no query to derive.
    // An empty FTS expression is a syntax error, so this must be recognised
    // before the search rather than reported as one.
    let t = add(&e, "the of and to", json!({}));
    let out = brief(&e, t);
    assert_eq!(out["memory"]["count"], 0);
    assert!(
        out["memory"]["matched"].is_null(),
        "no expression ran, and saying so is not the same as saying none matched"
    );
    // The reservation fields are on THIS answer too (D147). A field that is
    // present on one branch and absent on another is a field every reader has
    // to test for, and the early return is the branch a reader reaches least
    // often and debugs hardest.
    for key in ["reserved_docs", "docs_total", "annotations_total"] {
        assert_eq!(
            out["memory"][key].as_i64(),
            Some(0),
            "`{key}` is an integer zero here, not absent: {}",
            out["memory"]
        );
    }
}

#[test]
fn a_quote_in_a_title_does_not_break_the_derived_expression() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Quoting", "body": "the scanner has one quoting rule" }),
    )
    .expect("doc");
    let t = add(&e, r#"Fix the "quoting" rule"#, json!({}));
    // Built by tasqx, so it is well-formed by construction — but the words are
    // the caller's and a bare `"` would end a phrase early and leave the
    // expression unparseable.
    let out = brief(&e, t);
    assert_eq!(out["memory"]["count"], 1, "{}", out["memory"]);
}

/// D196: the brief adds a meaning query from the task's title, tags and
/// project to its lexical expression, and the task's own notes are kept off
/// the semantic list as they are off the lexical one (#607) — before the
/// limit and the half-for-docs split, so the counters still add up.
#[test]
fn the_brief_finds_by_meaning_and_still_excludes_the_tasks_own_notes() {
    let e = engine();
    let sibling = add(&e, "the earlier incident", json!({}));
    call(
        &e,
        "annotation.add",
        json!({ "ref": sibling, "body": "sign-in breaks for users when the SSO certificate rotates" }),
    )
    .expect("sibling's note");
    call(
        &e,
        "memory.add",
        json!({ "title": "identity provider", "body": "sign-in breaks when the SSO certificate rotates" }),
    )
    .expect("doc");
    let t = add(&e, "authentication problems", json!({}));
    call(
        &e,
        "annotation.add",
        json!({ "ref": t, "body": "sign-in breaks after the SSO change, again" }),
    )
    .expect("own note");

    let out = brief(&e, t);
    let m = &out["memory"];
    let hits = m["hits"].as_array().expect("hits");
    let sources: Vec<&str> = hits
        .iter()
        .map(|h| h["source"].as_str().unwrap_or_default())
        .collect();
    assert!(
        sources.contains(&format!("task:#{sibling}").as_str()),
        "a sibling's note found by meaning: {m}"
    );
    assert!(
        !sources.contains(&format!("task:#{t}").as_str()),
        "the task's own note is not knowledge found for it: {m}"
    );
    assert!(
        hits.iter().all(|h| h["via"] == json!("semantic")),
        "the title shares no word with any entry: {m}"
    );
    assert!(
        hits.iter().all(|h| h["similarity"].as_f64() >= Some(0.3)),
        "{m}"
    );
    assert_eq!(
        hit_titles(&out)[0],
        "identity provider",
        "docs first (D147): {m}"
    );
    assert_eq!(m["docs_total"], json!(1), "{m}");
    assert_eq!(
        m["annotations_total"],
        json!(1),
        "own note not counted: {m}"
    );
    assert_eq!(m["total"], json!(2), "{m}");
    assert_eq!(
        m["matched"],
        json!("\"authentication\" OR \"problems\""),
        "the lexical expression is still the derived OR: {m}"
    );
    // Review #838: the brief says what its meaning side ran, with what.
    assert_eq!(
        m["semantic"]["query"],
        json!("authentication problems"),
        "{m}"
    );
    assert_eq!(m["semantic"]["min_similarity"], json!(0.3), "{m}");
    assert!(m["semantic"]["model"].is_string(), "{m}");
}
