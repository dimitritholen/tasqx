//! One source belongs to one doc: `memory.add`, `memory.update` and
//! `memory.import` refuse a second holder, and `store.import` merges the two docs
//! when their projects allow it.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

/// D174 (task #85): `source` is a doc's identity, so `memory.add` refuses a
/// source another doc already holds — before it, the second add landed and
/// `memory.import`'s replace lookup then picked one of the two at random,
/// leaving the other at stale text and rev.
#[test]
fn memory_add_refuses_a_source_another_doc_already_holds() {
    let e = engine();
    let first = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy", "body": "v1", "source": "docs/deploy.md" }),
    )
    .unwrap();
    let first_id = first["id"].as_str().unwrap();

    let err = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy again", "body": "v2", "source": "docs/deploy.md" }),
    )
    .expect_err("a second doc must not take a source another doc holds");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(first_id) && err.message.contains("docs/deploy.md"),
        "the refusal must name the holder and the source: {}",
        err.message
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        listed["total"], 1,
        "the refused add wrote nothing: {listed}"
    );

    // No source at all is not an identity: any number of those coexist.
    for _ in 0..2 {
        call(
            &e,
            "memory.add",
            json!({ "title": "loose", "body": "note" }),
        )
        .unwrap();
    }
}

/// D174: `memory.update` refuses to move a doc onto a source a DIFFERENT doc
/// holds, and re-stating the doc's own source is not a conflict.
#[test]
fn memory_update_refuses_a_source_another_doc_already_holds() {
    let e = engine();
    let a = call(
        &e,
        "memory.add",
        json!({ "title": "A", "body": "a", "source": "a.md" }),
    )
    .unwrap();
    let a_id = a["id"].as_str().unwrap();
    let b = call(
        &e,
        "memory.add",
        json!({ "title": "B", "body": "b", "source": "b.md" }),
    )
    .unwrap();
    let b_id = b["id"].as_str().unwrap();

    let err = call(&e, "memory.update", json!({ "id": b_id, "source": "a.md" }))
        .expect_err("B must not take A's source");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(a_id) && err.message.contains("a.md"),
        "the refusal must name the holder and the source: {}",
        err.message
    );
    let b_after = call(&e, "memory.get", json!({ "id": b_id })).unwrap();
    assert_eq!(b_after["source"], "b.md", "{b_after}");
    assert_eq!(
        b_after["_rev"], 0,
        "a refused update is no revision: {b_after}"
    );

    let same = call(
        &e,
        "memory.update",
        json!({ "id": a_id, "source": "a.md", "body": "a2" }),
    )
    .expect("a doc keeps its own source");
    assert_eq!(same["source"], "a.md", "{same}");
}

/// D174: one `memory.import` batch naming the same source twice used to
/// insert the first entry and then replace it with the second, answering
/// `imported: 2, replaced: 1` for ONE id. The batch is refused instead,
/// naming the source, and nothing from it lands.
#[test]
fn memory_import_refuses_a_batch_that_names_one_source_twice() {
    let e = engine();
    let err = call(
        &e,
        "memory.import",
        json!({ "docs": [
            { "title": "one", "body": "first", "source": "dup.md" },
            { "title": "other", "body": "fine", "source": "ok.md" },
            { "title": "two", "body": "second", "source": "dup.md" }
        ] }),
    )
    .expect_err("a batch carrying one source twice must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains("dup.md") && !err.message.contains("ok.md"),
        "the refusal must name the duplicated source and only it: {}",
        err.message
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        listed["total"], 0,
        "a refused batch writes nothing: {listed}"
    );
}

/// D183 amends D174 at this one door: `store.import` restoring a doc whose
/// source a DIFFERENT id already holds MERGES it onto that doc — two machines
/// that each imported the same file hold it under two minted ids, and that is
/// one doc, not a conflict. The other two doors still refuse (below), and
/// re-importing the holder itself (same id) still upserts.
#[test]
fn store_import_merges_a_doc_whose_source_another_id_holds() {
    let e = engine();
    let mine = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy", "body": "here", "source": "docs/deploy.md" }),
    )
    .unwrap();
    let mine_id = mine["id"].as_str().unwrap().to_string();

    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000d0c5";
    let r = call(
        &e,
        "store.import",
        json!({ "tasks": [], "docs": [
            { "id": THEIRS, "title": "Deploy", "body": "there", "source": "docs/deploy.md",
              "modified": "2099-01-01T00:00:00Z" }
        ] }),
    )
    .expect("a second id merges onto the doc holding the source");
    assert_eq!(
        r["docs_merged"],
        json!([{
            "source": "docs/deploy.md",
            "kept_id": mine_id,
            "dropped_id": THEIRS,
            "took": "payload",
        }]),
        "{r}"
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(listed["total"], 1, "one source is one doc: {listed}");
    let kept = call(&e, "memory.get", json!({ "id": mine_id })).unwrap();
    assert_eq!(kept["body"], json!("there"), "the later copy won: {kept}");

    call(
        &e,
        "store.import",
        json!({ "tasks": [], "docs": [
            { "id": mine_id, "title": "Deploy", "body": "restored", "source": "docs/deploy.md",
              "_rev": 9 }
        ] }),
    )
    .expect("the holder itself re-imports over its own row");
}

/// D257: D183's source merge folds only when the two docs' projects agree
/// (equal, or null on either side). Two different projects sharing one bare
/// legacy key (`README.md`) are two different files: the import is refused
/// whole, the message names the source, both ids, both projects and the
/// `memory update` remedy, and nothing is written — also on a dry run.
#[test]
fn store_import_refuses_a_source_merge_across_two_projects() {
    let e = engine();
    for name in ["alpha", "beta"] {
        call(&e, "project.create", json!({ "name": name })).unwrap();
    }
    let mine = call(
        &e,
        "memory.add",
        json!({ "title": "R", "body": "alpha text", "source": "README.md", "project": "alpha" }),
    )
    .unwrap();
    let mine_id = mine["id"].as_str().unwrap().to_string();
    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000d0c6";
    let payload = |extra: Value| {
        let mut p = json!({ "tasks": [], "docs": [
            { "id": THEIRS, "title": "R", "body": "beta text", "source": "README.md",
              "project": "beta", "modified": "2099-01-01T00:00:00Z" }
        ] });
        if extra.is_object() {
            p["dry_run"] = extra["dry_run"].clone();
        }
        p
    };
    for extra in [json!({ "dry_run": true }), json!({})] {
        let err = call(&e, "store.import", payload(extra))
            .expect_err("two projects must not fold one source");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for want in [
            "README.md",
            mine_id.as_str(),
            THEIRS,
            "alpha",
            "beta",
            // No origin on the stored doc: the machine-neutral remedy.
            "tasqx memory refresh",
            &format!("tasqx memory update {mine_id} --source <checkout dir>/README.md"),
        ] {
            assert!(
                err.message.contains(want),
                "missing {want:?}: {}",
                err.message
            );
        }
    }
    let kept = call(&e, "memory.get", json!({ "id": mine_id })).unwrap();
    assert_eq!(kept["body"], "alpha text", "{kept}");
    assert_eq!(kept["project"], "alpha", "{kept}");
    assert_eq!(call(&e, "memory.list", json!({})).unwrap()["total"], 1);
}

/// D257: the same project folds, and so does null on either side.
#[test]
fn store_import_still_merges_when_the_projects_agree_or_one_is_null() {
    for (stored, incoming) in [
        (Some("alpha"), Some("alpha")),
        (None, Some("alpha")),
        (Some("alpha"), None),
        (None, None),
    ] {
        let e = engine();
        call(&e, "project.create", json!({ "name": "alpha" })).unwrap();
        let mut add = json!({ "title": "R", "body": "mine", "source": "README.md" });
        if let Some(pr) = stored {
            add["project"] = json!(pr);
        }
        let mine = call(&e, "memory.add", add).unwrap();
        let mut doc = json!({ "id": "0193aaaa-0000-7000-8000-00000000d0c7", "title": "R",
            "body": "theirs", "source": "README.md", "modified": "2099-01-01T00:00:00Z" });
        if let Some(pr) = incoming {
            doc["project"] = json!(pr);
        }
        let r = call(&e, "store.import", json!({ "tasks": [], "docs": [doc] }))
            .unwrap_or_else(|er| panic!("{stored:?}/{incoming:?} must fold: {}", er.message));
        assert_eq!(r["docs_merged"][0]["kept_id"], mine["id"], "{r}");
    }
}

/// D174: an empty-string source is no identity — it is exactly as unsourced
/// as NULL for uniqueness, so two docs may both carry `""`. What is stored is
/// left alone (normalisation is task #81's).
#[test]
fn memory_add_lets_two_docs_share_an_empty_source() {
    let e = engine();
    for title in ["one", "two"] {
        call(
            &e,
            "memory.add",
            json!({ "title": title, "body": "b", "source": "" }),
        )
        .expect("an empty source is not held by anyone");
    }
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(listed["total"], 2, "{listed}");
}
