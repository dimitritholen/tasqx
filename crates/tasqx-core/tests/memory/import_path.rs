//! `memory.import` with a `path`: the engine reads the folder itself (D357).
//! What it takes, what it refuses, and that a refusal names files and never
//! what is in them.

use crate::common::{call, engine};
use crate::support::OriginFixture;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

fn import(e: &tasqx_core::Engine, path: &std::path::Path) -> Result<Value, tasqx_core::ApiError> {
    call(
        e,
        "memory.import",
        json!({ "path": path.to_str().unwrap() }),
    )
}

fn doc_count(e: &tasqx_core::Engine) -> Value {
    call(e, "memory.list", json!({})).unwrap()["count"].clone()
}

#[test]
fn a_folder_is_read_and_a_second_import_says_what_changed() {
    let e = engine();
    let fx = OriginFixture::new("path-folder");
    fx.write("a.md", "# Alpha\n\nfirst");
    fx.write("b.MD", "# Beta\n\nsecond");
    fx.write("notes.txt", "not markdown");

    let first = import(&e, &fx.dir).expect("the folder is imported");
    assert_eq!(first["imported"], 2, "{first}");
    assert_eq!(first["replaced"], 0);
    assert_eq!(first["aliases_skipped"], json!([]));

    let edited = fx.write("a.md", "# Alpha\n\nfirst, edited");
    fx.write("c.md", "# Gamma\n\nthird");
    let second = import(&e, &fx.dir).expect("the folder is imported again");
    assert_eq!(second["imported"], 3, "{second}");
    assert_eq!(second["replaced"], 1);
    assert_eq!(second["unchanged"], 1);

    let id = first["docs"][0]["id"].as_str().unwrap();
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(doc["body"], "# Alpha\n\nfirst, edited");
    assert_eq!(
        doc["origin_path"].as_str().map(std::path::PathBuf::from),
        std::fs::canonicalize(edited).ok(),
        "a later refresh finds the file"
    );
}

#[test]
fn one_markdown_file_is_a_batch_of_one() {
    let e = engine();
    let fx = OriginFixture::new("path-file");
    let file = fx.write("a.md", "# Alpha\n\nfirst");
    fx.write("b.md", "# Beta\n\nsecond");
    let done = import(&e, &file).expect("one file is imported");
    assert_eq!(done["imported"], 1, "{done}");
    assert_eq!(done["docs"][0]["title"], "Alpha");
}

/// The key of a file outside a git tree must not depend on where the daemon
/// was started, which the caller cannot know.
#[test]
fn a_file_outside_a_repository_is_keyed_on_its_whole_path() {
    let e = engine();
    let fx = OriginFixture::new("path-key");
    let file = fx.write("a.md", "# Alpha\n\nfirst");
    let done = import(&e, &file).unwrap();
    let source = done["docs"][0]["source"].as_str().unwrap();
    assert!(std::path::Path::new(source).is_absolute(), "{source}");
}

#[test]
fn a_call_gives_a_path_or_docs_and_not_both_or_neither() {
    let e = engine();
    let fx = OriginFixture::new("path-both");
    fx.write("a.md", "# Alpha\n\nfirst");
    let path = fx.dir.to_str().unwrap();
    let docs = json!([{ "title": "t", "body": "b" }]);
    let both = call(&e, "memory.import", json!({ "path": path, "docs": docs })).unwrap_err();
    assert_eq!(both.code, ErrorCode::BadRequest);
    assert!(both.message.contains("not both"), "{}", both.message);
    let neither = call(&e, "memory.import", json!({})).unwrap_err();
    assert_eq!(neither.code, ErrorCode::BadRequest);
    assert!(neither.message.contains("`path`"), "{}", neither.message);
    assert_eq!(doc_count(&e), 0);
}

#[test]
fn a_path_that_is_not_absolute_or_not_markdown_is_refused() {
    let e = engine();
    let fx = OriginFixture::new("path-kind");
    let text = fx.write("a.txt", "plain");
    for (path, says) in [
        ("docs", "absolute"),
        (text.to_str().unwrap(), "neither"),
        (fx.dir.join("gone").to_str().unwrap(), "it was not found"),
        (fx.dir.to_str().unwrap(), "no .md files"),
    ] {
        let err = call(&e, "memory.import", json!({ "path": path })).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{path}");
        assert!(err.message.contains(says), "{path}: {}", err.message);
    }
}

/// Every file that cannot be imported is named at once, none of what they hold
/// is repeated, and the good file beside them is not stored either.
#[test]
fn files_that_cannot_be_imported_are_all_named_and_nothing_is_stored() {
    let e = engine();
    let fx = OriginFixture::new("path-bad");
    fx.write("good.md", "# Good\n\nkept out");
    let blank = fx.write("blank.md", "---\nsecret: hunter2\n---\n \n");
    let binary = fx.dir.join("binary.md");
    std::fs::write(&binary, b"# hunter2 \xff\xfe").unwrap();

    let err = import(&e, &fx.dir).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("nothing was imported"), "{err}");
    for name in ["blank.md", "binary.md"] {
        assert!(err.message.contains(name), "{name}: {}", err.message);
    }
    let data = err.data.expect("the files, structured");
    assert_eq!(data["failed"][0]["reason"], "it is not text in UTF-8");
    let failed: Vec<&str> = data["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(failed, [binary.to_str().unwrap(), blank.to_str().unwrap()]);
    assert!(!format!("{}{data}", err.message).contains("hunter2"));
    assert_eq!(doc_count(&e), 0);
}

#[test]
fn a_path_import_takes_the_project_like_any_batch() {
    let e = engine();
    let fx = OriginFixture::new("path-project");
    fx.write("a.md", "# Alpha\n\nfirst");
    let path = fx.dir.to_str().unwrap();
    let unknown = call(
        &e,
        "memory.import",
        json!({ "path": path, "project": "nope" }),
    );
    assert!(unknown.is_err());
    call(&e, "project.create", json!({ "name": "home" })).unwrap();
    let done = call(
        &e,
        "memory.import",
        json!({ "path": path, "project": "home" }),
    )
    .unwrap();
    assert_eq!(done["docs"][0]["project"], "home");
}

/// A link to a file of the same folder is no doc of its own, and is named.
#[cfg(unix)]
#[test]
fn a_link_to_a_file_in_the_folder_is_skipped_and_named() {
    let e = engine();
    let fx = OriginFixture::new("path-link");
    let file = fx.write("b.md", "# Beta\n\nsecond");
    let link = fx.dir.join("a.md");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let done = import(&e, &fx.dir).unwrap();
    assert_eq!(done["imported"], 1, "{done}");
    let skipped = &done["aliases_skipped"][0];
    assert_eq!(skipped["source"], done["docs"][0]["source"]);
    assert_eq!(skipped["via"], json!([link.to_str().unwrap()]));
}

/// D357: outside a repository the CLI keys a file on the directory it ran in,
/// and `path` on the whole path. It is the same file, so it stays one doc,
/// under the key it had.
#[test]
fn a_file_the_cli_imported_under_another_key_stays_one_doc() {
    let e = engine();
    let fx = OriginFixture::new("path-rekey");
    let file = std::fs::canonicalize(fx.write("a.md", "# Alpha\n\nfirst")).unwrap();
    let first = call(&e, "memory.import", json!({ "docs": [fx.doc(&file)] })).unwrap();
    let same = import(&e, &fx.dir).unwrap();
    assert_eq!((&same["unchanged"], doc_count(&e)), (&json!(1), json!(1)));
    fx.write("a.md", "# Alpha\n\nfirst, edited");
    let edited = import(&e, &fx.dir).unwrap();
    assert_eq!((&edited["replaced"], doc_count(&e)), (&json!(1), json!(1)));
    for key in ["id", "source"] {
        assert_eq!(edited["docs"][0][key], first["docs"][0][key], "{edited}");
    }
}

/// With two docs of one file there is no telling which is meant.
#[test]
fn a_file_two_docs_came_from_gets_a_doc_under_its_own_key() {
    let e = engine();
    let fx = OriginFixture::new("path-two");
    let file = std::fs::canonicalize(fx.write("a.md", "# Alpha\n\nfirst")).unwrap();
    let (one, mut two) = (fx.doc(&file), fx.doc(&file));
    two["source"] = json!("other/a.md");
    call(&e, "memory.import", json!({ "docs": [one, two] })).unwrap();
    let done = import(&e, &fx.dir).unwrap();
    assert_eq!((&done["unchanged"], doc_count(&e)), (&json!(0), json!(3)));
}

/// The CLI sends `docs`, and what it stores is as it was.
#[test]
fn a_batch_of_docs_is_not_matched_on_its_file() {
    let e = engine();
    let fx = OriginFixture::new("path-docs");
    let file = std::fs::canonicalize(fx.write("a.md", "# Alpha\n\nfirst")).unwrap();
    import(&e, &fx.dir).unwrap();
    call(&e, "memory.import", json!({ "docs": [fx.doc(&file)] })).unwrap();
    assert_eq!(doc_count(&e), json!(2));
}

/// A store holds the paths that older versions and other tools wrote.
#[cfg(windows)]
#[test]
fn a_file_is_known_by_another_spelling_of_its_path() {
    let e = engine();
    let fx = OriginFixture::new("path-spelling");
    let file = fx.write("a.md", "# Alpha\n\nfirst");
    let mut doc = fx.doc(&file);
    let canon = std::fs::canonicalize(&file).unwrap();
    doc["origin_path"] = json!(canon.to_str().unwrap().trim_start_matches(r"\\?\"));
    call(&e, "memory.import", json!({ "docs": [doc] })).unwrap();
    fx.write("a.md", "# Alpha\n\nfirst, edited");
    let done = import(&e, &fx.dir).unwrap();
    assert_eq!((&done["replaced"], doc_count(&e)), (&json!(1), json!(1)));
}
