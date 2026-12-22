//! The sweep that re-imports docs whose files changed (D180): when a session runs
//! it, that it holds nothing up, and the freshness line of the handshake.

use crate::common::{engine, is_error, mcp_call as call};
use crate::instructions::instructions_from;
use crate::rulings::add_doc;
use crate::session_project::{initialized_with, session_prompt_of, temp_workdir};
use crate::tool_text;
use serde_json::json;
use tasqx_core::{Engine, McpServer, Scope};

/// A file store holding one imported doc whose file changed since, so a
/// sweep has a write to make; `stale` counts the docs a sweep would refresh.
fn changed_file_store(rel: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = temp_workdir(rel);
    let db = dir.join("store.db");
    let _ = std::fs::remove_file(&db);
    let engine = Engine::open(&db.to_string_lossy()).expect("file store");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit");
    (dir, db)
}

pub(super) fn stale(db: &std::path::Path) -> usize {
    Engine::open(&db.to_string_lossy())
        .expect("reopen")
        .memory_refresh(&json!({ "dry_run": true }))
        .expect("dry sweep")["refreshed"]
        .as_array()
        .map_or(0, Vec::len)
}

/// Review rounds 1 and 2, finding 6: with another connection holding the
/// store's write lock and a doc changed on disk, `roots/list` went out only
/// after the sweep had waited out the 3 s lock wait. `notifications/initialized`
/// now runs no sweep, and the first tool call gives it a short lock wait: it
/// skips the sweep while the writer holds on, answers within the budget, and
/// the next call after the writer is gone runs it.
///
/// No wall-clock limit (#158). SQLite's busy handler counts the sleeps it asks
/// for, not the time they take, so a 250 ms wait is a dozen sleeps that a
/// loaded macOS runner stretched past a second. The handshake is held to
/// taking no write lock at all, and the call has to beat a second waiter on
/// the same lock, which sleeps the same way on the same machine but gives up
/// only after half the store's full wait.
#[test]
fn a_held_writer_delays_neither_roots_nor_a_tool_call_beyond_the_budget() {
    let (_dir, db) = changed_file_store("held-writer");
    let mut engine = Engine::open(&db.to_string_lossy()).expect("file store");
    let full_wait: u32 = engine
        .conn()
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .expect("the store's lock wait");
    let lock_requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&lock_requests);
    engine
        .conn_mut()
        .trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |e: rusqlite::trace::TraceEvent<'_>| {
                if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                    if sql.to_ascii_uppercase().starts_with("BEGIN IMMEDIATE") {
                        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }),
        )
        .expect("trace");
    let lock_requests = || lock_requests.load(std::sync::atomic::Ordering::Relaxed);
    let writer = rusqlite::Connection::open(&db).expect("second connection");
    writer
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");

    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("held-writer-launch/nowhere")));
    let patient = rusqlite::Connection::open(&db).expect("third connection");
    patient
        .busy_timeout(std::time::Duration::from_millis(u64::from(full_wait) / 2))
        .expect("the reference wait");
    let (waiting, started) = std::sync::mpsc::channel();
    let patient = std::thread::spawn(move || {
        waiting.send(()).expect("the test is listening");
        // Gives up busy, or gets the lock once the writer lets go; dropping
        // the connection rolls that back.
        let _ = patient.execute_batch("BEGIN IMMEDIATE");
    });
    started.recv().expect("the reference waiter started");

    let sent = initialized_with(&server, json!({ "roots": {} }));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["method"], "roots/list");
    assert_eq!(lock_requests(), 0, "the handshake asked for the write lock");
    // A plain list, not a search: a first search also loads and runs the
    // embedding model, which is no part of the sweep's budget.
    let found = call(&server, 2, "tasqx_list_tasks", json!({}));
    let in_time = !patient.is_finished();
    assert!(!is_error(&found), "{found}");
    assert!(
        in_time,
        "roots and a tool call under a held writer outlasted a {} ms lock wait",
        full_wait / 2
    );
    assert_eq!(lock_requests(), 1, "the call waits for the lock once");
    writer.execute_batch("ROLLBACK").expect("release");
    patient.join().expect("the reference waiter");
    assert_eq!(stale(&db), 1, "the sweep wrote under a held lock");

    let prompt = session_prompt_of(&server);
    assert!(prompt.contains("1 doc(s) refreshed from disk"), "{prompt}");
    assert_eq!(stale(&db), 0, "the next call did not run the skipped sweep");
}

/// Review round 2, finding 1: the sweep runs on the session's own engine, so
/// an engine opened read-only stays read-only whatever scope the session
/// was given.
#[test]
fn a_read_only_engine_is_never_written_by_the_sweep() {
    let (_dir, db) = changed_file_store("read-only-engine");
    let engine = Engine::open_read_only(&db.to_string_lossy()).expect("read-only open");
    let server = McpServer::new(&engine, Scope::Write);
    initialized_with(&server, json!({}));
    call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "edit" }),
    );
    session_prompt_of(&server);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(stale(&db), 1, "a read-only engine was written");
}

/// Review round 2, finding 2: nothing the session started writes after the
/// session is dropped, even when the lock it would have waited for is
/// released right after.
#[test]
fn nothing_writes_after_the_session_is_dropped() {
    let (_dir, db) = changed_file_store("dropped-session");
    let engine = Engine::open(&db.to_string_lossy()).expect("file store");
    let writer = rusqlite::Connection::open(&db).expect("second connection");
    writer
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");
    let server = McpServer::new(&engine, Scope::Write);
    initialized_with(&server, json!({}));
    drop(server);
    writer.execute_batch("ROLLBACK").expect("release");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert_eq!(
        stale(&db),
        1,
        "a write landed after the session was dropped"
    );
}

// ---- initialize's memory-refresh sweep (D180, #791) -------------------------

/// One file on disk, imported with the origin metadata `memory.import` needs
/// to track it (D180) — the same triple `memory.refresh`'s own tests build by
/// hand, trimmed to the one doc each sweep test here needs.
fn import_origin_doc(engine: &Engine, dir: &std::path::Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write the doc file");
    let meta = std::fs::metadata(&path).expect("metadata");
    let imported = engine
        .memory_import(&json!({
            "docs": [{
                "title": name,
                "body": text,
                "source": format!("docs/{name}"),
                "origin_path": path.to_string_lossy(),
                "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).expect("an mtime"),
                "origin_size": meta.len(),
            }]
        }))
        .expect("import the doc");
    imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string()
}

/// D314 (task #27): `initialize` writes nothing, so a handshake never waits
/// on another writer's lock. The sweep (#791) runs at the first tool or
/// prompt call after it, and its line moves to the `session` prompt (D306),
/// where it is the only place it is shown.
#[test]
fn initialize_writes_nothing_and_the_sweep_runs_at_the_first_call() {
    let engine = engine();
    let dir = temp_workdir("refresh-a");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");
    let stale = |engine: &Engine| {
        engine
            .memory_refresh(&json!({ "dry_run": true }))
            .expect("dry sweep")["refreshed"]
            .as_array()
            .map_or(0, Vec::len)
    };

    let server = McpServer::new(&engine, Scope::Write);
    let text = instructions_from(&server);
    assert_eq!(
        text,
        tasqx_core::mcp::instructions(Scope::Write),
        "initialize must carry no freshness line"
    );
    assert_eq!(stale(&engine), 1, "initialize refreshed the doc");

    let note =
        server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(note.is_none(), "{note:?}");
    assert_eq!(
        stale(&engine),
        1,
        "initialized ran the sweep ahead of the first call"
    );
    let found = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(tool_text(&found)["count"], 1, "{found}");

    // D306: the `session` prompt carries the line and runs no second sweep,
    // so a later edit on disk stays unread until the next session.
    std::fs::write(dir.join("a.md"), "a second edit, never swept").expect("edit again");
    let prompt = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .unwrap();
    let prompt = prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .expect("prompt text");
    assert!(
        prompt.ends_with(&format!(
            "memory: 1 doc(s) refreshed from disk.\n\n{}",
            tasqx_core::mcp::instructions(Scope::Write)
        )),
        "{prompt}"
    );
    assert_eq!(stale(&engine), 1, "the prompt ran a second sweep");
}

/// D314: a client that calls a tool before it sends
/// `notifications/initialized` still reads swept memory, and the
/// notification arriving late does not sweep again.
#[test]
fn a_tool_call_before_initialized_runs_the_sweep_first_and_only_once() {
    let engine = engine();
    let dir = temp_workdir("refresh-early");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");
    let server = McpServer::new(&engine, Scope::Write);
    instructions_from(&server);
    let found = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(tool_text(&found)["count"], 1, "{found}");

    std::fs::write(dir.join("a.md"), "a second edit, never swept").expect("edit again");
    server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let swept = call(
        &server,
        3,
        "tasqx_search_memory",
        json!({ "query": "swept" }),
    );
    assert_eq!(tool_text(&swept)["count"], 0, "a second sweep ran: {swept}");
}

/// #791: a store nothing has imported with an origin is a sweep with nothing
/// to check, so the handshake stays exactly D141's text — the same guarantee
/// the empty-store test above already holds for a store with no docs at all,
/// restated for the sweep this task adds.
#[test]
fn initialize_with_no_origin_docs_leaves_instructions_byte_identical() {
    let engine = engine();
    add_doc(&engine, "hand-written", "no file behind it", None, false);
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(
        instructions_from(&server),
        tasqx_core::mcp::instructions(Scope::Write),
        "a store with no origin docs must add no memory line"
    );
}

/// Imports a doc whose origin file is `origin_path`, with no file behind it.
fn import_missing_doc(engine: &Engine, name: &str, origin_path: &std::path::Path) {
    engine
        .memory_import(&json!({
            "docs": [{
                "title": name,
                "body": "gone",
                "source": format!("docs/{name}"),
                "origin_path": origin_path.to_string_lossy(),
                "origin_mtime": 1,
                "origin_size": 4,
            }]
        }))
        .expect("import the doc");
}

/// #4219 (D255): a file deleted from a folder that exists here is still
/// reported in the handshake; one from an absent folder is another machine's.
#[test]
fn the_freshness_line_counts_only_missing_files_whose_folder_exists() {
    let engine = engine();
    let dir = temp_workdir("refresh-missing");
    import_missing_doc(&engine, "local.md", &dir.join("deleted.md"));
    import_missing_doc(&engine, "foreign.md", &dir.join("no-such-dir").join("x.md"));
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(
        server.memory_refresh_line().as_deref(),
        Some("memory: 1 source file(s) missing (tasqx memory import --refresh lists them).")
    );
    // memory.refresh itself still lists both.
    let all = engine.memory_refresh(&json!({})).expect("refresh");
    assert_eq!(all["missing"].as_array().map(Vec::len), Some(2));
}

/// D357: a session that starts while a file is empty keeps the doc, and says so.
#[test]
fn the_freshness_line_counts_a_file_that_lost_its_text() {
    let engine = engine();
    let dir = temp_workdir("refresh-blank");
    let id = import_origin_doc(&engine, &dir, "a.md", "kept");
    std::fs::write(dir.join("a.md"), "").expect("empty it");
    let line = McpServer::new(&engine, Scope::Write)
        .memory_refresh_line()
        .expect("a line");
    assert!(line.contains("1 source file(s) without text"), "{line}");
    let doc = engine.memory_get(&json!({ "id": id })).expect("the doc");
    assert_eq!(doc["body"], "kept");
}

/// #4219 (D255): only foreign-path misses leave no line; with a refreshed
/// doc the line carries the refreshed part alone.
#[test]
fn foreign_only_missing_files_add_no_missing_part() {
    let engine = engine();
    let dir = temp_workdir("refresh-foreign");
    import_missing_doc(&engine, "a.md", &dir.join("no-such-dir").join("a.md"));
    import_missing_doc(&engine, "b.md", std::path::Path::new("relative.md"));
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(server.memory_refresh_line(), None);

    import_origin_doc(&engine, &dir, "c.md", "before");
    std::fs::write(dir.join("c.md"), "after, longer").expect("edit");
    assert_eq!(
        server.memory_refresh_line().as_deref(),
        Some("memory: 1 doc(s) refreshed from disk.")
    );
}

/// #791: a read-only scope may not write the re-read docs the sweep would
/// store, so it must not run at all — the old text is still all
/// `tasqx_search_memory` finds, and `instructions` carries no memory line.
#[test]
fn initialize_under_read_scope_does_not_run_the_sweep() {
    let engine = engine();
    let dir = temp_workdir("refresh-c");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");

    let server = McpServer::new(&engine, Scope::Read);
    assert_eq!(
        instructions_from(&server),
        tasqx_core::mcp::instructions(Scope::Read),
        "a read-only initialize must carry no memory line"
    );

    let old = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "before" }),
    );
    assert_eq!(tool_text(&old)["count"], 1, "the old text: {old}");
    let new = call(
        &server,
        3,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(
        tool_text(&new)["count"],
        0,
        "a read-only session must not have re-read the file: {new}"
    );
}
