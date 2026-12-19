//! `memory.search` and `task.brief` answer the same on a fixture store
//! however the meaning index reached its copy (task #14).
//!
//! The store is the memory-eval corpus (`fixtures/memory-eval.json`) in a
//! file, plus the edge cases the index's SQL once filtered by joining:
//! a removed note, a note whose task row is gone, a doc with no known token,
//! and stored vectors for an owner that does not exist, for a removed note,
//! and under another model.
//!
//! Every corpus query runs in each mode, a dozen of them across scope,
//! project, source prefix, floor and limit, and every task is briefed.
//! Each answer, with ids mapped back to corpus keys and clock fields
//! dropped, is digested and compared with
//! `fixtures/memory-search-equivalence.json`, recorded on the code before
//! task #14. It is compared three times: on the engine that embedded the
//! store, on a new engine that loads the stored vectors, and on that engine
//! again after a change memory sees moved the generation and left the
//! answer as it was.
//!
//! After a deliberate change to what search returns, re-record with
//! `TASQX_EQUIV_BLESS=1` and say in the commit why the answers moved.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use common::ok;
use serde_json::{json, Value};
use tasqx_core::Engine;

const CORPUS: &str = include_str!("fixtures/memory-eval.json");
const GOLDEN: &str = include_str!("fixtures/memory-search-equivalence.json");
const GOLDEN_PATH: &str = "tests/fixtures/memory-search-equivalence.json";

/// Tasks cannot be unscoped; the corpus's unscoped tasks land here.
const UNSCOPED_TASK_PROJECT: &str = "team";

/// How many corpus queries also run across the variant parameters.
const VARIANT_QUERIES: usize = 12;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("tasqx-search-equivalence-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn db(&self) -> String {
        self.0.join("tasks.db").to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Loads the corpus as `memory_eval.rs` does; returns tasqx id -> key, and
/// every task's short id.
fn load(e: &Engine, corpus: &Value) -> (HashMap<String, String>, Vec<i64>) {
    let mut id2key = HashMap::new();
    let mut projects: Vec<&str> = corpus["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    projects.push(UNSCOPED_TASK_PROJECT);
    for name in projects {
        ok(e, "project.create", json!({ "name": name }));
    }
    let mut by_project: Vec<(Option<&str>, Vec<Value>)> = Vec::new();
    for d in corpus["docs"].as_array().unwrap() {
        let project = d["project"].as_str();
        let doc = json!({ "title": d["title"], "body": d["body"], "source": d["key"] });
        match by_project.iter_mut().find(|(p, _)| *p == project) {
            Some((_, docs)) => docs.push(doc),
            None => by_project.push((project, vec![doc])),
        }
    }
    for (project, docs) in by_project {
        let mut params = json!({ "docs": docs });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        let res = ok(e, "memory.import", params);
        for row in res["docs"].as_array().unwrap() {
            id2key.insert(
                row["id"].as_str().unwrap().to_string(),
                row["source"].as_str().unwrap().to_string(),
            );
        }
    }
    let mut tasks = Vec::new();
    for t in corpus["tasks"].as_array().unwrap() {
        let project = t["project"].as_str().unwrap_or(UNSCOPED_TASK_PROJECT);
        let res = ok(
            e,
            "task.add",
            json!({ "title": t["title"], "project": project }),
        );
        let short = res["short_id"].as_i64().unwrap();
        id2key.insert(
            res["id"].as_str().unwrap().to_string(),
            t["key"].as_str().unwrap().to_string(),
        );
        tasks.push(short);
        for a in t["annotations"].as_array().unwrap() {
            let r = ok(
                e,
                "annotation.add",
                json!({ "ref": short.to_string(), "body": a["body"] }),
            );
            id2key.insert(
                r["annotation"]["id"].as_str().unwrap().to_string(),
                a["key"].as_str().unwrap().to_string(),
            );
        }
    }
    (id2key, tasks)
}

/// The edge cases the joins in the index's SQL used to decide, added
/// before the first search.
fn add_edge_cases(e: &Engine, id2key: &mut HashMap<String, String>, first_task: i64) {
    // A removed note: never embedded, never found.
    let r = ok(
        e,
        "annotation.add",
        json!({ "ref": first_task.to_string(),
                "body": "Removed: the refresh token race was a cache latency regression." }),
    );
    let removed = r["annotation"]["id"].as_str().unwrap().to_string();
    ok(
        e,
        "annotation.remove",
        json!({ "ref": first_task.to_string(), "annotation_id": removed }),
    );
    id2key.insert(removed, "removed-note".into());
    // A note whose task row does not exist: no surface joins it to a task,
    // so nothing finds it.
    e.conn()
        .execute(
            "INSERT INTO annotations (id, task_id, body, created) VALUES \
             ('00000000-0000-7000-8000-00000000a001', '00000000-0000-7000-8000-00000000f001', \
              'Orphaned: token refresh races and cache latency in the deploy pipeline.', \
              '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    id2key.insert(
        "00000000-0000-7000-8000-00000000a001".into(),
        "orphan-note".into(),
    );
    // A doc with no token the model knows: one sentinel row.
    let d = ok(
        e,
        "memory.add",
        json!({ "title": "zzqv", "body": "qqxz vvkj" }),
    );
    id2key.insert(d["id"].as_str().unwrap().to_string(), "unknown-doc".into());
}

/// Vector rows no answer may read, written behind the index's back after
/// the first engine stored the real ones: an owner that does not exist,
/// a removed note, and another model.
fn add_stray_vectors(e: &Engine, removed_note: &str) {
    let conn = e.conn();
    let (model, blob): (String, Vec<u8>) = conn
        .query_row(
            "SELECT model, vec FROM memory_vectors WHERE vec IS NOT NULL LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    for (kind, owner, m) in [
        (
            "doc",
            "00000000-0000-7000-8000-00000000d0ff",
            model.as_str(),
        ),
        (
            "annotation",
            "00000000-0000-7000-8000-00000000a0ff",
            model.as_str(),
        ),
        ("annotation", removed_note, model.as_str()),
        (
            "annotation",
            "00000000-0000-7000-8000-00000000a001",
            model.as_str(),
        ),
        (
            "doc",
            "00000000-0000-7000-8000-00000000d0fe",
            "some-other-model",
        ),
    ] {
        conn.execute(
            "INSERT OR IGNORE INTO memory_vectors (kind, owner_id, model, chunk, vec) \
             VALUES (?1, ?2, ?3, 0, ?4)",
            rusqlite::params![kind, owner, m, blob],
        )
        .unwrap();
    }
}

/// `v` with every known id replaced by its key and the clock's fields
/// dropped.
fn normalize(v: &Value, id2key: &HashMap<String, String>) -> Value {
    match v {
        Value::String(s) => match id2key.get(s) {
            Some(k) => json!(k),
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| normalize(x, id2key)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "modified" | "created" | "elapsed_ms"))
                .map(|(k, x)| (k.clone(), normalize(x, id2key)))
                .collect(),
        ),
        _ => v.clone(),
    }
}

/// FNV-1a, 64 bits: a digest that needs no dependency.
fn digest(v: &Value) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in v.to_string().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Every case: its label and the call that answers it.
fn cases(corpus: &Value, tasks: &[i64]) -> Vec<(String, &'static str, Value)> {
    let queries: Vec<&str> = corpus["queries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["q"].as_str().unwrap())
        .collect();
    let mut out = Vec::new();
    for (i, q) in queries.iter().enumerate() {
        for mode in ["hybrid", "semantic", "lexical"] {
            out.push((
                format!("q{i} {mode}"),
                "memory.search",
                json!({ "query": q, "mode": mode, "limit": 5 }),
            ));
        }
    }
    let variants = [
        ("docs", json!({ "scope": "docs" })),
        ("annotations", json!({ "scope": "annotations" })),
        ("project", json!({ "project": "api" })),
        (
            "project+unscoped",
            json!({ "project": "api", "include_unscoped": true }),
        ),
        ("prefix", json!({ "source_prefix": "d1" })),
        ("floor", json!({ "min_similarity": 0.45 })),
        ("deep", json!({ "limit": 40 })),
    ];
    for (i, q) in queries.iter().take(VARIANT_QUERIES).enumerate() {
        for (label, extra) in &variants {
            let mut p = json!({ "query": q, "limit": 10 });
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            out.push((format!("q{i} {label}"), "memory.search", p));
        }
    }
    for t in tasks {
        out.push((
            format!("brief {t}"),
            "task.brief",
            json!({ "ref": t.to_string() }),
        ));
    }
    out
}

fn answers(
    e: &Engine,
    cases: &[(String, &'static str, Value)],
    id2key: &HashMap<String, String>,
) -> BTreeMap<String, (String, Value)> {
    cases
        .iter()
        .map(|(label, method, params)| {
            let mut res = ok(e, method, params.clone());
            if *method == "task.brief" {
                res = res["memory"].clone();
            }
            let n = normalize(&res, id2key);
            (label.clone(), (digest(&n), n))
        })
        .collect()
}

fn check(state: &str, got: &BTreeMap<String, (String, Value)>, golden: &BTreeMap<String, String>) {
    assert_eq!(
        got.len(),
        golden.len(),
        "{state}: the cases moved; re-record with TASQX_EQUIV_BLESS=1"
    );
    let differing: Vec<&String> = got
        .iter()
        .filter(|(label, (d, _))| golden.get(*label) != Some(d))
        .map(|(label, _)| label)
        .collect();
    if let Some(first) = differing.first() {
        panic!(
            "{state}: {} of {} answers differ from the recorded ones, first `{first}`:\n{:#}",
            differing.len(),
            got.len(),
            got[*first].1
        );
    }
}

#[test]
fn search_and_brief_answer_the_same_whichever_way_the_index_was_read() {
    let corpus: Value = serde_json::from_str(CORPUS).unwrap();
    let scratch = Scratch::new();
    let db = scratch.db();

    let first = Engine::open(&db).unwrap();
    let (mut id2key, tasks) = load(&first, &corpus);
    add_edge_cases(&first, &mut id2key, tasks[0]);
    let removed_note = id2key
        .iter()
        .find(|(_, k)| *k == "removed-note")
        .map(|(id, _)| id.clone())
        .unwrap();
    let cases = cases(&corpus, &tasks);

    // The engine that embeds the store, on its first and later searches.
    let embedded = answers(&first, &cases, &id2key);
    if std::env::var_os("TASQX_EQUIV_BLESS").is_some() {
        let golden: BTreeMap<&String, &String> =
            embedded.iter().map(|(k, (d, _))| (k, d)).collect();
        std::fs::write(
            GOLDEN_PATH,
            serde_json::to_string_pretty(&golden).unwrap() + "\n",
        )
        .unwrap();
    }
    let golden: BTreeMap<String, String> = serde_json::from_str(GOLDEN).unwrap();
    check("the engine that embedded", &embedded, &golden);
    add_stray_vectors(&first, &removed_note);
    drop(first);

    // A new engine reads what the first one stored.
    let second = Engine::open(&db).unwrap();
    check("a new engine", &answers(&second, &cases, &id2key), &golden);

    // A change memory sees, undone: the generation moves, the answer not.
    let unknown = id2key
        .iter()
        .find(|(_, k)| *k == "unknown-doc")
        .map(|(id, _)| id.clone())
        .unwrap();
    for body in ["qqxz vvkj wwpf", "qqxz vvkj"] {
        ok(
            &second,
            "memory.update",
            json!({ "id": unknown, "body": body }),
        );
    }
    check(
        "after the generation moved",
        &answers(&second, &cases, &id2key),
        &golden,
    );
}
