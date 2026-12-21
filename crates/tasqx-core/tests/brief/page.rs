//! The page of memory hits: its size, the half that is reserved for docs (D147), and
//! the staleness a doc hit carries.

use crate::common::{add_with as add, call, engine};
use crate::{brief, hit_titles};
use serde_json::json;

#[test]
fn annotations_are_searched_beside_documents() {
    let e = engine();
    let past = add(&e, "the earlier task", json!({}));
    call(
        &e,
        "annotation.add",
        json!({ "ref": past, "body": "the migration needs the backfill run before the ALTER" }),
    )
    .expect("note");
    let t = add(&e, "Write the migration", json!({}));

    let out = brief(&e, t);
    let kinds: Vec<&str> = out["memory"]["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"annotation"),
        "completing tasks well is half the index (D41): {}",
        out["memory"]
    );
}

/// D154: an omitted `memory_limit` is FIVE hits, not `memory.search`'s ten.
///
/// The number lives in the engine, so the CLI's `tasqx brief` and the MCP tool
/// answer the same page — and it is smaller than a search's because this query
/// was derived from the task's own words rather than asked by anybody. An
/// explicit limit is untouched by the change, which is what the test below
/// this one pins.
#[test]
fn the_default_memory_page_is_five_hits() {
    let e = engine();
    for n in 0..8 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("retries {n}"), "body": "retries are bounded and logged" }),
        )
        .expect("doc");
    }
    let t = add(&e, "Bound the retries", json!({}));

    let m = &brief(&e, t)["memory"];
    assert_eq!(m["count"], 5, "the default page: {m}");
    assert_eq!(m["hits"].as_array().expect("hits").len(), 5);
    assert_eq!(m["total"], 8, "and it says what it withheld: {m}");
    assert_eq!(m["has_more"], true);
}

#[test]
fn memory_limit_bounds_the_hits() {
    let e = engine();
    for n in 0..5 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("retries {n}"), "body": "retries are bounded and logged" }),
        )
        .expect("doc");
    }
    let t = add(&e, "Bound the retries", json!({}));

    let out = call(&e, "task.brief", json!({ "ref": t, "memory_limit": 2 })).expect("brief");
    assert_eq!(out["memory"]["count"], 2);
    assert_eq!(
        out["memory"]["total"], 5,
        "how much it withheld is reported"
    );
    assert_eq!(out["memory"]["has_more"], true);
}

/// The case the reservation exists for: a ruling written once, in its own
/// words, against a project's worth of sibling notes written in the task's.
///
/// bm25 alone answers this wrong and answers it silently. The derived query is
/// the task's own title words, tags and project leaf; every sibling task in one
/// project shares exactly that vocabulary, and their annotations are many and
/// long, so the page fills with them and the one document that RULED on the
/// subject never reaches the reader. A store whose rulings cannot be retrieved
/// is a store that is write-only.
#[test]
fn a_ruling_survives_a_hundred_sibling_notes_that_share_the_tasks_words() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "tasqx" })).expect("project");
    // Written once, and only two of its words are the task's.
    call(
        &e,
        "memory.add",
        json!({
            "title": "Retry audit ruling",
            "body": "every retry is bounded",
            "project": "tasqx",
            "source": "DESIGN.md"
        }),
    )
    .expect("the ruling");
    // Twenty siblings, five notes each: a hundred annotations repeating the
    // task's vocabulary, which is what an ordinary project looks like after a
    // month of work.
    for i in 0..20 {
        let sibling = add(
            &e,
            &format!("audit the retry path tests {i}"),
            json!({ "project": "tasqx" }),
        );
        for j in 0..5 {
            call(
                &e,
                "annotation.add",
                json!({
                    "ref": sibling,
                    "body": format!(
                        "audit {j}: the retry path tests audit the retry path again, \
                         retry path audit, tests audit retry path"
                    )
                }),
            )
            .expect("sibling note");
        }
    }
    let t = add(
        &e,
        "Audit the retry path tests",
        json!({ "project": "tasqx" }),
    );

    let out = brief(&e, t);
    let m = &out["memory"];
    assert!(
        hit_titles(&out).contains(&"Retry audit ruling".to_string()),
        "the ruling is on the page, not buried under its siblings' notes: {m}"
    );
    let kinds: Vec<&str> = m["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .filter_map(|h| h["kind"].as_str())
        .collect();
    assert_eq!(kinds[0], "doc", "docs are listed first: {m}");
    assert_eq!(
        m["reserved_docs"], 3,
        "half of the default limit, rounded up (D154 moved it to five): {m}"
    );
    assert_eq!(m["docs_total"], 1);
    assert!(
        m["annotations_total"].as_i64().expect("annotations_total") >= 100,
        "the notes really are the crowd this test claims: {m}"
    );
    assert_eq!(m["count"], 5);
    assert_eq!(m["has_more"], true);
    assert_eq!(
        m["total"].as_i64().expect("total"),
        m["docs_total"].as_i64().expect("docs_total")
            + m["annotations_total"].as_i64().expect("annotations_total"),
        "one total over both kinds, so `has_more` means what it says: {m}"
    );
}

/// The order and the fill: docs take the front of the page in their own bm25
/// order, and annotations take what is left — including the doc slots no doc
/// claimed.
#[test]
fn docs_come_first_and_annotations_fill_what_docs_leave() {
    let e = engine();
    for n in 0..2 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("retry ruling {n}"), "body": "retries are bounded and logged" }),
        )
        .expect("doc");
    }
    for n in 0..20 {
        let sibling = add(&e, &format!("earlier retry work {n}"), json!({}));
        call(
            &e,
            "annotation.add",
            json!({ "ref": sibling, "body": "the retries were bounded here too" }),
        )
        .expect("note");
    }
    let t = add(&e, "Bound the retries", json!({}));

    let m = &brief(&e, t)["memory"];
    let kinds: Vec<&str> = m["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .filter_map(|h| h["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        ["doc", "doc"]
            .into_iter()
            .chain(std::iter::repeat_n("annotation", 3))
            .collect::<Vec<_>>(),
        "two docs first, then annotations for the rest of the page — including the \
         third doc slot no doc claimed: {m}"
    );
    assert_eq!(m["reserved_docs"], 3, "reserved, not spent: {m}");
    assert_eq!(m["docs_total"], 2);
    assert_eq!(m["annotations_total"], 20);
}

/// The mirror: a reservation that HELD five slots for docs when eight docs
/// matched would be a cap, not a reservation. Either kind takes the other's
/// unused slots.
#[test]
fn annotations_take_the_doc_slots_docs_do_not_use() {
    let e = engine();
    for n in 0..8 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("retry ruling {n}"), "body": "retries are bounded and logged" }),
        )
        .expect("doc");
    }
    for n in 0..2 {
        let sibling = add(&e, &format!("earlier retry work {n}"), json!({}));
        call(
            &e,
            "annotation.add",
            json!({ "ref": sibling, "body": "the retries were bounded here too" }),
        )
        .expect("note");
    }
    let t = add(&e, "Bound the retries", json!({}));

    let out = call(&e, "task.brief", json!({ "ref": t, "memory_limit": 10 })).expect("brief");
    let m = &out["memory"];
    let kinds: Vec<&str> = m["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .filter_map(|h| h["kind"].as_str())
        .collect();
    assert_eq!(kinds.iter().filter(|k| **k == "doc").count(), 8, "{m}");
    assert_eq!(
        kinds.iter().filter(|k| **k == "annotation").count(),
        2,
        "{m}"
    );
    assert_eq!(m["count"], 10);
    assert_eq!(m["reserved_docs"], 5);
}

/// `memory_limit: 0` is the floor D66's bisection actually reaches, so it is
/// arithmetic on `0` in two places and must answer rather than panic.
#[test]
fn memory_limit_zero_answers_no_hits_and_no_panic() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "retry ruling", "body": "retries are bounded and logged" }),
    )
    .expect("doc");
    let sibling = add(&e, "earlier retry work", json!({}));
    call(
        &e,
        "annotation.add",
        json!({ "ref": sibling, "body": "the retries were bounded here too" }),
    )
    .expect("note");
    let t = add(&e, "Bound the retries", json!({}));

    let out = call(&e, "task.brief", json!({ "ref": t, "memory_limit": 0 })).expect("brief");
    let m = &out["memory"];
    assert_eq!(m["count"], 0);
    assert_eq!(m["hits"].as_array().expect("hits").len(), 0);
    assert_eq!(m["reserved_docs"], 0, "half of nothing is nothing: {m}");
    assert_eq!(m["docs_total"], 1);
    assert_eq!(m["annotations_total"], 1);
    assert_eq!(m["total"], 2);
    assert_eq!(
        m["has_more"], true,
        "a page of zero over a store of two withheld both: {m}"
    );
}

/// #790/D180: a derived doc hit carries `stale` the same way `memory.search`'s
/// own hits do, because `derived_memory` runs through `memory_search_excluding`
/// — the one place that computes it. Imported from a real file so an edit on
/// disk, with no `memory.refresh` run, is what flips the flag.
#[test]
fn a_derived_doc_hit_carries_stale_after_an_on_disk_edit() {
    let e = engine();
    let dir = std::env::temp_dir().join(format!("tasqx-brief-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("a.md");
    let body = "Every payment write carries an idempotency key; \
                retries must not double-charge.";
    std::fs::write(&file, format!("# Idempotency keys on payments\n\n{body}")).expect("write doc");
    let meta = std::fs::metadata(&file).expect("metadata");
    call(
        &e,
        "memory.import",
        json!({ "docs": [{
            "title": "Idempotency keys on payments",
            "body": body,
            "source": "docs/a.md",
            "origin_path": file.to_string_lossy(),
            "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).expect("an mtime"),
            "origin_size": meta.len(),
        }] }),
    )
    .expect("import the doc");

    let t = add(&e, "Audit the payments retry path", json!({}));
    let before = brief(&e, t);
    assert_eq!(hit_titles(&before), ["Idempotency keys on payments"]);
    assert_eq!(
        before["memory"]["hits"][0]["stale"],
        json!(false),
        "{before}"
    );

    std::fs::write(
        &file,
        "# Idempotency keys on payments\n\nEvery payment write carries an idempotency \
         key; retries must not double-charge, ever.",
    )
    .expect("edit the file on disk, without running memory.refresh");

    let after = brief(&e, t);
    assert_eq!(
        after["memory"]["hits"][0]["stale"],
        json!(true),
        "the file moved on and the brief must say so: {after}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
