//! Which docs and annotations a search may see: `project`, `include_unscoped` and
//! `source_prefix` (D240).

use crate::common::{call, engine};
use crate::support::{hit_titles, search};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// A doc's `project` is optional and free-standing: `memory.search` and
/// `memory.list` scope to it when asked, and an unscoped doc is invisible to
/// a project-scoped query — not defaulted into it.
#[test]
fn project_scopes_search_and_list_without_leaking_unscoped_docs() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "alpha doc", "body": "shared term", "project": "alpha" }),
    )
    .expect("add");
    call(
        &e,
        "memory.add",
        json!({ "title": "unscoped doc", "body": "shared term" }),
    )
    .expect("add");

    let scoped = call(
        &e,
        "memory.search",
        json!({ "query": "shared", "project": "alpha" }),
    )
    .expect("search");
    assert_eq!(scoped["count"], 1, "{scoped}");
    assert_eq!(scoped["hits"][0]["title"], json!("alpha doc"), "{scoped}");

    let unscoped_search = call(&e, "memory.search", json!({ "query": "shared" })).expect("search");
    assert_eq!(
        unscoped_search["count"], 2,
        "no project filter must see both docs: {unscoped_search}"
    );

    let list_scoped = call(&e, "memory.list", json!({ "project": "alpha" })).expect("list");
    assert_eq!(list_scoped["count"], 1, "{list_scoped}");
    assert_eq!(list_scoped["total"], 1, "{list_scoped}");

    let list_all = call(&e, "memory.list", json!({})).expect("list");
    assert_eq!(list_all["total"], 2, "{list_all}");
}

/// The doc-side arm above filters on `d.project`, a column on `docs` itself.
/// The annotation arm filters on `t.project` — the project of the TASK the
/// annotation belongs to, since annotations carry no `project` column of
/// their own. A guard that only ever exercised the doc arm would miss a
/// broken `AND t.project = :project` clause entirely.
#[test]
fn project_scopes_search_over_annotations_by_their_tasks_project() {
    let e = engine();
    e.project_create(&json!({ "name": "alpha" }))
        .expect("create alpha project");
    e.project_create(&json!({ "name": "beta" }))
        .expect("create beta project");

    let alpha_task = e
        .task_add(&json!({ "title": "alpha task", "project": "alpha" }))
        .expect("add alpha task");
    e.annotation_add(&json!({
        "ref": alpha_task["short_id"],
        "body": "shared keyword in alpha"
    }))
    .expect("annotate alpha task");

    let beta_task = e
        .task_add(&json!({ "title": "beta task", "project": "beta" }))
        .expect("add beta task");
    e.annotation_add(&json!({
        "ref": beta_task["short_id"],
        "body": "shared keyword in beta"
    }))
    .expect("annotate beta task");

    let scoped = call(
        &e,
        "memory.search",
        json!({ "query": "shared", "project": "alpha" }),
    )
    .expect("search");
    assert_eq!(
        scoped["count"], 1,
        "only the alpha task's annotation should match: {scoped}"
    );
    assert_eq!(scoped["hits"][0]["kind"], json!("annotation"), "{scoped}");
    assert_eq!(scoped["hits"][0]["title"], json!("alpha task"), "{scoped}");

    let unscoped = call(&e, "memory.search", json!({ "query": "shared" })).expect("search");
    assert_eq!(
        unscoped["count"], 2,
        "no project filter must see both annotations: {unscoped}"
    );
}

/// `include_unscoped` widens a project scope to documents belonging to NO
/// project — never to documents belonging to ANOTHER one (D136).
#[test]
fn include_unscoped_admits_global_docs_and_still_excludes_other_projects() {
    let e = engine();
    for (title, project) in [
        ("alpha note", Some("alpha")),
        ("beta note", Some("beta")),
        ("global note", None),
    ] {
        let mut params = json!({ "title": title, "body": "retries are bounded and logged" });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        call(&e, "memory.add", params).expect("doc");
    }

    let titles = |v: &Value| -> Vec<String> {
        let mut t: Vec<String> = v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["title"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    };

    let strict = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha" }),
    )
    .expect("strict");
    assert_eq!(titles(&strict), ["alpha note"], "D115's scope is unchanged");

    let widened = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha", "include_unscoped": true }),
    )
    .expect("widened");
    assert_eq!(
        titles(&widened),
        ["alpha note", "global note"],
        "the global doc joins; beta's does not"
    );
}

/// With no `project` there is nothing to widen from, and a caller who sent
/// this believes a scope is being applied (D33).
#[test]
fn include_unscoped_without_a_project_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "include_unscoped": true }),
    )
    .expect_err("a value that changes nothing is refused, not ignored");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("project"),
        "the refusal names what is missing: {}",
        err.message
    );
}

/// `include_unscoped` widens the annotation arm too: a note on a task with no
/// project is found from a project-scoped search, a note on another project's
/// task is not.
#[test]
fn include_unscoped_admits_annotations_on_unscoped_tasks_and_not_other_projects() {
    let e = engine();
    // A task added after the first project exists inherits it, so the
    // unscoped one goes in while no project does.
    let loose = e.task_add(&json!({ "title": "loose task" })).unwrap();
    e.annotation_add(&json!({ "ref": loose["short_id"], "body": "retries are bounded" }))
        .unwrap();
    for name in ["alpha", "beta"] {
        e.project_create(&json!({ "name": name })).unwrap();
    }
    for (title, project) in [("alpha task", "alpha"), ("beta task", "beta")] {
        let t = e
            .task_add(&json!({ "title": title, "project": project }))
            .unwrap();
        e.annotation_add(&json!({ "ref": t["short_id"], "body": "retries are bounded" }))
            .unwrap();
    }

    let titles = |v: &Value| -> Vec<String> {
        let mut t: Vec<String> = v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["title"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    };
    let strict = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(titles(&strict), ["alpha task"], "{strict}");
    let widened = call(
        &e,
        "memory.search",
        json!({
            "query": "retries", "project": "alpha", "scope": "annotations",
            "include_unscoped": true
        }),
    )
    .unwrap();
    assert_eq!(titles(&widened), ["alpha task", "loose task"], "{widened}");
}

// ---- D240: source_prefix ---------------------------------------------------

/// D240's store: two lessons under `.lessons/` (one in project `alpha`), more
/// other docs than a page of one holds, sources only LIKE's wildcards would
/// confuse, a doc with no source and an annotation, all saying the same.
fn lessons_store() -> Engine {
    let e = engine();
    let body = "login errors after the identity provider change";
    let add = |title: &str, source: Option<&str>, project: Option<&str>| {
        let mut p = json!({ "title": title, "body": body });
        if let Some(s) = source {
            p["source"] = json!(s);
        }
        if let Some(pr) = project {
            p["project"] = json!(pr);
        }
        call(&e, "memory.add", p).expect("doc");
    };
    add("lesson", Some(".lessons/login.md"), None);
    for n in 0..4 {
        add(&format!("adr {n}"), Some(&format!("docs/adr-{n}.md")), None);
    }
    add("percent", Some("a%b/x.md"), None);
    add("underscore", Some("a_b/x.md"), None);
    add("wild", Some("aXb/x.md"), None);
    add("no source", None, None);
    call(&e, "project.create", json!({ "name": "alpha" })).expect("project");
    add("alpha lesson", Some(".lessons/alpha.md"), Some("alpha"));
    let task = call(&e, "task.add", json!({ "title": "t" })).expect("task");
    call(
        &e,
        "annotation.add",
        json!({ "ref": task["short_id"], "body": body }),
    )
    .expect("note");
    e
}

/// D240: `source_prefix` keeps only docs whose stored source starts with it,
/// in every mode, before the page is cut and before the count; annotations,
/// which carry no stored source, never come back.
#[test]
fn source_prefix_keeps_only_docs_whose_source_starts_with_it() {
    let e = lessons_store();
    for mode in ["lexical", "hybrid", "semantic"] {
        let out = search(
            &e,
            json!({ "query": "login errors", "mode": mode, "source_prefix": ".lessons/" }),
        );
        assert_eq!(
            hit_titles(&out),
            ["alpha lesson", "lesson"],
            "{mode}: {out}"
        );
        assert_eq!(out["total"], json!(2), "{mode}: {out}");
        // A one-word query and a page of one: the lesson is still on it, and
        // the count is the matches alone.
        let one = search(
            &e,
            json!({ "query": "errors", "mode": mode, "limit": 1, "source_prefix": ".lessons/l" }),
        );
        assert_eq!(hit_titles(&one), ["lesson"], "{mode}: {one}");
        assert_eq!(one["total"], json!(1), "{mode}: {one}");
        assert_eq!(one["has_more"], json!(false), "{mode}: {one}");
    }
}

/// D240: the prefix is literal and case-sensitive — `%` and `_` are no
/// wildcards — and a doc with no source never matches.
#[test]
fn source_prefix_is_literal_and_case_sensitive() {
    let e = lessons_store();
    for (prefix, want) in [
        ("a%", vec!["percent"]),
        ("a_", vec!["underscore"]),
        (".LESSONS/", vec![]),
    ] {
        let out = search(
            &e,
            json!({ "query": "login", "mode": "lexical", "source_prefix": prefix }),
        );
        assert_eq!(hit_titles(&out), want, "{prefix}: {out}");
    }
}

/// D240: it combines with `project` and `include_unscoped`, both filters
/// applying.
#[test]
fn source_prefix_combines_with_project() {
    let e = lessons_store();
    let strict = search(
        &e,
        json!({ "query": "login", "source_prefix": ".lessons/", "project": "alpha" }),
    );
    assert_eq!(hit_titles(&strict), ["alpha lesson"], "{strict}");
    let widened = search(
        &e,
        json!({
            "query": "login", "source_prefix": ".lessons/",
            "project": "alpha", "include_unscoped": true,
        }),
    );
    assert_eq!(
        hit_titles(&widened),
        ["alpha lesson", "lesson"],
        "{widened}"
    );
}

/// D240 with D33: an empty prefix, and a prefix beside `scope: annotations`
/// (which carry no stored source), change nothing and are refused.
#[test]
fn source_prefix_that_changes_nothing_is_refused() {
    let e = lessons_store();
    for params in [
        json!({ "query": "login", "source_prefix": "" }),
        json!({ "query": "login", "source_prefix": ".lessons/", "scope": "annotations" }),
    ] {
        let err = call(&e, "memory.search", params.clone()).expect_err("refused");
        assert_eq!(err.code, ErrorCode::BadRequest, "{params}");
        assert!(err.message.contains("source_prefix"), "{}", err.message);
    }
}
