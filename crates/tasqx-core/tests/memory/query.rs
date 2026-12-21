//! How `memory.search` reads its query: words are phrases and are stemmed, `raw`
//! passes FTS5 syntax through, and the answer names the expression that ran.

use crate::common::{call, engine};
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

/// The verified FTS5 sharp edge: `-` and `.` are operators in its query
/// grammar, so a raw `server-side` is a SYNTAX ERROR against the index. The
/// default path phrase-escapes, so ordinary text just works.
#[test]
fn hyphenated_and_dotted_queries_are_phrases_not_syntax_errors() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Pricing", "body": "Prices are recomputed server-side, per ADR-012." }),
    )
    .unwrap();

    for query in ["server-side", "ADR-012.", "recomputed server-side"] {
        let found = call(&e, "memory.search", json!({ "query": query }))
            .unwrap_or_else(|e| panic!("query {query:?} must not be a syntax error: {e:?}"));
        assert_eq!(found["count"], 1, "query {query:?} should hit");
    }
}

#[test]
fn raw_mode_passes_operators_through_and_refuses_bad_syntax_cleanly() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Deploys", "body": "deploys go through the blue-green pipeline" }),
    )
    .unwrap();

    // Prefix search is an FTS5 operator: only reachable via raw mode.
    let found = call(
        &e,
        "memory.search",
        json!({ "query": "pipel*", "raw": true }),
    )
    .expect("valid raw syntax works");
    assert_eq!(found["count"], 1);

    // Broken raw syntax is the caller's error: bad_request, never a panic and
    // never an ok-empty answer.
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "AND (", "raw": true }),
    )
    .expect_err("broken raw syntax must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// #228.5: `--raw`'s own help advertises "columns" as part of the grammar it
/// hands the caller, but a `col:query` naming one this scope does not have
/// used to answer with sqlite's bare `no such column: title` — the raw
/// storage-engine text, never a `tasqx` message elsewhere refuses without
/// naming the valid set (`unknown scope`, `unknown setting "bogus.key"`, …).
#[test]
fn a_raw_query_against_an_unknown_column_names_the_real_ones() {
    let e = engine();
    // `annotations_fts` has no `title` column (only `docs_fts` does) — the
    // scope-`all` union hits that arm and it is FTS5, not this engine, that
    // refuses, so the annotations arm needs a row for FTS5 to reach it.
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "release notes" }),
    )
    .unwrap();

    let err = call(
        &e,
        "memory.search",
        json!({ "query": "title:release", "raw": true }),
    )
    .expect_err("`title` is not a column on the annotations_fts table");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("title") && err.message.contains("body"),
        "the refusal must name the columns that DO exist, not just refuse: {}",
        err.message
    );
}

/// Review finding: `limit as i64` wrapped a u64 above i64::MAX negative, and
/// SQLite treats a negative LIMIT as unlimited — the opposite of what the
/// caller bounded.
#[test]
fn a_limit_beyond_i64_is_refused_not_unlimited() {
    let e = engine();
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "x", "limit": u64::MAX }),
    )
    .expect_err("an unrepresentable limit is a caller error");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// `memory.search` echoes the FTS5 expression it actually ran.
///
/// Every word of a plain query becomes a required quoted phrase, so a question
/// asked the way an agent would ask it is thirteen AND terms and comes back
/// `count: 0` — byte-identical to the answer for a subject nobody wrote down.
/// The echo is what tells those two apart.
#[test]
fn search_echoes_the_expression_that_produced_the_result() {
    let e = Engine::open_in_memory().expect("open");
    e.memory_add(&json!({
        "title": "the daemon transport",
        "body": "the dashboard talks to the tasqx daemon over the local socket / named pipe",
    }))
    .expect("doc");

    let hit = e
        .memory_search(&json!({ "query": "named pipe", "mode": "lexical" }))
        .expect("search");
    assert_eq!(hit["count"], json!(1));
    assert_eq!(hit["matched"], json!("\"named\" \"pipe\""));
    assert_eq!(hit["relaxed"], json!(false));

    // The same store, the same subject, asked as a sentence. Before D193 this
    // was the zero the echo explained; now no entry holds every word, so the
    // any-word fallback answers it, and the echo is the OR it ran.
    let relaxed = e
        .memory_search(
            &json!({ "query": "why did we choose a named pipe instead of TCP", "mode": "lexical" }),
        )
        .expect("search");
    assert_eq!(relaxed["count"], json!(1));
    assert_eq!(relaxed["relaxed"], json!(true));
    let matched = relaxed["matched"].as_str().expect("the expression");
    assert!(
        matched.contains("\"why\" OR ") && matched.contains(" OR \"TCP\""),
        "the echo is the any-word expression that produced the hit: {matched}"
    );

    // A single word has nothing to relax, so its miss is still the AND echo.
    let miss = e
        .memory_search(&json!({ "query": "zeppelin", "mode": "lexical" }))
        .expect("search");
    assert_eq!(miss["count"], json!(0));
    assert_eq!(miss["matched"], json!("\"zeppelin\""));
    assert_eq!(miss["relaxed"], json!(false));

    // In raw mode the caller owns the syntax, so the echo is their expression.
    let raw = e
        .memory_search(&json!({ "query": "named OR nothingmatchesthis", "raw": true }))
        .expect("search");
    assert_eq!(raw["matched"], json!("named OR nothingmatchesthis"));
}

// ---- #128: stemming --------------------------------------------------------

/// The porter tokenizer stems each term before matching, so "reviewing" finds
/// a doc that only ever says "review" — the exact miss the review finding
/// reported (default AND-of-literal-tokens had zero tolerance for a single
/// absent inflection).
#[test]
fn a_stemmed_query_matches_an_unrelated_inflection_of_the_same_word() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "PR checklist", "body": "review the diff before merging" }),
    )
    .expect("add");

    let hits = call(&e, "memory.search", json!({ "query": "reviewing" })).expect("search");
    assert_eq!(
        hits["count"], 1,
        "the porter tokenizer should stem \"reviewing\" to match \"review\": {hits}"
    );

    // And the reverse direction, so the guard is not a coincidence of one
    // particular pair of inflections.
    let hits2 = call(&e, "memory.search", json!({ "query": "reviewed" })).expect("search");
    assert_eq!(
        hits2["count"], 1,
        "\"reviewed\" should stem-match too: {hits2}"
    );
}

/// The unknown-column refusal names the columns of the scope searched, not the
/// generic all-scope sentence.
#[test]
fn a_raw_query_against_an_unknown_column_names_the_scopes_own_columns() {
    let e = engine();
    call(&e, "memory.add", json!({ "title": "A", "body": "release" })).unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "release" }),
    )
    .unwrap();
    for (scope, cols) in [("docs", "title, body)"), ("annotations", "body)")] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "nope:release", "raw": true, "scope": scope }),
        )
        .expect_err("no such column");
        assert!(
            err.message.contains(&format!("scope {scope:?}: {cols}")),
            "{scope}: {}",
            err.message
        );
    }
}
