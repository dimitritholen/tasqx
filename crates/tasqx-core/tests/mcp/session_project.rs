//! Which project a session belongs to: the working directory, a checkout or a
//! worktree above it, a client root (D314), then the default project.

use crate::common::{engine, is_error, mcp_call as call};
use crate::protocol::negotiated;
use crate::rulings::{add_doc, rulings_of};
#[cfg(unix)]
use crate::tool_text;
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

/// A real, freshly created directory under the system temp dir.
pub(super) fn temp_workdir(rel: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("tasqx-mcp-96-{}", std::process::id()))
        .join(rel);
    std::fs::create_dir_all(&dir).expect("create the workdir");
    dir
}

/// `rel` is a git checkout (a `.git` directory at its root) under the temp
/// dir; the session's project comes from its name (#810), not its ancestors.
pub(super) fn temp_repo(rel: &str) -> std::path::PathBuf {
    let dir = temp_workdir(rel);
    std::fs::create_dir_all(dir.join(".git")).expect("create .git");
    dir
}

/// A linked worktree at `wt_rel` of the checkout `main`, laid out by hand
/// (a `.git` file naming a gitdir whose `commondir` leads back).
fn temp_worktree(main: &std::path::Path, wt_rel: &str) -> std::path::PathBuf {
    let gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let wt = temp_workdir(wt_rel);
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    wt
}

/// #96/D157: the server runs in the session's repo, so the directory names the
/// project before the store-wide default does — through its ancestors, since
/// a task worktree's own basename is `<id>-<slug>`.
#[test]
fn standing_rulings_follow_the_working_directory_before_the_default_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    add_doc(&engine, "global rule", "everywhere", None, true);

    let repo = temp_repo("beta-repo/beta");
    let sub = repo.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let wt = temp_worktree(&repo, "worktrees/96-something");
    for (rel, dir) in [("beta/sub", sub), ("worktree of beta", wt)] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
        let text = rulings_of(&server);
        assert!(
            text.starts_with("Standing rulings for project beta (working directory)."),
            "{rel}:\n{text}"
        );
        assert!(text.contains("- beta rule: beta only"), "{rel}:\n{text}");
        assert!(text.contains("- global rule: everywhere"), "{rel}:\n{text}");
        assert!(!text.contains("alpha rule"), "{rel}:\n{text}");
        assert!(
            text.find("beta rule") < text.find("global rule"),
            "project-scoped rulings come first:\n{text}"
        );
    }

    let server = McpServer::new(&engine, Scope::Write);
    let text = rulings_of(&server);
    assert!(
        text.starts_with("Standing rulings for project alpha (default project)."),
        "{text}"
    );
    assert!(
        text.contains("alpha rule") && !text.contains("beta rule"),
        "{text}"
    );
}

/// D314: a `file://` URI for `path`, as a client spells a root.
fn file_uri(path: &std::path::Path) -> String {
    let p = path
        .to_string_lossy()
        .replace('\\', "/")
        .replace(' ', "%20");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

/// Initialize with `capabilities`, send `notifications/initialized`, and
/// return what the server then sends unprompted.
pub(super) fn initialized_with(server: &McpServer, capabilities: Value) -> Vec<Value> {
    initialized_at(server, "2025-06-18", capabilities)
}

/// [`initialized_with`] at the protocol revision `version`.
fn initialized_at(server: &McpServer, version: &str, capabilities: Value) -> Vec<Value> {
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": version, "capabilities": capabilities }
        }))
        .expect("initialize is a request");
    assert!(init.get("result").is_some(), "{init}");
    assert!(
        server.take_outgoing().is_empty(),
        "nothing before initialized"
    );
    let note =
        server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(note.is_none(), "{note:?}");
    server.take_outgoing()
}

/// The `session` prompt's text, the handshake string packed afresh (D306).
pub(super) fn session_prompt_of(server: &McpServer) -> String {
    let reply = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 90, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .expect("a request");
    reply["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{reply}"))
        .to_string()
}

/// D314 (task #27): a host that launches the server outside any checkout
/// (`/`, `$HOME`) still gets its repo's project: the server asks a client
/// that advertised `roots` for `roots/list` once initialized, and the first
/// root names the project from then on. The reply itself is never answered,
/// and a changed list is asked for again.
#[test]
fn outside_a_checkout_the_first_client_root_names_the_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let launch = temp_workdir("roots-launch/nowhere");
    let beta = temp_repo("roots-beta/beta");
    let other = temp_repo("roots-other/alpha");

    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(launch));
    let sent = initialized_with(&server, json!({ "roots": { "listChanged": true } }));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["jsonrpc"], "2.0");
    assert_eq!(sent[0]["method"], "roots/list");
    let id = sent[0]["id"].clone();
    assert!(id.is_string() || id.is_i64(), "{id}");
    assert!(
        session_prompt_of(&server).starts_with("Standing rulings for project alpha (default"),
        "before the reply the launch directory decides"
    );

    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": id,
        "result": { "roots": [
            { "uri": file_uri(&beta), "name": "beta" },
            { "uri": file_uri(&other) }
        ] }
    }));
    assert!(reply.is_none(), "a reply is never answered: {reply:?}");
    assert!(server.take_outgoing().is_empty());
    let prompt = session_prompt_of(&server);
    assert!(
        prompt.starts_with("Standing rulings for project beta"),
        "{prompt}"
    );
    let page = call(
        &server,
        5,
        "tasqx_list_tasks",
        json!({ "filter": "@working" }),
    );
    assert!(
        page.to_string().contains("beta rule"),
        "the @working addendum follows the root: {page}"
    );

    // A changed list is asked for again; an error reply keeps the last root.
    server.handle_message(&json!({
        "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
    }));
    let again = server.take_outgoing();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0]["method"], "roots/list");
    assert_ne!(again[0]["id"], sent[0]["id"], "a fresh id per request");
    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": again[0]["id"],
        "error": { "code": -32601, "message": "no roots" }
    }));
    assert!(reply.is_none(), "{reply:?}");
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));

    // A successful list that is empty, or whose first root is not a local
    // directory, puts the launch directory back (review round 1, finding 3).
    for roots in [json!([]), json!([{ "uri": "https://example.com/beta" }])] {
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        let asked = server.take_outgoing();
        server.handle_message(&json!({
            "jsonrpc": "2.0", "id": asked[0]["id"], "result": { "roots": [{ "uri": file_uri(&beta) }] }
        }));
        assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        let asked = server.take_outgoing();
        server.handle_message(&json!({
            "jsonrpc": "2.0", "id": asked[0]["id"], "result": { "roots": roots }
        }));
        let prompt = session_prompt_of(&server);
        assert!(
            prompt.starts_with("Standing rulings for project alpha (default"),
            "{roots}: {prompt}"
        );
    }
}

/// Review round 1, finding 2: under 2025-11-25 a client that could not read
/// the server's request answers with an error that carries no `id`. It is a
/// reply, so it is not answered, and it settles no outstanding request: the
/// real reply that follows still counts, and the next request is served.
#[test]
fn an_id_less_error_reply_is_dropped_and_leaves_the_roots_request_open() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let beta = temp_repo("roots-idless/beta");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-idless-launch/nowhere")));
    let sent = initialized_at(&server, "2025-11-25", json!({ "roots": {} }));
    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "error": { "code": -32700, "message": "Parse error" }
    }));
    assert!(
        reply.is_none(),
        "an id-less error reply was answered: {reply:?}"
    );
    let ping = server.handle_message(&json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }));
    assert_eq!(
        ping,
        Some(json!({ "jsonrpc": "2.0", "id": 7, "result": {} }))
    );
    server.handle_message(&json!({
        "jsonrpc": "2.0", "id": sent[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
}

/// Review round 1 finding 5, settled in round 2: a `roots/list` the client
/// leaves unanswered expires on the server's side after its deadline. The
/// session keeps serving meanwhile, nothing goes out on the wire for it
/// (cancellation is optional, and ignoring the reply is enough), and a reply
/// that arrives after the deadline changes nothing.
#[test]
fn a_roots_reply_after_its_deadline_is_ignored_and_nothing_is_sent_for_it() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let beta = temp_repo("roots-late/beta");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-late-launch/nowhere")))
        .with_roots_reply_deadline(std::time::Duration::ZERO);
    let sent = initialized_with(&server, json!({ "roots": {} }));
    assert_eq!(sent[0]["method"], "roots/list");

    let page = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "filter": "@working" }),
    );
    assert!(!is_error(&page), "{page}");
    assert!(
        server.take_outgoing().is_empty(),
        "something was sent for the expired request"
    );
    let late = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": sent[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(late.is_none(), "{late:?}");
    assert!(server.take_outgoing().is_empty());
    assert!(
        session_prompt_of(&server).starts_with("Standing rulings for project alpha (default"),
        "a reply past its deadline moved the session"
    );
}

/// Review round 2: only the latest `roots/list` counts. A reply to one a
/// changed list superseded is ignored, even when it comes after the newer
/// request went out, and the newer one's reply still applies.
#[test]
fn a_reply_to_a_superseded_roots_request_is_ignored() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    engine.project_create(&json!({ "name": "gamma" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    add_doc(&engine, "gamma rule", "gamma only", Some("gamma"), true);
    let beta = temp_repo("roots-superseded/beta");
    let gamma = temp_repo("roots-superseded/gamma");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-superseded-launch/nowhere")));
    let first = initialized_with(&server, json!({ "roots": { "listChanged": true } }));
    server.handle_message(&json!({
        "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
    }));
    let second = server.take_outgoing();
    assert_eq!(second.len(), 1, "{second:?}");
    assert_ne!(first[0]["id"], second[0]["id"]);
    let stale = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": first[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&gamma) }] }
    }));
    assert!(stale.is_none(), "{stale:?}");
    assert!(
        !session_prompt_of(&server).starts_with("Standing rulings for project gamma"),
        "a superseded reply moved the session"
    );
    server.handle_message(&json!({
        "jsonrpc": "2.0", "id": second[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
}

/// D314: no `roots/list` goes to a client that did not advertise `roots`,
/// nor from a launch directory inside a checkout, which already names the
/// project (D218). A reply to no request this server sent changes nothing
/// and is not answered, alone or inside a legacy batch.
#[test]
fn roots_are_asked_for_only_when_advertised_and_the_launch_directory_is_no_checkout() {
    let engine = engine();
    let nowhere = temp_workdir("roots-none/nowhere");
    let repo = temp_repo("roots-in-repo/repo");
    for (dir, caps) in [(nowhere.clone(), json!({})), (repo, json!({ "roots": {} }))] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir.clone()));
        let sent = initialized_with(&server, caps.clone());
        assert!(sent.is_empty(), "{dir:?} {caps}: {sent:?}");
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        assert!(server.take_outgoing().is_empty(), "{dir:?} {caps}");
    }

    let server = negotiated(&engine, Some("2025-03-26"));
    let stray = json!({ "jsonrpc": "2.0", "id": "tasqx-roots-1", "result": { "roots": [] } });
    assert!(server.handle_message(&stray).is_none());
    let reply = server
        .handle_message(&json!([stray, { "jsonrpc": "2.0", "id": 2, "method": "ping" }]))
        .expect("the ping is answered");
    assert_eq!(reply, json!([{ "jsonrpc": "2.0", "id": 2, "result": {} }]));
}

/// #810: a project named after a directory ABOVE the repo (`home`, `work`,
/// as on a GitHub runner's `/home/runner/work/<repo>/<repo>`) must not claim
/// the session; the repo's own name, then the default project, decide.
#[test]
fn a_project_named_after_an_ancestor_directory_does_not_take_over_the_session() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "home" })).unwrap();
    engine.project_create(&json!({ "name": "other" })).unwrap();
    engine.project_create(&json!({ "name": "src" })).unwrap();
    add_doc(&engine, "src rule", "subdir", Some("src"), true);
    add_doc(&engine, "alpha rule", "default", Some("alpha"), true);
    add_doc(&engine, "home rule", "ancestor", Some("home"), true);
    add_doc(&engine, "other rule", "repo", Some("other"), true);
    engine.project_use(&json!({ "name": "alpha" })).unwrap();

    // `.../home/runner/repo/src`: `home` is an ancestor, `repo` the checkout.
    // `src` is a project too, but the workdir's own name is not consulted
    // inside a repo.
    let sub = temp_repo("home/runner/repo").join("src");
    std::fs::create_dir_all(&sub).unwrap();
    // A non-repo directory under `home` has only its own name to offer.
    let plain = temp_workdir("home/plain/deep");
    // A checkout whose own name IS a project still wins.
    let own = temp_repo("home/runner/other");
    for (what, dir, want) in [
        ("ancestor of a repo", sub, "alpha"),
        ("ancestor of a plain dir", plain, "alpha"),
        ("the repo's own name", own, "other"),
    ] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
        let text = rulings_of(&server);
        assert!(
            text.contains(&format!("project {want} (")),
            "{what}:\n{text}"
        );
        assert!(
            !text.contains("home rule") && !text.contains("src rule"),
            "{what}:\n{text}"
        );
    }
}

/// D235: a launch directory that is not UTF-8 cannot be sent as `workdir`
/// without loss, so none is sent and `stale_refs` stays null.
#[cfg(unix)]
#[test]
fn a_non_utf8_workdir_sends_no_workdir() {
    use std::os::unix::ffi::OsStrExt;
    let engine = engine();
    let dir = temp_workdir("non-utf8").join(std::ffi::OsStr::from_bytes(b"repo\xff"));
    if std::fs::create_dir_all(dir.join(".git")).is_err() {
        return; // a filesystem that refuses the name has nothing to test
    }
    let id = engine
        .memory_add(&json!({ "title": "t", "body": "`src/gone.rs`" }))
        .unwrap()["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
    let out = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "tasqx_get_memory", "arguments": { "id": id } }
        }))
        .expect("a request");
    assert!(!is_error(&out), "{out}");
    assert!(tool_text(&out)["stale_refs"].is_null(), "{out}");
}

#[test]
fn with_no_project_inferred_only_unscoped_standing_docs_are_shown() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_archive(&json!({ "name": "alpha" })).unwrap();
    assert_eq!(engine.default_project().unwrap(), None);
    add_doc(&engine, "alpha rule", "scoped", Some("alpha"), true);
    add_doc(&engine, "global rule", "unscoped", None, true);

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(text.contains("no project inferred"), "{text}");
    assert!(text.contains("- global rule: unscoped"), "{text}");
    assert!(!text.contains("alpha rule"), "{text}");
}
