//! The stores and the lookups the index tests share.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use super::super::rank::{Kind, SemanticFilter};
use crate::embed::MODEL_ID;
use crate::Engine;

pub(super) const GIRAFFE: &str = "Giraffes graze on acacia leaves across the open savanna.";

pub(super) const VOLCANO: &str = "Volcanic eruptions pour molten lava over the island's slopes.";

pub(super) const ORCHARD: &str = "Apple orchards bloom in spring and are harvested in autumn.";

/// A directory under the system temp dir, removed on drop, holding one
/// store file: the tests that need two connections on one database.
pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new(tag: &str) -> Scratch {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tasqx-vectors-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    pub(super) fn db(&self) -> String {
        self.0.join("tasks.db").to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Everything, with a floor only the text itself (or a near copy) clears.
pub(super) fn everything() -> SemanticFilter<'static> {
    SemanticFilter {
        scope: "all",
        project: None,
        include_unscoped: false,
        exclude_task: None,
        doc_ids: None,
        min_similarity: 0.95,
        depth: 1000,
    }
}

/// The entries `query` finds at [`everything`]'s floor.
pub(super) fn finds(e: &Engine, query: &str) -> Vec<(Kind, String)> {
    e.semantic_candidates(query, &everything())
        .hits
        .into_iter()
        .map(|h| (h.kind, h.owner_id))
        .collect()
}

pub(super) fn found(e: &Engine, query: &str, kind: Kind, id: &str) -> bool {
    finds(e, query).contains(&(kind, id.to_string()))
}

pub(super) fn rows(conn: &Connection, owner: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM memory_vectors WHERE owner_id = ?1 AND model = ?2",
        params![owner, MODEL_ID],
        |r| r.get(0),
    )
    .unwrap()
}

pub(super) fn id(v: &Value) -> String {
    v["id"].as_str().expect("id").to_string()
}

/// A doc with no stored vector, as `memory.import` or an older binary
/// leaves one: `memory.add` stores its vectors with it (D237), and these
/// tests are about what a search does for a doc without them.
pub(super) fn add_doc(e: &Engine, title: &str, body: &str) -> String {
    let doc = id(&e
        .memory_add(&json!({ "title": title, "body": body }))
        .expect("memory.add"));
    e.conn
        .execute(
            "DELETE FROM memory_vectors WHERE owner_id = ?1",
            params![doc],
        )
        .unwrap();
    doc
}

pub(super) fn add_task(e: &Engine, title: &str) -> String {
    id(&e.task_add(&json!({ "title": title })).expect("task.add"))
}

pub(super) fn add_note(e: &Engine, task: &str, body: &str) -> String {
    e.annotation_add(&json!({ "ref": task, "body": body }))
        .expect("annotation.add");
    note_id(
        &e.task_get(&json!({ "ref": task })).expect("task.get"),
        body,
    )
}

/// The id of the live note with `body` on the task `out` describes.
pub(super) fn note_id(task: &Value, body: &str) -> String {
    task["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .find(|a| a["body"] == body)
        .map(id)
        .unwrap_or_else(|| panic!("no note {body:?} in {task}"))
}

/// Asserts that `new` finds the entry and `old` no longer does.
pub(super) fn moved(e: &Engine, kind: Kind, owner: &str, old: &str, new: &str) {
    assert!(found(e, new, kind, owner), "the new text must find {owner}");
    assert!(
        !found(e, old, kind, owner),
        "the old text must no longer find {owner}"
    );
}
