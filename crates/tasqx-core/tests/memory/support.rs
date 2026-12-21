//! What more than one memory test module needs: a search and its hits, a store
//! searched by meaning, the index's own integrity check, and a file on disk that
//! a doc was imported from.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::Engine;

/// FTS5's own external-content audit: `integrity-check` with `rank = 1`
/// compares the index against the content table (here the `docs_search`
/// view / `annotations`) and raises SQLITE_CORRUPT on any disagreement —
/// every trigger half at once, including the insert halves. Without the
/// rank argument it only checks the index's internal structure and passes
/// silently over a stale entry.
pub(super) fn assert_fts_intact(e: &Engine) {
    for table in ["docs_fts", "annotations_fts"] {
        let sql = format!("INSERT INTO {table}({table}, rank) VALUES ('integrity-check', 1)");
        e.conn()
            .execute(&sql, [])
            .unwrap_or_else(|err| panic!("{table} disagrees with its content table: {err}"));
    }
}

pub(super) fn hit_titles(v: &Value) -> Vec<String> {
    let mut s: Vec<String> = v["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .map(|h| h["title"].as_str().expect("title").to_string())
        .collect();
    s.sort();
    s
}

/// A scratch directory of markdown files, and the docs they import as.
///
/// Every refresh test needs the same three steps — write files, import them
/// with the origin metadata the CLI's importer would send (D180), then change
/// something on disk — and the metadata is the half that is easy to get
/// subtly wrong in each test separately.
pub(super) struct OriginFixture {
    pub(super) dir: std::path::PathBuf,
}

impl OriginFixture {
    pub(super) fn new(name: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tasqx-refresh-{name}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Self { dir }
    }

    pub(super) fn write(&self, name: &str, text: &str) -> std::path::PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, text).expect("write a doc file");
        path
    }

    /// One `memory.import` entry for `path`, exactly as the CLI's importer
    /// builds it: title and body off the file, `source` the repo-relative
    /// spelling, and all three origin columns from this read of it.
    pub(super) fn doc(&self, path: &std::path::Path) -> Value {
        let text = std::fs::read_to_string(path).expect("read the file back");
        let title = text
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .expect("the fixture files all open with a heading");
        let meta = std::fs::metadata(path).expect("metadata");
        json!({
            "title": title,
            "body": text,
            "source": format!("docs/{}", path.file_name().unwrap().to_string_lossy()),
            "origin_path": path.to_string_lossy(),
            "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).expect("an mtime"),
            "origin_size": meta.len(),
        })
    }
}

impl Drop for OriginFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The doc's `(rev, body, origin_mtime, origin_size)`, as the store holds it.
pub(super) fn doc_state(e: &Engine, id: &str) -> Value {
    let got = call(e, "memory.get", json!({ "id": id })).expect("read the doc back");
    json!([
        got["_rev"],
        got["body"],
        got["origin_mtime"],
        got["origin_size"]
    ])
}

/// A store whose entries share no word with the queries run on it, so a hit
/// on them can only have come from meaning.
pub(super) fn meaning_store() -> Engine {
    let e = engine();
    for (title, body) in [
        ("incident log", "login errors after the SSO change"),
        (
            "kitchen",
            "coffee machine on the third floor is broken again",
        ),
        ("finance", "the quarterly budget review moved to thursday"),
        ("rulings", "D41 rules out embeddings for memory search"),
    ] {
        e.memory_add(&json!({ "title": title, "body": body }))
            .expect("doc");
    }
    e
}

pub(super) fn search(e: &Engine, params: Value) -> Value {
    call(e, "memory.search", params).expect("memory.search")
}

pub(super) fn hits(v: &Value) -> &Vec<Value> {
    v["hits"].as_array().expect("hits")
}
