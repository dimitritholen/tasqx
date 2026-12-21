//! The file a doc was imported from: every import records it, and a doc read from
//! another file that still exists is not replaced (#972).

use crate::common::{call, engine};
use crate::support::OriginFixture;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

/// #788/D180: a doc imported from a file remembers which file and what it
/// looked like — and remembers only THIS read of it. The three columns go
/// into the upsert's SET list plainly, unlike `standing` and `project`, so a
/// re-import with new numbers overwrites them and a re-import carrying none
/// nulls them out. A row left holding a path from an import that happened on
/// another machine would make the freshness check (#789) compare a doc
/// against a file that is not the one it came from.
#[test]
fn memory_import_stores_the_origin_file_and_every_reimport_restates_it() {
    let e = engine();
    let import =
        |doc: Value| call(&e, "memory.import", json!({ "docs": [doc] })).expect("import one doc");
    let origin = |id: &str| {
        let got = call(&e, "memory.get", json!({ "id": id })).expect("read the doc back");
        json!([got["origin_path"], got["origin_mtime"], got["origin_size"]])
    };

    let first = import(json!({
        "title": "A",
        "body": "first body",
        "source": "docs/a.md",
        "origin_path": "/repo/docs/a.md",
        "origin_mtime": 1_757_000_000i64,
        "origin_size": 10i64,
    }));
    let id = first["docs"][0]["id"].as_str().expect("an id").to_string();
    assert_eq!(
        origin(&id),
        json!(["/repo/docs/a.md", 1_757_000_000i64, 10i64]),
        "the import must store all three as given"
    );

    import(json!({
        "title": "A",
        "body": "edited body",
        "source": "docs/a.md",
        "origin_path": "/elsewhere/docs/a.md",
        "origin_mtime": 1_757_009_999i64,
        "origin_size": 11i64,
    }));
    assert_eq!(
        origin(&id),
        json!(["/elsewhere/docs/a.md", 1_757_009_999i64, 11i64]),
        "a re-import describes the file it just read, not the one before it"
    );

    import(json!({ "title": "A", "body": "edited again", "source": "docs/a.md" }));
    assert_eq!(
        origin(&id),
        json!([Value::Null, Value::Null, Value::Null]),
        "a re-import that names no origin must leave none behind"
    );
}

/// #788/D180: `memory.add` has no file behind it, so it leaves the three
/// columns null rather than inventing an origin — and `memory.import` refuses
/// an origin field of the wrong type by naming it, instead of storing a
/// string where a freshness check will later expect a number.
#[test]
fn memory_add_never_sets_an_origin_and_a_wrong_typed_one_is_refused() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "no file behind it", "source": "x.md" }),
    )
    .expect("add a doc");
    let got = call(&e, "memory.get", json!({ "id": added["id"] })).expect("read it back");
    for key in ["origin_path", "origin_mtime", "origin_size"] {
        // Present and null, not absent: `Value::Null` is also what indexing a
        // key that was never emitted answers, so the presence is the claim.
        assert_eq!(
            got.get(key),
            Some(&Value::Null),
            "{key} on a hand-written doc: {got}"
        );
    }

    for (key, bad, expected) in [
        ("origin_path", json!(7), "a string"),
        ("origin_mtime", json!("yesterday"), "an integer"),
        ("origin_size", json!("10"), "an integer"),
    ] {
        let mut doc = json!({ "title": "A", "body": "b", "source": "docs/a.md" });
        doc[key] = bad;
        let err = call(&e, "memory.import", json!({ "docs": [doc] }))
            .expect_err("a wrong-typed origin field is a bad request");
        assert_eq!(err.code, ErrorCode::BadRequest, "{key}: {err:?}");
        // The type, not just the key: an "unknown field" refusal also names
        // the key, and a build that had never heard of `origin_mtime` would
        // otherwise pass this as if it were validating the value.
        assert!(
            err.message.contains(key) && err.message.contains(expected),
            "the refusal must say `{key}` must be {expected}: {}",
            err.message
        );
    }
}

/// #972/D203: two clones whose directories share a name compute the same
/// `source`, so the key alone cannot tell them apart. The stored origin can:
/// a doc whose recorded file still exists and is not the file this batch
/// read is somebody else's, and replacing it would destroy it beyond
/// `undo`. The whole batch is refused with `conflict`, naming the doc, its
/// source and both files, and nothing in it is written.
#[test]
fn memory_import_refuses_to_replace_a_doc_read_from_a_different_file() {
    let fx = OriginFixture::new("guard");
    let mine = fx.write("a.md", "# Mine\n\nmine body");
    let theirs = fx.write("b.md", "# Theirs\n\ntheirs body");
    let e = engine();
    let mut first = fx.doc(&mine);
    first["source"] = json!("clouter/README.md");
    let stored = call(&e, "memory.import", json!({ "docs": [first] })).expect("first import");
    let id = stored["docs"][0]["id"].as_str().unwrap().to_string();

    let mut other = fx.doc(&theirs);
    other["source"] = json!("clouter/README.md");
    let mut fresh = fx.doc(&theirs);
    fresh["source"] = json!("clouter/NEW.md");
    let err = call(&e, "memory.import", json!({ "docs": [fresh, other] }))
        .expect_err("a replace from a different file must be refused");
    assert_eq!(err.code, ErrorCode::Conflict, "{err:?}");
    for part in [
        id.as_str(),
        "clouter/README.md",
        &mine.to_string_lossy(),
        &theirs.to_string_lossy(),
    ] {
        assert!(
            err.message.contains(part),
            "missing {part}: {}",
            err.message
        );
    }

    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["title"], "Mine", "the existing doc must be untouched");
    let all = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        all["count"], 1,
        "nothing from the refused batch lands: {all}"
    );
}

/// #972/D203: the guard needs BOTH origins. A legacy row with no recorded
/// file, a re-import that names none, and a recorded file that no longer
/// exists on this machine (a moved repo, a store synced from another
/// machine) all replace as before.
#[test]
fn memory_import_replaces_when_either_origin_is_unknown_or_the_old_file_is_gone() {
    let fx = OriginFixture::new("guard-unknown");
    let a = fx.write("a.md", "# A\n\nbody");
    let e = engine();
    let import = |doc: Value| call(&e, "memory.import", json!({ "docs": [doc] }));

    import(json!({ "title": "Legacy", "body": "no file", "source": "k.md" })).unwrap();
    let mut with_origin = fx.doc(&a);
    with_origin["source"] = json!("k.md");
    let out = import(with_origin).expect("a legacy row has no origin to disagree with");
    assert_eq!(out["replaced"], 1);

    let out = import(json!({ "title": "No origin", "body": "x", "source": "k.md" }))
        .expect("an incoming doc with no origin is not guarded");
    assert_eq!(out["replaced"], 1);

    import(json!({
        "title": "Gone", "body": "x", "source": "k.md",
        "origin_path": fx.dir.join("deleted.md").to_string_lossy(),
    }))
    .unwrap();
    let mut again = fx.doc(&a);
    again["source"] = json!("k.md");
    let out = import(again).expect("a recorded file that is gone is not a competing file");
    assert_eq!(out["replaced"], 1);
}

/// #972/D203 review: `Path::exists` answers `false` on a metadata error, so a
/// stored file that is present but unreadable — a directory whose mode shut
/// this user out — read as "gone" and let the replace overwrite its doc. An
/// error is not an absence: the guard refuses, and the stored doc stays.
#[cfg(unix)]
#[test]
fn memory_import_refuses_a_replace_when_the_stored_file_cannot_be_checked() {
    use std::os::unix::fs::PermissionsExt;
    let fx = OriginFixture::new("guard-unreadable");
    let locked = fx.dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    let mine = locked.join("a.md");
    std::fs::write(&mine, "# Mine\n\nmine body").unwrap();
    let theirs = fx.write("b.md", "# Theirs\n\ntheirs body");
    let e = engine();
    let mut first = fx.doc(&mine);
    first["source"] = json!("clouter/README.md");
    let id = call(&e, "memory.import", json!({ "docs": [first] })).expect("first import")["docs"]
        [0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads through any mode: there is no error to provoke then.
    let provoked = mine.try_exists().is_err();
    let mut other = fx.doc(&theirs);
    other["source"] = json!("clouter/README.md");
    let out = call(&e, "memory.import", json!({ "docs": [other] }));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !provoked {
        return;
    }

    let err = out.expect_err("an unreadable stored file must not be overwritten");
    assert_eq!(err.code, ErrorCode::BadRequest, "{err:?}");
    assert!(err.message.contains(&id), "{}", err.message);
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["title"], "Mine", "the existing doc must be untouched");
}

/// #972/D203 review: a linked worktree shares its main checkout's keys, so
/// importing the same file from it replaces the main checkout's doc. Both
/// files exist and their paths differ, but they resolve to one git common
/// dir — one repository — so the guard lets it through. Laid out by hand
/// (a `.git` file naming a gitdir whose `commondir` leads back), as
/// `import_source`'s own worktree test does.
#[test]
fn memory_import_replaces_a_main_checkout_doc_from_its_linked_worktree() {
    let fx = OriginFixture::new("guard-worktree");
    let base = std::fs::canonicalize(&fx.dir).unwrap();
    let main = base.join("clouter");
    let gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let wt = base.join("clouter-wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let from_main = main.join("README.md");
    std::fs::write(&from_main, "# Main\n\nmain body").unwrap();
    let from_wt = wt.join("README.md");
    std::fs::write(&from_wt, "# Worktree\n\nworktree body").unwrap();

    let e = engine();
    let mut first = fx.doc(&from_main);
    first["source"] = json!("clouter/README.md");
    call(&e, "memory.import", json!({ "docs": [first] })).expect("main checkout import");
    let mut second = fx.doc(&from_wt);
    second["source"] = json!("clouter/README.md");
    let out = call(&e, "memory.import", json!({ "docs": [second] }))
        .expect("a worktree of the same repository replaces its doc");
    assert_eq!(out["replaced"], 1, "{out}");
}

/// #972/D203 review: the worktree allowance is one repository, not one
/// directory name. Two independent clones both called `clouter` each carry
/// their own `.git`, so a replace across them is still refused.
#[test]
fn memory_import_still_refuses_a_replace_across_two_clones_of_one_name() {
    let fx = OriginFixture::new("guard-clones");
    let base = std::fs::canonicalize(&fx.dir).unwrap();
    let mut files = Vec::new();
    for parent in ["one", "two"] {
        let repo = base.join(parent).join("clouter");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let file = repo.join("README.md");
        std::fs::write(&file, format!("# {parent}\n\nbody")).unwrap();
        files.push(file);
    }

    let e = engine();
    let mut first = fx.doc(&files[0]);
    first["source"] = json!("clouter/README.md");
    call(&e, "memory.import", json!({ "docs": [first] })).expect("first clone import");
    let mut second = fx.doc(&files[1]);
    second["source"] = json!("clouter/README.md");
    let err = call(&e, "memory.import", json!({ "docs": [second] }))
        .expect_err("two clones under one name are two repositories");
    assert_eq!(err.code, ErrorCode::Conflict, "{err:?}");
}
