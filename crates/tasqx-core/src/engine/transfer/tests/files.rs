//! The document as a file: `out_path` and `path`.

use super::*;

fn one_task_store() -> Engine {
    let e = Engine::open_in_memory().unwrap();
    crate::dispatch(&e, "project.create", &json!({"name": "home"})).unwrap();
    crate::dispatch(&e, "task.add", &json!({"title": "By file"})).unwrap();
    e
}

/// D201: `out_path` writes the whole document to a file and answers with
/// a summary, so a store bigger than the daemon's 1 MiB frame can leave
/// it. The file holds what the inline form returns.
#[test]
fn store_export_out_path_writes_the_document_and_answers_small() {
    let e = one_task_store();
    let dir = file_dir("export");
    let out = dir.join("doc.json");
    let r = e
        .store_export(&json!({"out_path": out.to_str().unwrap()}))
        .unwrap();
    assert_eq!(r["out_path"], json!(out.to_str().unwrap()), "{r}");
    assert_eq!(r["tasks"], json!(1), "{r}");
    assert!(r.get("events").is_none(), "no document inline: {r}");
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(r["bytes"], json!(bytes.len()), "{r}");
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let inline = e.store_export(&json!({})).unwrap();
    assert_eq!(doc["tasks"][0]["id"], inline["tasks"][0]["id"]);
    assert_eq!(doc["events"], inline["events"]);
}

#[test]
fn store_export_out_path_must_be_absolute_and_new() {
    let e = one_task_store();
    let err = e
        .store_export(&json!({"out_path": "relative.json"}))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("absolute"), "{}", err.message);
    let dir = file_dir("export-exists");
    let out = dir.join("taken.json");
    std::fs::write(&out, b"mine").unwrap();
    let err = e
        .store_export(&json!({"out_path": out.to_str().unwrap()}))
        .unwrap_err();
    assert!(err.message.contains("already exists"), "{}", err.message);
    assert_eq!(std::fs::read(&out).unwrap(), b"mine", "never overwritten");
}

/// D201: `path` reads the document from a file; `merge` and `dry_run`
/// still come from the params, never from the document.
#[test]
fn store_import_path_reads_the_document_from_a_file() {
    let from = one_task_store();
    let dir = file_dir("import");
    let doc = dir.join("doc.json");
    let mut exported = from.store_export(&json!({})).unwrap();
    exported["dry_run"] = json!(true);
    std::fs::write(&doc, serde_json::to_vec(&exported).unwrap()).unwrap();

    let into = Engine::open_in_memory().unwrap();
    let r = into
        .store_import(&json!({"path": doc.to_str().unwrap(), "merge": true}))
        .unwrap();
    assert_eq!(r["imported"], json!(1), "{r}");
    assert_eq!(
        r["dry_run"],
        json!(false),
        "the document's own dry_run is ignored"
    );
    assert_eq!(exported_task_count(&into), 1);
}

#[test]
fn store_import_path_is_absolute_and_alone() {
    let e = Engine::open_in_memory().unwrap();
    let err = e.store_import(&json!({"path": "doc.json"})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("absolute"), "{}", err.message);
    let dir = file_dir("import-both");
    let doc = dir.join("doc.json");
    std::fs::write(&doc, b"{\"tasks\": []}").unwrap();
    let err = e
        .store_import(&json!({"path": doc.to_str().unwrap(), "tasks": []}))
        .unwrap_err();
    assert!(err.message.contains("not both"), "{}", err.message);
    let err = e
        .store_import(&json!({"path": dir.join("missing.json").to_str().unwrap()}))
        .unwrap_err();
    assert!(err.message.contains("cannot read"), "{}", err.message);
}
