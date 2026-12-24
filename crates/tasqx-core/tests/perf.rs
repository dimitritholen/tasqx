use tasqx_scratch as _;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rusqlite::params;
use serde_json::{json, Value};
use tasqx_core::embed;
use tasqx_core::engine::task::MAX_TASK_LIST_LIMIT;
use tasqx_core::{dispatch, Engine};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tasqx-perf-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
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
        tasqx_scratch::remove(&self.0);
    }
}

fn ok(e: &Engine, method: &str, params: Value) -> Value {
    dispatch(e, method, &params).unwrap_or_else(|err| panic!("{method} {params}: {err:?}"))
}

#[test]
#[ignore = "manual embedding throughput measurement; run in --release"]
fn embed_throughput() {
    let t = Instant::now();
    let _ = embed::embed("");
    let parse = t.elapsed();
    let chunk = "The release checklist lists every feature flag older than two releases; \
                 a flag is deleted within two releases of reaching one hundred percent, \
                 because forty stale flags made the pricing page untestable and nobody \
                 knew which combinations were live. Ship on Tuesdays unless CI is red.";
    let texts: Vec<String> = (0..1000).map(|i| format!("{chunk} #{i}")).collect();
    let t = Instant::now();
    let n = texts.iter().filter_map(|s| embed::embed(s)).count();
    let took = t.elapsed();
    assert_eq!(n, 1000);
    eprintln!("parse {parse:?}; 1000 chunks of ~50 words in {took:?}");
}

#[test]
#[ignore = "manual 1k/10k task snapshot benchmark; run in --release"]
fn benchmark_task_snapshot_bulk_readers() {
    for task_count in [1_000usize, 10_000] {
        let e = Engine::open_in_memory().unwrap();
        let ids: Vec<String> = (1..=task_count)
            .map(|n| format!("019f7eb6-0000-7000-8000-{n:012x}"))
            .collect();
        let tasks: Vec<Value> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let depends_on = if index > 0 && index % 2 == 1 {
                    vec![ids[index - 1].clone()]
                } else {
                    Vec::new()
                };
                json!({
                    "id": id,
                    "short_id": index + 1,
                    "title": format!("benchmark task {index}"),
                    "tags": ["shared", format!("bucket-{}", index % 10)],
                    "depends_on": depends_on,
                })
            })
            .collect();
        e.store_import(&json!({ "tasks": tasks })).unwrap();

        let started = Instant::now();
        let listed = e.task_list(&json!({ "limit": task_count })).unwrap();
        let list_elapsed = started.elapsed();
        let started = Instant::now();
        let report = e.report_summary(&json!({})).unwrap();
        let report_elapsed = started.elapsed();
        let started = Instant::now();
        let exported = e.store_export(&json!({})).unwrap();
        let export_elapsed = started.elapsed();

        assert_eq!(listed["count"], task_count);
        assert_eq!(report["groups"][0]["count"], task_count);
        assert_eq!(exported["tasks"].as_array().unwrap().len(), task_count);
        eprintln!(
            "{task_count} tasks: list={list_elapsed:?}, report={report_elapsed:?}, export={export_elapsed:?}"
        );
    }
}

#[test]
#[ignore = "manual annotated-store task.list benchmark; run in --release"]
fn benchmark_task_list_on_an_annotated_store() {
    let task_count = 2_000usize;
    let e = Engine::open_in_memory().unwrap();
    let tasks: Vec<Value> = (0..task_count)
        .map(|index| {
            json!({
                "id": format!("019f7eb6-0000-7000-8000-{:012x}", index + 1),
                "short_id": index + 1,
                "title": format!("benchmark task {index}"),
                "tags": ["shared", format!("bucket-{}", index % 10)],
                "annotations": [
                    { "body": "first note on this task", "created": "2026-01-01T00:00:00Z" },
                    { "body": "second note on this task", "created": "2026-01-02T00:00:00Z" },
                ],
            })
        })
        .collect();
    e.store_import(&json!({ "tasks": tasks })).unwrap();

    let mut best = None;
    for _ in 0..5 {
        let started = Instant::now();
        let listed = e.task_list(&json!({ "limit": 12 })).unwrap();
        let elapsed = started.elapsed();
        assert_eq!(listed["count"], 12);
        best = Some(best.map_or(elapsed, |b: Duration| b.min(elapsed)));
    }
    println!("task.list over {task_count} annotated tasks: {best:?} (best of 5)");
}

#[test]
#[ignore = "manual 50k-entry semantic and hybrid memory search benchmark; run in --release"]
fn cost_at_fifty_thousand_entries() {
    let words = [
        "release",
        "deploy",
        "sign-in",
        "token",
        "cache",
        "schema",
        "migration",
        "review",
        "budget",
        "memory",
        "search",
        "index",
        "vector",
        "daemon",
        "socket",
        "timer",
    ];
    let prose = |i: usize, n: usize| -> String {
        let text: Vec<&str> = (0..n)
            .map(|k| words[(i * 7 + k * 13) % words.len()])
            .collect();
        format!("Entry {i}: {}.", text.join(" "))
    };
    let single = |i: usize| (i % 2 == 1, prose(i, 40));
    let sections = |i: usize| {
        (
            false,
            format!(
                "# One\n\n{}\n\n# Two\n\n{}\n\n# Three\n\n{}",
                prose(i, 80),
                prose(i + 1, 80),
                prose(i + 2, 80)
            ),
        )
    };
    measure_memory_search("50,000 single-chunk entries", &single);
    measure_memory_search("50,000 docs of three sections", &sections);
}

fn measure_memory_search(label: &str, make: &dyn Fn(usize) -> (bool, String)) {
    let s = Scratch::new("cost");
    let e = Engine::open(&s.db()).unwrap();
    let tx = e.conn().unchecked_transaction().unwrap();
    tx.execute(
        "INSERT INTO tasks (id, short_id, title, status, created, modified) \
         VALUES ('t', 1000000, 'T', 'pending', 't', 't')",
        [],
    )
    .unwrap();
    for i in 0..50_000usize {
        let (note, text) = make(i);
        if note {
            tx.execute(
                "INSERT INTO annotations (id, task_id, body, created) VALUES (?1, 't', ?2, 't')",
                params![format!("a{i}"), text],
            )
            .unwrap();
        } else {
            tx.execute(
                "INSERT INTO docs (id, title, body, search_body, created, modified) \
                 VALUES (?1, ?2, ?3, ?3, 't', 't')",
                params![format!("d{i}"), format!("Doc {i}"), text],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    let q = "release deploy review budget";
    let semantic = json!({
        "query": q,
        "mode": "semantic",
        "min_similarity": 0.3,
        "limit": 50,
    });
    let chunks: i64 = {
        let t = Instant::now();
        let first = e.memory_search(&semantic).unwrap();
        println!(
            "{label}: first search, embedding everything: {:?}",
            t.elapsed()
        );
        assert!(first["total"].as_u64().unwrap() > 0);
        let warm: Vec<Duration> = (0..5)
            .map(|_| {
                let t = Instant::now();
                e.memory_search(&semantic).unwrap();
                t.elapsed()
            })
            .collect();
        println!("{label}: warm, five runs: {warm:?}");
        let hybrid = json!({ "query": q, "limit": 10 });
        e.memory_search(&hybrid).unwrap();
        let warm: Vec<Duration> = (0..5)
            .map(|_| {
                let t = Instant::now();
                e.memory_search(&hybrid).unwrap();
                t.elapsed()
            })
            .collect();
        println!("{label}: memory.search hybrid, warm, five runs: {warm:?}");
        let rare = json!({ "query": "giraffe savanna acacia", "limit": 10 });
        e.memory_search(&rare).unwrap();
        let warm: Vec<Duration> = (0..5)
            .map(|_| {
                let t = Instant::now();
                e.memory_search(&rare).unwrap();
                t.elapsed()
            })
            .collect();
        println!("{label}: memory.search hybrid, rare words, warm: {warm:?}");
        let t = Instant::now();
        e.task_add(&json!({ "title": "x" })).unwrap();
        e.memory_search(&semantic).unwrap();
        println!("{label}: after a task.add (no reload): {:?}", t.elapsed());
        e.conn()
            .query_row("SELECT COUNT(*) FROM memory_vectors", [], |r| r.get(0))
            .unwrap()
    };
    drop(e);
    let e = Engine::open(&s.db()).unwrap();
    let t = Instant::now();
    e.memory_search(&semantic).unwrap();
    println!(
        "{label}: cold (new engine, {chunks} vectors stored): {:?}",
        t.elapsed()
    );
}

#[test]
#[ignore = "manual 5k open-task similarity latency benchmark; run in --release"]
fn task_add_on_five_thousand_open_tasks_stays_within_its_budget() {
    const AGAIN: &str = "Flaky test: watch reconnect panics after the daemon dies";
    let pairs: Value =
        serde_json::from_str(include_str!("../src/engine/similar/pairs.json")).unwrap();
    let texts: Vec<(String, String)> = pairs["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == "task")
        .map(|p| {
            let old = &p["existing"];
            (
                old["title"].as_str().unwrap().to_string(),
                old["description"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    let s = Scratch::new("similar");
    let db = s.db();
    let e = Engine::open(&db).unwrap();
    ok(&e, "project.create", json!({ "name": "tasqx" }));
    let park = |id: &Value| {
        e.conn()
            .execute(
                "UPDATE tasks SET status = 'done' WHERE id = ?1",
                [id.as_str().unwrap()],
            )
            .unwrap();
    };
    for i in 0..5_000 {
        let (title, description) = &texts[i % texts.len()];
        let t = ok(
            &e,
            "task.add",
            json!({ "title": format!("{title} ({i})"), "project": "tasqx" }),
        );
        if !description.is_empty() {
            ok(
                &e,
                "annotation.add",
                json!({ "ref": t["short_id"], "body": description }),
            );
        }
        park(&t["id"]);
    }
    e.conn()
        .execute("UPDATE tasks SET status = 'pending'", [])
        .unwrap();
    let time_add = |e: &Engine, i: usize| {
        let t0 = Instant::now();
        let out = ok(
            e,
            "task.add",
            json!({ "title": format!("{AGAIN} {i}"), "project": "tasqx" }),
        );
        let d = t0.elapsed();
        assert!(out["similar"].is_array());
        e.conn()
            .execute(
                "UPDATE tasks SET status = 'done' WHERE id = ?1",
                [out["id"].as_str().unwrap()],
            )
            .unwrap();
        d
    };
    let cold: Vec<Duration> = (0..20)
        .map(|i| time_add(&Engine::open(&db).unwrap(), i))
        .collect();
    time_add(&e, 100);
    let warm: Vec<Duration> = (0..40).map(|i| time_add(&e, 200 + i)).collect();
    let p95s: Vec<Duration> = [("cold", cold), ("warm", warm)]
        .into_iter()
        .map(|(kind, mut took)| {
            took.sort();
            let p50 = took[took.len() / 2];
            let p95 = took[took.len() * 95 / 100];
            println!(
                "task.add on 5,000 open tasks, {kind}: p50 {p50:?}, p95 {p95:?}, max {:?}",
                took[took.len() - 1]
            );
            p95
        })
        .collect();
    if !cfg!(debug_assertions) {
        assert!(
            p95s.iter().all(|p| *p < Duration::from_millis(50)),
            "p95 {p95s:?}"
        );
    }
}

#[test]
#[ignore = "manual 10k-row task.list limit-clamp scenario"]
fn task_list_clamps_an_absurdly_large_named_limit_at_ten_thousand_rows() {
    let e = Engine::open_in_memory().unwrap();
    let tx = e.conn().unchecked_transaction().unwrap();
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO tasks (id, short_id, title, status, created, modified) \
                 VALUES (?1, ?2, ?3, 'pending', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .unwrap();
        for i in 1..=(MAX_TASK_LIST_LIMIT + 5) {
            stmt.execute(params![
                format!("019f7eb6-0000-7000-8000-{i:012x}"),
                i as i64,
                format!("t{i}"),
            ])
            .unwrap();
        }
    }
    tx.commit().unwrap();

    let out = e.task_list(&json!({ "limit": 999_999_999_u64 })).unwrap();
    assert_eq!(out["count"].as_u64().unwrap(), MAX_TASK_LIST_LIMIT);
    assert_eq!(out["total"].as_u64().unwrap(), MAX_TASK_LIST_LIMIT + 5);
    assert_eq!(out["next_offset"], json!(MAX_TASK_LIST_LIMIT));
}

/// #93: `memory.search` over a 5,000-task store whose 20,000 annotations all
/// hold one word — the lexical query asked for every match at once, and the
/// normal hybrid search beside it. Prints the median of fifteen warm runs of
/// each; run it on both sides of a change to `search_fused`.
#[test]
#[ignore = "manual 20k-match memory.search benchmark; run in --release"]
fn memory_search_over_twenty_thousand_matches_on_five_thousand_tasks() {
    const TASKS: usize = 5_000;
    const NOTES_PER_TASK: usize = 4;
    let words = [
        "release",
        "deploy",
        "sign-in",
        "token",
        "cache",
        "schema",
        "migration",
        "review",
        "budget",
        "memory",
        "search",
        "index",
        "vector",
        "daemon",
        "socket",
        "timer",
    ];
    let s = Scratch::new("search-20k");
    let e = Engine::open(&s.db()).unwrap();
    let tx = e.conn().unchecked_transaction().unwrap();
    for t in 0..TASKS {
        tx.execute(
            "INSERT INTO tasks (id, short_id, title, status, created, modified) \
             VALUES (?1, ?2, ?3, 'pending', 't', 't')",
            params![format!("t{t}"), t as i64 + 1, format!("Task {t}")],
        )
        .unwrap();
        for n in 0..NOTES_PER_TASK {
            let i = t * NOTES_PER_TASK + n;
            let text: Vec<&str> = (0..30)
                .map(|k| words[(i * 7 + k * 13) % words.len()])
                .collect();
            tx.execute(
                "INSERT INTO annotations (id, task_id, body, created) VALUES (?1, ?2, ?3, 't')",
                params![
                    format!("a{i}"),
                    format!("t{t}"),
                    format!("Note {i} on the ledger: {}.", text.join(" "))
                ],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    // The warm-up's answer is checked and dropped before the timed runs, so
    // a 20,000-hit page is not held while they allocate their own.
    let median = |label: &str, p: &Value, check: &dyn Fn(&Value)| {
        let first = e.memory_search(p).unwrap();
        check(&first);
        let (total, count) = (first["total"].clone(), first["count"].clone());
        drop(first);
        let mut runs: Vec<Duration> = (0..15)
            .map(|_| {
                let t = Instant::now();
                e.memory_search(p).unwrap();
                t.elapsed()
            })
            .collect();
        runs.sort();
        println!(
            "{label}: total {total}, count {count}, median of 15 {:?} (min {:?}, max {:?})",
            runs[7], runs[0], runs[14]
        );
    };
    let all = (TASKS * NOTES_PER_TASK) as u64;
    let lexical = json!({ "query": "ledger", "mode": "lexical", "limit": all });
    median("lexical, every match, limit 20000", &lexical, &|out| {
        assert_eq!(out["count"], json!(all), "every match on one page");
        assert_eq!(out["total"], json!(all));
    });
    median(
        "hybrid, default limit",
        &json!({ "query": "release deploy review budget" }),
        &|out| assert!(!out["semantic"].is_null(), "the meaning side ran: {out}"),
    );
}

/// #93: `memory.search` over a page of 2,000 docs of 32 KiB each, every one
/// a match: what a page of large docs costs, without and with `workdir`.
/// Prints the median of fifteen warm runs of each.
#[test]
#[ignore = "manual docs-heavy memory.search benchmark; run in --release"]
fn memory_search_over_a_page_of_two_thousand_large_docs() {
    const DOCS: usize = 2_000;
    let s = Scratch::new("search-docs");
    let root = s.0.join("gnuproj");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let e = Engine::open(&s.db()).unwrap();
    ok(&e, "project.create", json!({ "name": "gnuproj" }));
    let filler = "padding ".repeat(4 * 1024);
    let tx = e.conn().unchecked_transaction().unwrap();
    for i in 0..DOCS {
        let body = format!("# Gnu {i}\n\ngnu cites `src/gone.rs`. {filler}");
        tx.execute(
            "INSERT INTO docs (id, title, body, search_body, project, created, modified) \
             VALUES (?1, ?2, ?3, ?3, 'gnuproj', 't', 't')",
            params![format!("d{i}"), format!("Gnu {i}"), body],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let median = |label: &str, p: &Value| {
        let first = e.memory_search(p).unwrap();
        assert_eq!(first["count"], json!(DOCS), "every doc on one page");
        drop(first);
        let mut runs: Vec<Duration> = (0..15)
            .map(|_| {
                let t = Instant::now();
                e.memory_search(p).unwrap();
                t.elapsed()
            })
            .collect();
        runs.sort();
        println!(
            "{label}: median of 15 {:?} (min {:?}, max {:?})",
            runs[7], runs[0], runs[14]
        );
    };
    let lexical = json!({ "query": "gnu", "mode": "lexical", "limit": DOCS });
    median("2,000 large docs, lexical", &lexical);
    let mut with_refs = lexical.clone();
    with_refs["workdir"] = json!(root.to_str().unwrap());
    median("2,000 large docs, lexical, workdir", &with_refs);
}

#[test]
#[ignore = "manual Engine::open plus drop benchmark (the drop runs the last-connection checkpoint): fresh, stamped and unstamped 5k-task stores; run in --release"]
fn benchmark_engine_open() {
    fn median(label: &str, mut runs: Vec<Duration>) {
        runs.sort();
        println!(
            "{label}: median of {} {:?} (min {:?}, max {:?})",
            runs.len(),
            runs[runs.len() / 2],
            runs[0],
            runs[runs.len() - 1]
        );
    }
    let fresh: Vec<Duration> = (0..15)
        .map(|_| {
            let s = Scratch::new("open-fresh");
            let t = Instant::now();
            drop(Engine::open(&s.db()).unwrap());
            t.elapsed()
        })
        .collect();
    median("Engine::open plus close, fresh store", fresh);

    let tasks: Vec<Value> = (0..5_000)
        .map(|i| {
            json!({
                "id": format!("019f7eb6-0000-7000-8000-{:012x}", i + 1),
                "short_id": i + 1,
                "title": format!("open benchmark task {i}"),
                "tags": ["bench"],
            })
        })
        .collect();
    let s = Scratch::new("open-5k");
    let db = s.db();
    Engine::open(&db)
        .unwrap()
        .store_import(&json!({ "tasks": tasks }))
        .unwrap();
    let time_open = || {
        let t = Instant::now();
        drop(Engine::open(&db).unwrap());
        t.elapsed()
    };
    median(
        "Engine::open plus close, stamped 5k-task store",
        (0..15).map(|_| time_open()).collect(),
    );
    let unstamped: Vec<Duration> = (0..15)
        .map(|_| {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.pragma_update(None, "user_version", 0).unwrap();
            drop(conn);
            time_open()
        })
        .collect();
    median(
        "Engine::open plus close, unstamped 5k-task store",
        unstamped,
    );
}
