//! What a search reads and when: one snapshot for its lists and rows, and files
//! only after it. The hooks the production code calls under `cfg(test)` are here.

use super::hit_rows::chunk_snippet;
use super::origin_check::DocFile;
use super::*;

thread_local! {
    /// Run once between a search's lexical ranking and its page reads:
    /// where a test puts the concurrent write #93's snapshot must not see.
    static AFTER_LEXICAL_RANK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// `search_fused`'s call into [`AFTER_LEXICAL_RANK`].
pub(super) fn after_lexical_rank() {
    if let Some(between) = AFTER_LEXICAL_RANK.with(|h| h.borrow_mut().take()) {
        between();
    }
}

thread_local! {
    /// Whether the connection was outside any transaction each time
    /// `check_page_files` went to a file, while a test is watching.
    static ORIGIN_READS: std::cell::RefCell<Option<Vec<bool>>> =
        const { std::cell::RefCell::new(None) };
}

/// `check_page_files`'s call: note whether `conn` held a transaction.
pub(super) fn origin_read(conn: &rusqlite::Connection) {
    ORIGIN_READS.with(|r| {
        if let Some(reads) = r.borrow_mut().as_mut() {
            reads.push(conn.is_autocommit());
        }
    });
}

thread_local! {
    /// The bytes each search staged for its page's file checks.
    static STAGED: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `check_page_files`'s call: note how many bytes its inputs hold.
pub(super) fn staged(files: &[(usize, DocFile)]) {
    let bytes = files
        .iter()
        .map(|(_, f)| {
            let origin = f.origin.as_ref().map_or(0, |o| o.path.len() + 24);
            let refs = f.refs.as_ref().map_or(0, |(doc, project)| {
                let cited: usize = doc
                    .refs
                    .iter()
                    .map(|r| r.path.len() + r.symbol.as_ref().map_or(0, String::len))
                    .sum();
                cited
                    + doc.repo.as_ref().map_or(0, String::len)
                    + project.as_ref().map_or(0, String::len)
            });
            origin + refs
        })
        .sum();
    STAGED.with(|s| s.borrow_mut().push(bytes));
}

/// A directory for one test's store and files, removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(label: &str) -> Scratch {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tasqx-memory-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn db(&self) -> String {
        self.0.join("tasks.db").to_str().unwrap().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_chunk_snippet_is_cut_like_an_fts5_one() {
    let long = "one two three four five six seven eight nine ten eleven twelve thirteen";
    assert_eq!(
        chunk_snippet(vectors::Kind::Annotation, "", 0, long),
        "one two three four five six seven eight nine ten eleven twelve…"
    );
    assert_eq!(
        chunk_snippet(vectors::Kind::Annotation, "", 2, "short\n\ntext"),
        "…short text",
        "a later chunk is text left out before it"
    );
    assert_eq!(
        chunk_snippet(vectors::Kind::Doc, "Title", 0, "Title\n\nthe body"),
        "the body",
        "the title the hit already carries is not repeated"
    );
    assert_eq!(
        chunk_snippet(vectors::Kind::Doc, "Title", 0, "Title"),
        "Title",
        "a doc with no body is its title"
    );
}

/// #93: a standalone search ranked its lexical hits in one snapshot and
/// read the page in another. A non-merge `store.import` landing between
/// them deletes a task's annotations and inserts them again, so a match
/// moves to a new full-text rowid under the same id and text; the page
/// read by the old rowid then found nothing, and the hit went out with an
/// empty snippet. Ranking and page now share one deferred snapshot.
#[test]
fn a_reimport_between_the_lexical_rank_and_the_page_keeps_the_hits_snippet() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "tasqx-memory-snapshot-{}-{}.db",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let db = path.to_str().expect("UTF-8 temp path").to_string();
    let e = crate::Engine::open(&db).expect("open");
    let first = e.task_add(&json!({ "title": "first" })).unwrap()["short_id"].clone();
    e.annotation_add(&json!({ "ref": first, "body": "the quokka ledger moved" }))
        .unwrap();
    // A later row, so the reinserted note cannot take its old rowid back.
    let second = e.task_add(&json!({ "title": "second" })).unwrap()["short_id"].clone();
    e.annotation_add(&json!({ "ref": second, "body": "an unrelated note" }))
        .unwrap();
    let rowid = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT rowid FROM annotations WHERE body LIKE '%quokka%'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    let before = rowid(&e.conn);
    let payload = e.store_export(&json!({})).expect("export");
    let writer_db = db.clone();
    AFTER_LEXICAL_RANK.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            let other = crate::Engine::open(&writer_db).expect("open a second engine");
            other.store_import(&payload).expect("a non-merge import");
        }));
    });

    let out = e
        .memory_search(&json!({ "query": "quokka", "mode": "lexical" }))
        .expect("search");

    assert_ne!(
        rowid(&e.conn),
        before,
        "precondition: the import moved the note to a new rowid"
    );
    assert_eq!(out["count"], 1, "{out}");
    let hit = &out["hits"][0];
    assert_eq!(hit["via"], "lexical", "{out}");
    assert!(
        hit["snippet"]
            .as_str()
            .unwrap_or_default()
            .contains("quokka"),
        "the page must be read in the snapshot the rank ran in: {out}"
    );
    drop(e);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// #93 review: `stale_refs` read the page's docs again after the search's
/// snapshot closed, so an update landing in between paired the old
/// snippet with refs checked against the new body. The refs are now
/// taken from the rows the page itself read.
#[test]
fn stale_refs_are_checked_against_the_body_the_page_was_read_from() {
    let dir = Scratch::new("stale-refs-snapshot");
    let root = dir.0.join("snapproj");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/live.rs"), "pub fn kept() {}").unwrap();
    let e = crate::Engine::open(&dir.db()).expect("open");
    e.project_create(&json!({ "name": "snapproj" })).unwrap();
    let id = e
        .memory_add(&json!({
            "title": "zebra ruling",
            "body": "zebra lives in `src/gone.rs`",
            "project": "snapproj",
        }))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let db = dir.db();
    AFTER_LEXICAL_RANK.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            let other = crate::Engine::open(&db).expect("open a second engine");
            other
                .memory_update(&json!({ "id": id, "body": "zebra lives in `src/live.rs`" }))
                .expect("update the doc");
        }));
    });

    let out = e
        .memory_search(&json!({
            "query": "zebra",
            "mode": "lexical",
            "workdir": root.to_str().unwrap(),
        }))
        .expect("search");

    let hit = &out["hits"][0];
    assert!(
        hit["snippet"].as_str().unwrap_or_default().contains("gone"),
        "precondition: the page was read before the update: {out}"
    );
    assert_eq!(hit["stale_refs"], json!(["src/gone.rs"]), "{out}");
}

/// #93 review: a doc hit's `stale` compares its origin file, a metadata
/// read and maybe a whole-file read per doc on the page. Run inside the
/// search's snapshot, a slow path kept the WAL read mark pinned past the
/// SQL; they now run once the snapshot is released.
#[test]
fn a_search_reads_origin_files_only_after_its_snapshot_is_released() {
    let dir = Scratch::new("origin-after-snapshot");
    let file = dir.0.join("ruling.md");
    std::fs::write(&file, "# Okapi ruling\n\nokapi grazes here").unwrap();
    let e = crate::Engine::open(&dir.db()).expect("open");
    e.memory_import(&json!({ "docs": [{
        "title": "Okapi ruling",
        "body": "# Okapi ruling\n\nokapi grazes here",
        "origin_path": file.to_str().unwrap(),
    }] }))
    .expect("import");
    ORIGIN_READS.with(|r| *r.borrow_mut() = Some(Vec::new()));

    let out = e
        .memory_search(&json!({ "query": "okapi", "mode": "lexical" }))
        .expect("search");

    let reads = ORIGIN_READS.with(|r| r.borrow_mut().take()).unwrap();
    assert_eq!(out["hits"][0]["stale"], json!(false), "{out}");
    assert!(!reads.is_empty(), "the hit's origin was compared: {out}");
    assert!(
        reads.iter().all(|outside| *outside),
        "an origin file was read inside the search's snapshot: {reads:?}"
    );
}

/// #93 review round 2: a doc hit kept its whole body staged until the
/// snapshot closed, file check or not, so a page of 20,000 32 KiB docs
/// held about 625 MiB. Only what a check needs is staged now: an origin
/// doc's path, stamps and fingerprint, and with `workdir` its parsed refs.
#[test]
fn a_docs_heavy_page_stages_only_what_its_file_checks_need() {
    let dir = Scratch::new("staged-bytes");
    let root = dir.0.join("kuduproj");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let e = crate::Engine::open(&dir.db()).expect("open");
    e.project_create(&json!({ "name": "kuduproj" })).unwrap();
    let filler = "padding ".repeat(4 * 1024);
    let body = |i: usize| format!("# Kudu {i}\n\nkudu cites `src/gone.rs`. {filler}");
    let mut imported = Vec::new();
    for i in 0..20 {
        e.memory_add(
            &json!({ "title": format!("Kudu {i}"), "body": body(i), "project": "kuduproj" }),
        )
        .unwrap();
        let file = dir.0.join(format!("kudu-{i}.md"));
        std::fs::write(&file, body(100 + i)).unwrap();
        imported.push(json!({
            "title": format!("Kudu {}", 100 + i),
            "body": body(100 + i),
            "origin_path": file.to_str().unwrap(),
        }));
    }
    e.memory_import(&json!({ "docs": imported, "project": "kuduproj" }))
        .expect("import");
    let search = |workdir: Option<&std::path::Path>| {
        let mut p = json!({ "query": "kudu", "mode": "lexical", "limit": 40 });
        if let Some(wd) = workdir {
            p["workdir"] = json!(wd.to_str().unwrap());
        }
        STAGED.with(|s| s.borrow_mut().clear());
        let out = e.memory_search(&p).expect("search");
        let staged: usize = STAGED.with(|s| s.borrow().iter().sum());
        (out, staged)
    };

    let (plain, staged_plain) = search(None);
    let (refs, staged_refs) = search(Some(&root));

    for out in [&plain, &refs] {
        assert_eq!(out["count"], 40, "{out}");
        let hits = out["hits"].as_array().unwrap();
        let stale: Vec<&Value> = hits.iter().map(|h| &h["stale"]).collect();
        assert_eq!(
            stale.iter().filter(|s| ***s == json!(false)).count(),
            20,
            "{out}"
        );
        assert_eq!(stale.iter().filter(|s| s.is_null()).count(), 20, "{out}");
    }
    for hit in refs["hits"].as_array().unwrap() {
        assert_eq!(hit["stale_refs"], json!(["src/gone.rs"]), "{hit}");
    }
    eprintln!("staged bytes: {staged_plain} without workdir, {staged_refs} with");
    // Each body is over 32 KiB; what a check needs is well under 1 KiB.
    assert!(
        staged_plain < 20 * 1024,
        "no workdir: {staged_plain} bytes staged"
    );
    assert!(
        staged_refs < 40 * 1024,
        "workdir: {staged_refs} bytes staged"
    );
}
