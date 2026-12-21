//! A store that cannot be opened, is locked by another writer, or is handed a
//! document it cannot import.

use super::support::{bin, fresh_config_dir};
use crate::common;

/// `tasqx import` on a wrong-shaped JSON file said `Imported 0 task(s)` and
/// exited 0.
///
/// The verb accepts two shapes — a bare array (what `export` writes) and
/// `{"tasks":[...]}` — and everything else fell through a `_ =>` arm that
/// substituted an empty array. The engine then imported nothing, successfully.
/// So the one command whose whole job is moving a store between machines
/// answered a truncated, renamed, or half-written document with success, and a
/// restore script had no signal at all that the data never arrived.
///
/// Not-JSON and an empty file already reported `invalid JSON` at exit 2; they
/// are pinned here too because the fix rewrites the arm right next to them.
#[test]
fn import_refuses_a_wrong_shaped_document() {
    let dir = fresh_config_dir("import-shape");
    let mut scratch = std::env::temp_dir();
    scratch.push(format!("tasqx-import-shape-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create scratch dir");

    // (contents, the substring the message must name)
    let cases = [
        (r#"{"nope":1}"#, "tasks"),
        (r#""just a string""#, "string"),
        ("42", "number"),
        ("", "invalid JSON"),
        ("not json", "invalid JSON"),
    ];
    for (i, (body, needle)) in cases.iter().enumerate() {
        let path = scratch.join(format!("case{i}.json"));
        std::fs::write(&path, body).expect("write case file");
        let out = bin("import-shape", &dir)
            .arg("import")
            .arg(&path)
            .output()
            .expect("run import");

        assert_eq!(
            out.status.code(),
            Some(2),
            "`{body}` must be a bad_request, not a silent success"
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            !stdout.contains("Imported"),
            "`{body}` must not report an import: {stdout}"
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.starts_with("error [bad_request]: "),
            "must use the shared error format: {err}"
        );
        assert!(
            err.contains(needle),
            "`{body}` must be explained by naming `{needle}`: {err}"
        );
    }
}

/// #229 item 8: a store the engine cannot open (`TASQX_DB` pointing at an
/// unwritable path) printed `error: cannot open store ...` at exit 1 — a bare
/// `error:` prefix with no bracketed code, which DESIGN.md reserves for
/// clap's own usage errors, and an exit code (1) that appears nowhere in the
/// documented `0/2/4/5/...` contract. Every other engine failure carries
/// `error [<code>]: ...` and an exit code the table maps it to.
#[test]
fn a_store_that_cannot_be_opened_is_reported_with_a_bracketed_code() {
    let dir = fresh_config_dir("bad-store");
    // A directory, not `/proc/nope/x.db`: that path is Unix-specific and, on
    // Windows, is just an ordinary creatable relative path — the store opened
    // fine there and the test never exercised the failure it names. Pointing
    // `TASQX_DB` at a real directory fails identically on both: neither POSIX
    // nor Win32 will open a directory as a regular file.
    let out = common::bin(&dir, &dir)
        .arg("list")
        .output()
        .expect("run tasqx");
    assert!(!out.status.success(), "an unopenable store must not exit 0");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with("error ["),
        "must use the bracketed-code shape every other engine failure uses, \
         not a bare `error:` (reserved for clap's own usage errors): {err:?}"
    );
    assert!(
        err.contains("cannot open store"),
        "must still say what went wrong: {err:?}"
    );
}

/// #12: while another connection holds the store's write lock, the one-shot
/// reads answer at once instead of failing with `database is locked` after
/// the three-second busy timeout, and a write that genuinely times out says
/// `conflict` (exit 5) with a remedy rather than `internal`.
#[test]
fn reads_answer_while_a_writer_holds_the_lock_and_a_timed_out_write_says_retry() {
    let (cfg, db) = common::scratch_store("reg-writer-lock");
    let run = |args: &[&str]| {
        common::bin(&cfg, &db)
            .args(args)
            .output()
            .expect("spawn tasqx")
    };
    assert!(run(&["init", "perf"]).status.success());
    assert!(run(&["add", "the cache ruling"]).status.success());
    assert!(run(&["memory", "add", "cache", "the cache ruling"])
        .status
        .success());

    let writer = tasqx_core::Engine::open(&db.to_string_lossy()).expect("open the store");
    writer
        .conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");

    for args in [
        &["list"][..],
        &["next"],
        &["show", "1"],
        &["memory", "search", "--mode", "lexical", "cache"],
    ] {
        let started = std::time::Instant::now();
        let out = run(args);
        let took = started.elapsed();
        assert!(
            out.status.success(),
            "{args:?} failed under a held write lock: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            took < std::time::Duration::from_millis(1500),
            "{args:?} waited {took:?} on the writer"
        );
    }

    let out = run(&["add", "blocked"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{stderr}");
    assert!(stderr.contains("error [conflict]"), "{stderr}");
    assert!(stderr.contains("retry"), "no remedy: {stderr}");
    writer.conn().execute_batch("ROLLBACK").expect("release");

    // A store written before the schema stamp must migrate on its first
    // open, which does need the lock: timing out there is the same
    // retryable conflict, not an `internal` open failure.
    writer
        .conn()
        .execute_batch("PRAGMA user_version = 0; BEGIN IMMEDIATE")
        .expect("unstamp and hold the write lock");
    let out = run(&["list"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{stderr}");
    assert!(
        stderr.contains("conflict") && stderr.contains("retry"),
        "{stderr}"
    );
    writer.conn().execute_batch("ROLLBACK").expect("release");
}

/// #91: a daemon or stdio MCP server that starts on an unstamped store while
/// another connection holds the write lock gets the same retryable conflict
/// the one-shot verbs do, and says so in its exit status: 5 with the typed
/// code on stderr, not 1, which a supervisor reads as an internal failure.
#[test]
fn serving_an_unstamped_store_under_a_held_writer_exits_with_the_conflict_code() {
    let (cfg, db) = common::scratch_store("reg-serve-busy");
    assert!(common::bin(&cfg, &db)
        .args(["init", "perf"])
        .status()
        .expect("spawn tasqx")
        .success());
    let writer = tasqx_core::Engine::open(&db.to_string_lossy()).expect("open the store");
    writer
        .conn()
        .execute_batch("PRAGMA user_version = 0; BEGIN IMMEDIATE")
        .expect("unstamp and hold the write lock");

    let sock = if cfg!(windows) {
        format!("tasqx-reg-serve-busy-{}", std::process::id())
    } else {
        cfg.join("serve-busy.sock").to_string_lossy().into_owned()
    };
    let db_arg = db.to_string_lossy().into_owned();
    for args in [
        &["daemon", "--socket", &sock, "--db", &db_arg][..],
        &["mcp", "serve"],
    ] {
        let mut child = common::raw_bin(&cfg, &db)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx");
        // A server that wrongly starts serves until killed: fail on a
        // deadline instead of hanging the suite.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while child.try_wait().expect("poll tasqx").is_none() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                writer.conn().execute_batch("ROLLBACK").expect("release");
                panic!("{args:?} was still running after 30 s: it started serving");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let out = child.wait_with_output().expect("collect tasqx output");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(5), "{args:?}: {stderr}");
        assert!(
            out.stdout.is_empty(),
            "{args:?} wrote to stdout: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            stderr.contains("conflict") && stderr.contains("retry"),
            "{args:?}: {stderr}"
        );
    }
    writer.conn().execute_batch("ROLLBACK").expect("release");
}
