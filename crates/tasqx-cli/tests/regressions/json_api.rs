//! What a caller that parses JSON gets back from `tasqx api` and `--json`: page
//! size, refusals, error envelopes and exit codes.

use super::support::{bin, db_path, fresh_config_dir};

/// `tasqx list --sort` does not exist, so the silent drop this guards reaches
/// users through the JSON API (`tasqx api`), the daemon, and MCP — every
/// machine-facing surface. An unknown key came back `ok: true` with rows in an
/// order nobody asked for.
#[test]
fn the_api_refuses_an_unknown_sort_key() {
    use std::io::Write;
    let dir = fresh_config_dir("sort-api");
    let mut child = bin("sort-api", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"s","method":"task.list","params":{"sort":["bogus"]}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(v["ok"], false, "an unknown sort key came back ok: {v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
    assert_eq!(out.status.code(), Some(2), "bad_request exits 2: {v}");
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(
        msg.contains("bogus"),
        "the error must name the offending key: {msg}"
    );
    assert!(
        msg.contains(tasqx_core::engine::SORT_KEYS[0]),
        "the error must list the valid keys: {msg}"
    );
}

/// The same refusal, through the real binary and the JSON envelope.
///
/// `fields` has no CLI flag — the API is the only way to send it, and the API
/// is exactly the surface a script binds to. An unknown key came back
/// `ok: true` with the column missing, so a typo and an empty value were
/// indistinguishable to the only consumer that cannot squint at the output.
#[test]
fn the_api_refuses_an_unknown_fields_key() {
    use std::io::Write;
    let dir = fresh_config_dir("fields-api");
    let mut child = bin("fields-api", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(
            br#"{"tasqx":"1","id":"f","method":"task.list","params":{"fields":["short_id","titel"]}}"#,
        )
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(v["ok"], false, "an unknown field came back ok: {v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
    assert_eq!(out.status.code(), Some(2), "bad_request exits 2: {v}");
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(
        msg.contains("titel"),
        "the error must name the offending key: {msg}"
    );
    assert!(
        msg.contains("title"),
        "the error must list the valid fields: {msg}"
    );
}

/// #169 — `tasqx manual json-api` promises "Exit codes mirror the error
/// model: 0 ok, 2 bad_request, 4 not_found, 5 conflict", but `run_api` printed
/// the envelope and fell off the end of the function, so the process's own
/// exit code stayed 0 no matter what the envelope said. A `set -e` wrapper, or
/// `tasqx api ... || rollback`, therefore saw every refused write as success —
/// while the plain CLI verb beside it, same conflict, exits 5.
///
/// Driven through the real binary for all three documented non-zero codes,
/// each against the same kind of failure the manual itself measures against:
/// a write to a project that does not exist (not_found), completing an
/// already-done task (conflict), and a request that is not JSON at all
/// (bad_request).
#[test]
fn api_exit_code_mirrors_the_error_model_the_manual_promises() {
    use std::io::Write;
    let dir = fresh_config_dir("api-exit-codes");
    assert!(bin("api-exit-codes", &dir)
        .args(["add", "seed"])
        .output()
        .expect("seed")
        .status
        .success());

    let send = |body: &[u8]| -> i32 {
        let mut child = bin("api-exit-codes", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body)
            .expect("write envelope");
        child
            .wait_with_output()
            .expect("wait")
            .status
            .code()
            .unwrap_or(-1)
    };

    // not_found: writing a task into a project that was never created.
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.add","params":{"title":"x","project":"no-such-project"}}"#),
        4,
        "a not_found envelope must exit 4, per the manual"
    );

    // conflict: completing a task that is already done.
    assert!(bin("api-exit-codes", &dir)
        .args(["done", "1"])
        .output()
        .expect("done")
        .status
        .success());
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.done","params":{"ref":1}}"#),
        5,
        "a conflict envelope must exit 5, per the manual"
    );

    // bad_request: the request is not JSON at all.
    assert_eq!(
        send(b"not json"),
        2,
        "a malformed request must exit 2, per the manual"
    );

    // The control: a genuinely successful call still exits 0.
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.get","params":{"ref":1}}"#),
        0,
        "a successful envelope must still exit 0"
    );
}

/// #194 — `--json` was honoured on the success arm of `execute` only. On the
/// error arm the CLI printed an English sentence to stderr and left stdout
/// empty, so `tasqx --json show 999 | jq` failed with a jq parse error rather
/// than a diagnosable object, and the structured `data` block naming which
/// argument was bad (present on the exact same failure through `tasqx api`)
/// was unreachable from the CLI at all.
///
/// Driven for both a not_found and a bad_request, because the fix sits in the
/// one shared terminal both codes pass through — a fix that only handled one
/// code would leave the guard blind to the other.
#[test]
fn json_flag_emits_the_error_envelope_on_the_error_path_too() {
    let dir = fresh_config_dir("json-error-envelope");

    // not_found: showing a task that was never created.
    let out = bin("json-error-envelope", &dir)
        .args(["--json", "show", "999"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(4), "show 999 must still exit 4");
    assert!(
        String::from_utf8_lossy(&out.stderr).is_empty(),
        "the human line must move off stderr once --json is set: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json show 999` did not emit an envelope on stdout ({e}): stdout={:?}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "not_found", "{v}");
    assert_eq!(
        v["error"]["data"]["short_id"], 999,
        "the structured data block naming the offending ref must survive: {v}"
    );

    // bad_request: an unparseable ref.
    let out = bin("json-error-envelope", &dir)
        .args(["--json", "show", "abc"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2), "show abc must still exit 2");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json show abc` did not emit an envelope on stdout ({e}): stdout={:?}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
}

/// `tasqx api`'s store-open failure fires before the request is even parsed,
/// which used to mean it fired before `id` was even READ — the one response
/// shape a multiplexed caller (the daemon protocol, or any batching wrapper)
/// most needs to correlate is precisely the one that could never carry it.
#[test]
fn the_api_carries_the_request_id_through_a_store_open_failure() {
    use std::io::Write;
    let dir = fresh_config_dir("store-open-id");
    // A path whose PARENT is a plain file, not a directory: `db_path()`
    // creates `$TASQX_DB`'s parent directory on the way (so a bare missing
    // directory would just get created and the store would open fine), but
    // it cannot conjure a directory out of an existing regular file, and
    // `Connection::open` fails identically once it can't either. This is the
    // one shape that reliably reproduces a store-open failure through the
    // real `$TASQX_DB` resolution path rather than the read-only completion
    // one.
    let mut blocker = std::env::temp_dir();
    blocker.push(format!(
        "tasqx-reg-store-open-id-blocker-{}",
        std::process::id()
    ));
    std::fs::write(&blocker, b"not a directory").expect("write blocker file");
    let mut bad_db = blocker.clone();
    bad_db.push("sub");
    bad_db.push("s.db");
    let mut child = bin("store-open-id", &dir)
        .env("TASQX_DB", &bad_db)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"abc","method":"task.list","params":{}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(
        v["ok"], false,
        "a missing store directory must not succeed: {v}"
    );
    assert_eq!(
        v["id"], "abc",
        "the response must echo the request id even when the store never opened: {v}"
    );
}

/// D110: `task.list` with no `limit` at all no longer answers the entire
/// store, through `tasqx api` — a transport that (unlike MCP's own stdio
/// server) applied no default of its own, and is exactly the surface D110
/// closes: measured at 10,000 tasks, 4.55 MB and ~1.1M tokens for one
/// response, with nothing saying anything had been left out.
///
/// The store is seeded directly through `tasqx_core::Engine` rather than
/// through ~120 `tasqx add` subprocesses — fast, and it is `task.list` over
/// the real `api` one-shot process being asserted on, not `task.add`.
#[test]
fn api_task_list_with_no_limit_gets_the_engine_default_page() {
    use std::io::Write;

    let dir = fresh_config_dir("api-task-list-default-page");
    let db = db_path("api-task-list-default-page");
    let want = tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT + 15;
    {
        let e = tasqx_core::Engine::open(db.to_str().expect("utf8 path")).expect("open store");
        for i in 0..want {
            e.task_add(&serde_json::json!({ "title": format!("task {i}") }))
                .expect("seed task");
        }
    }

    let mut child = bin("api-task-list-default-page", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"1","method":"task.list","params":{}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        v["result"]["count"],
        tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT,
        "an absent `limit` over `tasqx api` must page at the engine default: {v}"
    );
    assert_eq!(v["result"]["total"], want, "{v}");
    assert_eq!(
        v["result"]["next_offset"],
        tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT,
        "{v}"
    );
}

/// A page that cannot be written answers in the shape the caller asked for.
///
/// `tasqx docs --out` and `tasqx docs --screen … --out` both went through one
/// writer that printed `error: cannot create …` on stderr and called `exit(1)`
/// itself. Under `--json` that left a caller with an exit code and nothing to
/// parse — on the one path where it had explicitly asked for a parseable answer
/// — which is exactly the class `json_flag_emits_the_error_envelope_on_the_error
/// _path_too` above fixed for the verbs that route through the shared terminal.
/// The writer now returns `internal`, so the same terminal renders it.
///
/// The unwritable path is a regular FILE standing where a directory component
/// would have to be: `create_dir_all` refuses that on every platform, with no
/// permission games and nothing to clean up but the file itself.
#[test]
fn a_docs_page_that_cannot_be_written_is_a_json_envelope_not_a_bare_exit() {
    let dir = fresh_config_dir("docs-write-envelope");
    let blocker = dir.join("not-a-directory");
    std::fs::write(&blocker, b"a file, not a directory").expect("write the blocker");
    let target = blocker.join("under").join("page.html");

    for args in [
        vec!["--json", "docs", "--screen", "list", "--out"],
        vec!["--json", "docs", "--out"],
    ] {
        let out = bin("docs-write-envelope", &dir)
            .args(&args)
            .arg(&target)
            .output()
            .expect("run");
        assert_eq!(
            out.status.code(),
            Some(1),
            "a failed write must still exit 1: {args:?}"
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "`{args:?}` printed no envelope on stdout ({e}): stdout={:?} stderr={:?}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["error"]["code"], "internal", "{v}");
        let msg = v["error"]["message"].as_str().unwrap_or_default();
        assert!(
            msg.contains("cannot create") || msg.contains("cannot write"),
            "the envelope must name what failed, not just that something did: {v}"
        );
    }
    let _ = std::fs::remove_file(&blocker);
}

/// U+007F and U+0080 to U+009F are commands to some terminals and JSON does not
/// make a writer escape them, so a title could drive the terminal its `--json`
/// was printed in (task #258). They go out as `\u` escapes, which a parser reads
/// back as the very title.
#[test]
fn json_output_escapes_the_control_characters_json_leaves_raw() {
    let dir = fresh_config_dir("c1");
    let controls: String = ('\u{7f}'..='\u{9f}').collect();
    let title = format!("a{controls}b \u{e9}\u{a0}\u{1f680}");
    let params = serde_json::json!({ "title": title });
    let add =
        serde_json::json!({ "tasqx": "1", "id": "a", "method": "task.add", "params": params });
    let get = r#"{"tasqx":"1","id":"g","method":"task.get","params":{"ref":"1"}}"#;
    let run = |args: &[&str], stdin: &str| {
        use std::io::Write;
        let mut child = bin("c1", &dir)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx");
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(stdin.as_bytes()).expect("write stdin");
        drop(pipe);
        let out = child.wait_with_output().expect("wait");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let titled = |args: &[&str], stdin: &str, at: &str| {
        let text = run(args, stdin);
        let raw: Vec<char> = text.chars().filter(|c| controls.contains(*c)).collect();
        assert!(raw.is_empty(), "{args:?} printed {raw:?} raw");
        assert!(text.contains("\\u007f\\u0080"), "{args:?}: {text}");
        // Only those: other text stays as it was.
        assert!(text.contains("b \u{e9}\u{a0}\u{1f680}"), "{args:?}: {text}");
        let v: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(v.pointer(at), Some(&serde_json::json!(title)), "{args:?}");
    };
    titled(&["api"], &add.to_string(), "/result/title");
    titled(&["api"], get, "/result/title");
    titled(&["--json", "list"], "", "/tasks/0/title");
    titled(&["--json", "show", "1"], "", "/title");
    titled(&["export"], "", "/tasks/0/title");
    titled(&["--json", "export"], "", "/tasks/0/title");
    let refused = run(&["--json", "show", &format!("x{controls}")], "");
    assert!(refused.contains("\\u009b"), "{refused}");
    assert!(!refused.contains('\u{9b}'), "{refused}");
}
