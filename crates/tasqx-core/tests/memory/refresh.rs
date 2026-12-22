//! `memory.refresh` (#789): a doc whose file changed is read again, one whose file
//! is gone is reported and kept, and a legacy source gets the D203 key (D257).

use crate::common::{call, engine};
use crate::support::{assert_fts_intact, doc_state, OriginFixture};
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

/// #789/D180: the point of recording an origin. A file edited after it was
/// imported is re-read and the doc rewritten in place — same id, new body,
/// `rev` bumped (D143) — and the three origin columns restated from the read
/// that just happened, so the NEXT sweep compares against the bytes now
/// stored instead of refreshing the same doc forever.
#[test]
fn memory_refresh_reimports_a_doc_whose_file_changed_and_restates_its_origin() {
    let e = engine();
    let files = OriginFixture::new("edited");
    let file = files.write("a.md", "# A\n\nbefore");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    std::fs::write(&file, "# A\n\nafter, and longer than before").expect("edit the file");
    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(out["checked"], 1, "{out}");
    assert_eq!(out["unchanged"], 0, "{out}");
    assert_eq!(out["missing"], json!([]), "{out}");
    assert_eq!(
        out["refreshed"],
        json!([{ "id": id, "source": "docs/a.md" }]),
        "the edited doc must be reported by id and source: {out}"
    );

    let after = doc_state(&e, &id);
    assert_eq!(
        after[1], "# A\n\nafter, and longer than before",
        "the body must be the file's current text: {after}"
    );
    assert_eq!(
        after[0].as_i64().unwrap(),
        before[0].as_i64().unwrap() + 1,
        "a refresh is a revision of the same doc (D143): {before} -> {after}"
    );
    let meta = std::fs::metadata(&file).expect("metadata");
    assert_eq!(
        after[3],
        json!(meta.len()),
        "origin_size must describe the bytes just stored: {after}"
    );
    assert_eq!(
        after[2],
        json!(tasqx_core::memory_doc::unix_seconds(&meta).unwrap()),
        "origin_mtime must describe the read that just happened: {after}"
    );
    assert_fts_intact(&e);
}

/// #789: a store nobody's files moved under is a sweep that writes nothing.
/// The `rev` is the assertion that matters — a refresh that rewrote every
/// doc on every run would conflict every `expected_rev` a client holds
/// (D143), and would say `unchanged` while doing it.
#[test]
fn memory_refresh_leaves_an_untouched_file_alone() {
    let e = engine();
    let files = OriginFixture::new("untouched");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        (&out["checked"], &out["unchanged"]),
        (&json!(1), &json!(1)),
        "{out}"
    );
    assert_eq!(out["refreshed"], json!([]), "{out}");
    assert_eq!(doc_state(&e, &id), before, "nothing may have moved");
}

/// #789: a `touch` is not a change. The stored mtime and size are a FAST
/// FILTER, not the answer — every build tool that rewrites a file with the
/// same bytes, every `git checkout` that restores one, moves the mtime — so
/// the bytes decide, and the doc keeps its rev.
#[test]
fn memory_refresh_reads_the_bytes_when_only_the_mtime_moved() {
    let e = engine();
    let files = OriginFixture::new("touched");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    // The same bytes, written again with a stamp an hour on. Set explicitly
    // rather than by re-writing the file, because a second write inside the
    // same second would leave the mtime where it was and the test would pass
    // without the byte compare ever running.
    let touched = std::fs::File::options()
        .write(true)
        .open(&file)
        .expect("open the file");
    touched
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600))
        .expect("move the mtime");
    drop(touched);
    let stored_mtime = before[2].as_i64().expect("an mtime was stored");
    let fresh_mtime =
        tasqx_core::memory_doc::unix_seconds(&std::fs::metadata(&file).expect("metadata"))
            .expect("an mtime");
    assert_ne!(
        stored_mtime, fresh_mtime,
        "the fixture must actually move the mtime, or this test proves nothing"
    );

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(out["unchanged"], 1, "a touch is not a change: {out}");
    assert_eq!(out["refreshed"], json!([]), "{out}");
    assert_eq!(doc_state(&e, &id), before, "nothing may have moved");
}

/// #789: the sweep NEVER deletes. A file that is gone may be on a machine
/// this store was copied off, or behind a volume that is not mounted, so the
/// doc is reported and kept with the text it already had — retiring it stays
/// a human act (`tasqx memory rm`).
#[test]
fn memory_refresh_reports_a_deleted_file_and_keeps_the_doc() {
    let e = engine();
    let files = OriginFixture::new("deleted");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);
    std::fs::remove_file(&file).expect("delete the file");

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        out["missing"],
        json!([{
            "id": id,
            "source": "docs/a.md",
            "origin_path": file.to_string_lossy(),
        }]),
        "a missing file is named with the path that could not be read: {out}"
    );
    assert_eq!(out["checked"], 1, "{out}");
    assert_eq!(
        out["unchanged"], 0,
        "a missing file is not 'unchanged': {out}"
    );
    assert_eq!(
        doc_state(&e, &id),
        before,
        "the doc and its text must survive the file"
    );
}

/// #789: a doc written by `memory.add` has no file behind it (D180), so the
/// sweep must not count it, not report it, and above all not read a NULL
/// `origin_path` as a path it failed to open — which would list every
/// hand-written doc as missing on every run.
#[test]
fn memory_refresh_never_looks_at_a_doc_with_no_origin() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "no file behind it", "source": "x.md" }),
    )
    .expect("add a doc");

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        out,
        json!({ "checked": 0, "refreshed": [], "missing": [], "unchanged": 0,
                "failed": [], "rekeyed": [], "rekey_blocked": [] }),
        "a store of hand-written docs has nothing to refresh: {out}"
    );
}

/// #789: `dry_run` answers exactly what the real sweep would and writes
/// nothing — the point of asking before a store full of documents is
/// rewritten. The doc's `rev` and body are the proof, because a report is
/// cheap to fake and a write is not.
#[test]
fn memory_refresh_dry_run_reports_the_same_answer_and_writes_nothing() {
    let e = engine();
    let files = OriginFixture::new("dry-run");
    let file = files.write("a.md", "# A\n\nbefore");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);
    std::fs::write(&file, "# A\n\nafter, and longer than before").expect("edit the file");

    let dry = call(&e, "memory.refresh", json!({ "dry_run": true })).expect("dry run");
    assert_eq!(
        dry["refreshed"],
        json!([{ "id": id, "source": "docs/a.md" }]),
        "a dry run still names what it would do: {dry}"
    );
    assert_eq!(
        doc_state(&e, &id),
        before,
        "a dry run must not have touched the doc"
    );

    let wet = call(&e, "memory.refresh", json!({})).expect("refresh");
    assert_eq!(
        wet["refreshed"], dry["refreshed"],
        "the real sweep must find exactly what the dry run promised"
    );
    assert_ne!(
        doc_state(&e, &id),
        before,
        "and this one must actually write"
    );
}

// ---- D257: memory.refresh re-keys a legacy source ----------------------------

/// A git repo directory `name` under a scratch dir, holding `README.md`.
fn repo_with_readme(tag: &str, name: &str) -> (OriginFixture, std::path::PathBuf) {
    let files = OriginFixture::new(tag);
    let repo = files.dir.join(name);
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let readme = repo.join("README.md");
    std::fs::write(&readme, "# R\n\nbody").unwrap();
    (files, readme)
}

fn import_with_source(e: &Engine, path: &std::path::Path, source: &str) -> String {
    let meta = std::fs::metadata(path).unwrap();
    let r = call(
        e,
        "memory.import",
        json!({ "docs": [{
            "title": "R", "body": "# R\n\nbody", "source": source,
            "origin_path": std::fs::canonicalize(path).unwrap().to_string_lossy(),
            "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).unwrap(),
            "origin_size": meta.len(),
        }] }),
    )
    .expect("import");
    r["docs"][0]["id"].as_str().unwrap().to_string()
}

#[test]
fn memory_refresh_rekeys_a_bare_legacy_source_to_the_d203_key() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let before = doc_state(&e, &id)[0].as_i64().unwrap();

    let dry = call(&e, "memory.refresh", json!({ "dry_run": true })).unwrap();
    let want = json!([{ "id": id, "from": "README.md", "to": "projx/README.md" }]);
    assert_eq!(dry["rekeyed"], want, "{dry}");
    assert_eq!(dry["rekey_blocked"], json!([]), "{dry}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(
        got["source"], "README.md",
        "a dry run writes nothing: {got}"
    );

    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], want, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "projx/README.md", "{got}");
    assert_eq!(got["_rev"].as_i64().unwrap(), before + 1, "D143: {got}");
    let again = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(again["rekeyed"], json!([]), "settled: {again}");
    assert_fts_intact(&e);
}

#[test]
fn memory_refresh_leaves_a_hand_set_unrelated_source_alone() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-hand", "projx");
    let id = import_with_source(&e, &readme, "notes/readme-copy.md");
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["rekey_blocked"], json!([]), "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "notes/readme-copy.md", "{got}");
}

#[test]
fn memory_refresh_reports_a_held_rekey_target_and_writes_nothing() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-held", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let holder = call(
        &e,
        "memory.add",
        json!({ "title": "other", "body": "x", "source": "projx/README.md" }),
    )
    .unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(
        out["rekey_blocked"],
        json!([{ "id": id, "from": "README.md", "to": "projx/README.md",
                 "held_by": holder["id"] }]),
        "{out}"
    );
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_does_not_rekey_a_doc_whose_file_is_missing() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-missing", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    std::fs::remove_file(&readme).unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["missing"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_reports_no_rekey_for_a_file_that_exists_but_cannot_be_read() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-unreadable", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    // Same size would hit the fast path, so change the length too.
    std::fs::write(&readme, [0xff, 0xfe, 0xfd, 0xfc, 0xfb, 0xfa]).unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["missing"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

/// The fast path (matching mtime and size) never opens the file, so
/// readability has to be probed before a re-key.
#[test]
#[cfg(unix)]
fn memory_refresh_does_not_rekey_a_file_it_cannot_open() {
    use std::os::unix::fs::PermissionsExt;
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-chmod", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    std::fs::set_permissions(&readme, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&readme).is_ok() {
        return; // root ignores the mode
    }
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    std::fs::set_permissions(&readme, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_rekeys_and_rereads_in_one_revision_when_the_file_also_changed() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-edit", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let before = doc_state(&e, &id)[0].as_i64().unwrap();
    std::fs::write(&readme, "# R\n\nbody, edited and longer").unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "projx/README.md", "{got}");
    assert_eq!(got["_rev"].as_i64().unwrap(), before + 1, "{got}");
    assert!(got["body"].as_str().unwrap().contains("edited"), "{got}");
}

/// D357: one doc is refreshed without touching the others, so a person who
/// asks for one file does not get the text of every other one.
#[test]
fn memory_refresh_of_one_doc_leaves_the_others_as_they_are() {
    let e = engine();
    let fx = OriginFixture::new("one");
    let (a, b) = (
        fx.write("a.md", "# A\n\none"),
        fx.write("b.md", "# B\n\none"),
    );
    let docs = json!({ "docs": [fx.doc(&a), fx.doc(&b)] });
    let done = call(&e, "memory.import", docs).unwrap();
    let id = |i: usize| done["docs"][i]["id"].as_str().unwrap().to_string();
    fx.write("a.md", "# A\n\none, edited");
    fx.write("b.md", "# B\n\none, edited");

    let out = call(&e, "memory.refresh", json!({ "id": id(0) })).unwrap();
    assert_eq!(out["checked"], 1, "{out}");
    assert_eq!(out["refreshed"][0]["id"], json!(id(0)));
    assert_eq!(
        doc_state(&e, &id(1))[1],
        "# B\n\none",
        "b was not asked for"
    );
}

#[test]
fn memory_refresh_of_a_doc_without_a_file_or_an_unknown_one_says_so() {
    let e = engine();
    let doc = call(&e, "memory.add", json!({ "title": "t", "body": "b" })).unwrap();
    let own = call(&e, "memory.refresh", json!({ "id": doc["id"] })).unwrap_err();
    assert_eq!(own.code, ErrorCode::BadRequest);
    assert!(own.message.contains("not imported from a file"), "{own}");
    let none = call(
        &e,
        "memory.refresh",
        json!({ "id": "01900000-0000-7000-8000-000000000000" }),
    )
    .unwrap_err();
    assert_eq!(none.code, ErrorCode::NotFound);
}

/// D357: an editor or a sync tool leaves a file empty for a moment. That is no
/// text to replace a doc with: the doc keeps its own, and the file is named.
#[test]
fn a_file_without_text_does_not_empty_its_doc() {
    for text in ["", " \n\t\n", "---\ntitle: gone\n---\n\n"] {
        let e = engine();
        let files = OriginFixture::new("blank");
        let (kept, edited) = (
            files.write("a.md", "# A\n\nkept"),
            files.write("b.md", "# B"),
        );
        let docs = json!([files.doc(&kept), files.doc(&edited)]);
        let done = call(&e, "memory.import", json!({ "docs": docs })).expect("import");
        let id = done["docs"][0]["id"].as_str().unwrap().to_string();
        let before = doc_state(&e, &id);
        std::fs::write(&kept, text).unwrap();
        std::fs::write(&edited, "# B, edited").unwrap();

        for call_params in [json!({ "id": id }), json!({ "dry_run": true }), json!({})] {
            let out = call(&e, "memory.refresh", call_params).expect("refresh");
            let failed = &out["failed"];
            assert_eq!(failed.as_array().map(Vec::len), Some(1), "{text:?}: {out}");
            assert_eq!(failed[0]["id"], json!(id));
            let named = failed[0]["origin_path"].as_str().unwrap();
            assert!(named.ends_with("a.md"), "{named}");
            assert_eq!(failed[0]["reason"], "it has no text");
            assert_eq!(
                (&out["missing"], &out["unchanged"]),
                (&json!([]), &json!(0))
            );
            assert_eq!(doc_state(&e, &id), before, "{text:?} replaced the doc");
        }
        let other = doc_state(&e, done["docs"][1]["id"].as_str().unwrap());
        assert_eq!(
            other[1], "# B, edited",
            "the files beside it are still read"
        );
    }
}
