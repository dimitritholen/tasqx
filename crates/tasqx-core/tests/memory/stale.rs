//! Whether a hit is still true: `stale` compares a doc with its file (#790, D180),
//! and `stale_refs` names cited code that is gone (D235).

use crate::common::{call, engine};
use crate::support::OriginFixture;
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// D235: a doc hit and `memory.get` carry `stale_refs`, the cited paths and
/// symbols gone from the caller's `workdir` checkout — an array on a doc,
/// empty when nothing is missing; null on an annotation hit or with no
/// `workdir`.
#[test]
fn search_hits_and_get_carry_stale_refs_for_cited_code_that_is_gone() {
    // The engine's own process directory is this crate, inside the tasqx
    // checkout; the caller's `workdir` is a different checkout, and it alone
    // decides (D235, never the engine's cwd).
    let base = std::env::temp_dir().join(format!("tasqx-stale-refs-{}", std::process::id()));
    let root = base.join("staleproj");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/live.rs"), "pub fn kept() {}").unwrap();
    // Exists in the engine's cwd checkout, not in the caller's: under the
    // engine's cwd this ref would pass.
    assert!(std::path::Path::new("src/engine/memory.rs").exists());
    let e = engine();
    call(&e, "project.create", json!({ "name": "staleproj" })).unwrap();
    let add = |e: &Engine, title: &str, body: &str| {
        call(
            e,
            "memory.add",
            json!({ "title": title, "body": body, "project": "staleproj" }),
        )
        .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let stale = add(
        &e,
        "zebra ruling",
        "zebra lives in `src/gone.rs`, `src/live.rs::removed` and `src/engine/memory.rs`",
    );
    let fine = add(&e, "yak ruling", "yak lives in `src/live.rs::kept`");
    let task = call(&e, "task.add", json!({ "title": "t" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": task["short_id"], "body": "walrus note in `src/gone.rs`" }),
    )
    .unwrap();

    let workdir = root.join("src").to_string_lossy().to_string();
    let want = json!([
        "src/gone.rs",
        "src/engine/memory.rs",
        "src/live.rs::removed"
    ]);
    let get = |id: &str, wd: Option<&str>| {
        let mut p = json!({ "id": id });
        if let Some(wd) = wd {
            p["workdir"] = json!(wd);
        }
        call(&e, "memory.get", p).unwrap()["stale_refs"].clone()
    };
    assert_eq!(get(&stale, Some(&workdir)), want);
    assert_eq!(get(&fine, Some(&workdir)), json!([]));
    // No `workdir`, no check: null, never the engine's own directory.
    assert!(get(&stale, None).is_null());

    let search = |q: &str, wd: Option<&str>| {
        let mut p = json!({ "query": q, "mode": "lexical" });
        if let Some(wd) = wd {
            p["workdir"] = json!(wd);
        }
        call(&e, "memory.search", p).unwrap()["hits"][0].clone()
    };
    assert_eq!(search("zebra", Some(&workdir))["stale_refs"], want);
    assert_eq!(search("yak", Some(&workdir))["stale_refs"], json!([]));
    assert!(search("zebra", None)["stale_refs"].is_null());
    let note = search("walrus", Some(&workdir));
    assert_eq!(note["kind"], "annotation");
    assert!(note["stale_refs"].is_null(), "{note}");

    // A relative `workdir` would resolve against the engine's directory.
    let err = call(&e, "memory.get", json!({ "id": stale, "workdir": "src" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    // ...and it is the request's fault before the store is asked: a bad
    // `workdir` beside an id nobody holds is bad_request, not not_found.
    let err = call(
        &e,
        "memory.get",
        json!({ "id": "00000000-0000-7000-8000-000000000000", "workdir": "src" }),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let _ = std::fs::remove_dir_all(&base);
}

/// The doc's `stale` field, as `memory.search` reports it for the one hit its
/// `id` names — the "one place computes it" `memory_search_excluding` is.
fn hit_stale(e: &Engine, id: &str, query: &str) -> Value {
    let found = call(e, "memory.search", json!({ "query": query })).expect("search");
    found["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .find(|h| h["id"] == id)
        .unwrap_or_else(|| panic!("no hit named {id} in {found}"))["stale"]
        .clone()
}

/// #790: a doc imported from a file it still matches reports `stale: false` —
/// the same fast filter `origin_changed` (#789) uses, computed on the hit
/// `memory.search` already read rather than a second per-doc lookup.
#[test]
fn a_search_hit_reports_stale_false_when_its_file_still_matches() {
    let e = engine();
    let files = OriginFixture::new("hit-fresh");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "an untouched file's doc must not read stale"
    );
}

/// #790: editing the file on disk — no `memory.refresh` run — flips the next
/// search's hit to `stale: true`. This is the whole point of the flag: the
/// stored doc and its file have drifted apart, and a reader can now tell.
#[test]
fn a_search_hit_reports_stale_true_after_the_file_is_edited_without_a_refresh() {
    let e = engine();
    let files = OriginFixture::new("hit-edited");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");
    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "before the edit"
    );

    std::fs::write(&file, "# A\n\nthe shibboleth moved on").expect("edit the file");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(true),
        "the file changed and nobody ran memory.refresh"
    );
}

/// #790: a file that has vanished since import is neither fresh nor stale —
/// `origin_changed` cannot tell content drift from an unreadable path, and
/// mistaking one for the other is exactly what D180's `None` case exists to
/// prevent (`memory.refresh` reports the same file under `missing`).
#[test]
fn a_search_hit_reports_stale_null_once_its_file_is_deleted() {
    let e = engine();
    let files = OriginFixture::new("hit-deleted");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");
    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "before the delete"
    );

    std::fs::remove_file(&file).expect("delete the file");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        Value::Null,
        "a doc whose file is gone is neither fresh nor stale"
    );
}

/// #790: a doc `memory.add` wrote has no origin file to be behind, so it
/// reports `stale: null`, never `false` — `false` would claim a check that
/// never ran.
#[test]
fn a_memory_add_doc_hit_reports_stale_null() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "the shibboleth is here" }),
    )
    .expect("add a doc");

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hit = &found["hits"][0];
    assert_eq!(hit["kind"], "doc", "{hit}");
    assert_eq!(
        hit["stale"],
        Value::Null,
        "a doc with no origin has nothing to compare: {hit}"
    );
}

/// #790: an annotation hit has no file behind it at all, so it reports
/// `stale: null` beside its own already-null `standing`.
#[test]
fn an_annotation_hit_reports_stale_null() {
    let e = engine();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).expect("task.add");
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .expect("annotate");

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hit = found["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(hit["stale"], Value::Null, "{hit}");
}
