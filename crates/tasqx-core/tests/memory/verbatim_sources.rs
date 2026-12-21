//! Sources stored under Windows' extended-length spelling of an absolute path
//! (`//?/C:/...`, `//?/UNC/server/share/...`), which `memory import` wrote
//! before D340, or with another case of drive letter. Each names the same
//! document as the plain spelling wherever a write asks which document a
//! source names, and none is rewritten for its spelling alone. The spellings
//! are plain text to the engine, so these run on every platform.

use crate::common::{call, engine};
use crate::support::OriginFixture;
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// A spelling an older store may hold, and the key an import sends now.
const SPELLINGS: [(&str, &str); 4] = [
    ("//?/C:/notes/a.md", "C:/notes/a.md"),
    ("//?/c:/notes/a.md", "C:/notes/a.md"),
    ("c:/notes/a.md", "C:/notes/a.md"),
    ("//?/UNC/server/share/a.md", "//server/share/a.md"),
];

/// A doc read from a real file, stored under `source` as an older import
/// would have left it.
fn stored(e: &Engine, files: &OriginFixture, source: &str) -> (Value, String) {
    let path = files.write("a.md", "# A\n\nbody");
    let mut doc = files.doc(&path);
    doc["source"] = json!(source);
    let imported = call(e, "memory.import", json!({ "docs": [doc.clone()] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("id").to_string();
    (doc, id)
}

fn sources(e: &Engine) -> Vec<String> {
    let list = call(e, "memory.list", json!({})).expect("list");
    let mut found: Vec<String> = list["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|d| d["source"].as_str().expect("source").to_string())
        .collect();
    found.sort();
    found
}

#[test]
fn an_import_of_the_same_unchanged_file_leaves_the_stored_spelling_alone() {
    for (old, plain) in SPELLINGS {
        let e = engine();
        let files = OriginFixture::new("verbatim-same");
        let (mut doc, id) = stored(&e, &files, old);
        doc["source"] = json!(plain);
        let again = call(&e, "memory.import", json!({ "docs": [doc] })).unwrap();
        assert_eq!(again["docs"][0]["id"], json!(id), "{old}: {again}");
        assert_eq!(again["unchanged"], 1, "{old}: {again}");
        assert_eq!(again["replaced_docs"], json!([]), "{old}: {again}");
        assert_eq!(sources(&e), vec![old], "nothing to rewrite");
    }
}

#[test]
fn an_import_of_the_edited_file_updates_that_doc_and_stores_the_plain_key() {
    for (old, plain) in SPELLINGS {
        let e = engine();
        let files = OriginFixture::new("verbatim-edit");
        let (mut doc, id) = stored(&e, &files, old);
        doc["source"] = json!(plain);
        doc["body"] = json!("# A\n\nedited");
        let again = call(&e, "memory.import", json!({ "docs": [doc] })).unwrap();
        assert_eq!(again["docs"][0]["id"], json!(id), "{old}: {again}");
        assert_eq!(again["docs"][0]["_rev"], 1, "D143: {again}");
        assert_eq!(
            sources(&e),
            vec![plain],
            "written, so it takes the key sent"
        );
    }
}

#[test]
fn a_batch_naming_one_file_in_two_spellings_is_refused() {
    for (old, plain) in SPELLINGS {
        let e = engine();
        let err = call(
            &e,
            "memory.import",
            json!({ "docs": [
                { "title": "A", "body": "one", "source": old },
                { "title": "A", "body": "two", "source": plain },
            ] }),
        )
        .expect_err("one file twice");
        assert_eq!(err.code, ErrorCode::BadRequest, "{old}: {}", err.message);
        assert_eq!(sources(&e), Vec::<String>::new(), "nothing written");
    }
}

#[test]
fn a_refresh_never_rewrites_a_source_for_its_spelling() {
    for (old, _) in SPELLINGS {
        let e = engine();
        let files = OriginFixture::new("verbatim-refresh");
        let (_, id) = stored(&e, &files, old);
        let out = call(&e, "memory.refresh", json!({})).unwrap();
        assert_eq!(out["rekeyed"], json!([]), "{old}: {out}");
        let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
        assert_eq!(got["source"], json!(old), "{got}");
        assert_eq!(got["_rev"], 0, "{got}");
    }
}

#[test]
fn a_source_set_by_hand_in_the_old_spelling_stays_through_a_refresh() {
    let e = engine();
    let files = OriginFixture::new("verbatim-hand");
    let (_, id) = stored(&e, &files, "docs/a.md");
    let hand = "//?/C:/unrelated/example.md";
    call(&e, "memory.update", json!({ "id": id, "source": hand })).unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(sources(&e), vec![hand]);
}

#[test]
fn a_second_doc_may_not_take_another_spelling_of_a_held_source() {
    for (old, plain) in SPELLINGS {
        let e = engine();
        call(
            &e,
            "memory.add",
            json!({ "title": "A", "body": "a", "source": old }),
        )
        .unwrap();
        let err = call(
            &e,
            "memory.add",
            json!({ "title": "B", "body": "b", "source": plain }),
        )
        .expect_err("the same file is one doc");
        assert_eq!(err.code, ErrorCode::Conflict, "{old}: {}", err.message);
    }
}

#[test]
fn a_merged_backup_folds_onto_the_doc_holding_another_spelling() {
    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000d0c6";
    for project in [None, Some("P")] {
        for (old, plain) in SPELLINGS {
            let e = engine();
            if let Some(p) = project {
                call(&e, "project.create", json!({ "name": p })).unwrap();
            }
            let mine = call(
                &e,
                "memory.add",
                json!({ "title": "A", "body": "here", "source": plain, "project": project }),
            )
            .unwrap();
            let r = call(
                &e,
                "store.import",
                json!({ "tasks": [], "merge": true, "docs": [
                    { "id": THEIRS, "title": "A", "body": "there", "source": old,
                      "project": project, "modified": "2099-01-01T00:00:00Z" }
                ] }),
            )
            .unwrap();
            assert_eq!(r["docs_merged"][0]["kept_id"], mine["id"], "{old}: {r}");
            assert_eq!(sources(&e), vec![plain], "one doc, its key kept: {r}");
        }
    }
}

/// A store an older build left with the same file under two spellings: the
/// one under the key sent is the one updated.
#[test]
fn the_doc_under_the_exact_key_wins_over_another_spelling() {
    let e = engine();
    let files = OriginFixture::new("verbatim-both");
    let (mut doc, legacy) = stored(&e, &files, "docs/old.md");
    let plain = call(
        &e,
        "memory.add",
        json!({ "title": "P", "body": "p", "source": "C:/notes/a.md" }),
    )
    .unwrap();
    e.conn()
        .execute(
            "UPDATE docs SET source = '//?/C:/notes/a.md' WHERE id = ?1",
            [&legacy],
        )
        .unwrap();
    doc["source"] = json!("C:/notes/a.md");
    let again = call(&e, "memory.import", json!({ "docs": [doc] })).unwrap();
    assert_eq!(again["docs"][0]["id"], plain["id"], "{again}");
}
