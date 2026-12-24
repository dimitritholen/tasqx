//! The boundary: who may talk to the board, and which methods and params it lets
//! through.

use crate::support::{
    add, cookie, envelope, events, read_rig, rig, scratch, send, task, write, write_from, PAGE,
    TOKEN,
};
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use tasqx_core::board::{Board, BoardOptions, READ_METHODS, SET_FIELDS, WRITE_METHODS};
use tasqx_core::PARAMS;

// ---- security: the boundary, before anything else ---------------------------

#[test]
fn a_non_loopback_bind_is_refused() {
    for ip in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
    ] {
        let err = Board::bind(
            ip,
            0,
            BoardOptions {
                socket: "x".into(),
                token: TOKEN.into(),
                nonce: "n".into(),
                page: PAGE.into(),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .err()
        .unwrap_or_else(|| panic!("{ip} must be refused"));
        assert!(err.to_string().contains("loopback"), "{err}");
    }
}

#[test]
fn a_short_token_is_refused_at_bind() {
    let err = Board::bind(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        0,
        BoardOptions {
            socket: "x".into(),
            token: "short".into(),
            nonce: "n".into(),
            page: PAGE.into(),
        },
        Arc::new(AtomicBool::new(false)),
    )
    .err()
    .expect("a guessable token is no boundary");
    assert!(err.to_string().contains("token"), "{err}");
}

#[test]
fn a_missing_or_wrong_token_is_refused_on_every_route() {
    let r = rig();
    let wrong = format!("tasqx_board_{}=not-the-token-at-all!", r.port);
    for (method, path) in [("GET", "/"), ("GET", "/events"), ("POST", "/api")] {
        let none = send(r.port, method, path, &[], "{}");
        assert_eq!(none.status, 401, "{method} {path} with no cookie");
        let bad = send(r.port, method, path, &[("Cookie", &wrong)], "{}");
        assert_eq!(bad.status, 401, "{method} {path} with a wrong cookie");
        assert!(!bad.body.contains("board-test-page"), "{}", bad.body);
    }
    let bad_query = send(r.port, "GET", "/?token=wrong-wrong-wrong-wrong", &[], "");
    assert_eq!(bad_query.status, 401, "a wrong ?token= is no way in");
    assert!(bad_query.header("set-cookie").is_none());
}

#[test]
fn the_right_token_is_traded_for_a_strict_httponly_cookie() {
    let r = rig();
    let hand = send(r.port, "GET", &format!("/?token={TOKEN}"), &[], "");
    assert_eq!(hand.status, 302);
    assert_eq!(
        hand.header("location"),
        Some("/"),
        "the token leaves the URL"
    );
    let set = hand.header("set-cookie").expect("a cookie");
    assert!(set.starts_with(&cookie(r.port)), "{set}");
    assert!(
        set.contains("HttpOnly") && set.contains("SameSite=Strict"),
        "{set}"
    );

    let page = send(r.port, "GET", "/", &[("Cookie", &cookie(r.port))], "");
    assert_eq!(page.status, 200);
    assert!(page.body.contains("board-test-page"));
    let csp = page.header("content-security-policy").expect("a CSP");
    assert!(
        csp.contains("default-src 'none'") && csp.contains("nonce-nonce123"),
        "{csp}"
    );
    assert!(
        !csp.contains("http"),
        "the CSP names no remote origin: {csp}"
    );
    assert_eq!(page.header("cache-control"), Some("no-store"));
}

#[test]
fn a_foreign_origin_or_host_is_refused_even_with_the_token() {
    let r = rig();
    let c = cookie(r.port);
    for origin in [
        "http://evil.example",
        "null",
        "http://127.0.0.1:1",
        "https://localhost",
    ] {
        for (method, path) in [("GET", "/"), ("GET", "/events"), ("POST", "/api")] {
            let rep = send(
                r.port,
                method,
                path,
                &[("Cookie", &c), ("Origin", origin)],
                r#"{"method":"task.list"}"#,
            );
            assert_eq!(rep.status, 403, "{method} {path} from {origin}");
        }
    }
    // DNS rebinding: the attacker's hostname resolves to 127.0.0.1.
    let rebound = send(
        r.port,
        "GET",
        "/",
        &[
            ("Host", &format!("rebind.evil.example:{}", r.port)),
            ("Cookie", &c),
        ],
        "",
    );
    assert_eq!(rebound.status, 403, "a foreign Host is a rebinding page");
    let own = send(
        r.port,
        "GET",
        "/",
        &[
            ("Host", &format!("localhost:{}", r.port)),
            ("Origin", &format!("http://localhost:{}", r.port)),
            ("Cookie", &c),
        ],
        "",
    );
    assert_eq!(own.status, 200, "the board's own origin passes");
}

#[test]
fn no_write_method_is_reachable() {
    let r = rig();
    let c = cookie(r.port);
    // HTTP verbs that mean "change something".
    for method in ["PUT", "DELETE", "PATCH"] {
        for path in ["/", "/api", "/events"] {
            let rep = send(r.port, method, path, &[("Cookie", &c)], "{}");
            assert_eq!(rep.status, 405, "{method} {path}");
        }
    }
    assert_eq!(
        send(r.port, "GET", "/api", &[("Cookie", &c)], "").status,
        405
    );
    assert_eq!(
        send(r.port, "POST", "/", &[("Cookie", &c)], "{}").status,
        405
    );
}

/// The write allowlist is closed: every API method that is neither a listed
/// read nor a listed write is refused, from the board's own origin, with the
/// cookie, with a well-formed `ref` and `expected_rev` — and none runs.
#[test]
fn a_write_method_outside_the_allowlist_is_refused() {
    let r = rig();
    let (sid, rev) = add(&r.socket, "target");
    let before = events(&r.socket).len();
    for (method, _, _) in PARAMS {
        if READ_METHODS.contains(method) || WRITE_METHODS.iter().any(|(m, _)| m == method) {
            continue;
        }
        let rep = write(
            r.port,
            method,
            json!({ "ref": sid, "expected_rev": rev, "title": "smuggled" }),
        );
        assert_eq!(rep.status, 403, "{method} must be refused: {}", rep.body);
        assert_eq!(envelope(&rep)["ok"], json!(false), "{method}");
    }
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
}

/// D380: whether this computer syncs by itself is in its `config.toml`.
#[test]
fn a_browser_cannot_turn_automatic_sync_on_or_off() {
    let r = rig();
    let rep = write(r.port, "sync.automatic", json!({ "on": true }));
    assert_eq!(rep.status, 403, "{}", rep.body);
}

/// D357: a browser cannot have the daemon read a folder, and is not told
/// whether there is one.
#[test]
fn a_browser_cannot_have_a_folder_imported() {
    let r = rig();
    let dir = std::env::temp_dir().join(format!("tasqx-board-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# Secret\n\nhunter2").unwrap();
    let before = events(&r.socket).len();
    let real = write(r.port, "memory.import", json!({ "path": dir }));
    let gone = write(r.port, "memory.import", json!({ "path": dir.join("gone") }));
    assert_eq!((real.status, gone.status), (403, 403), "{}", real.body);
    assert_eq!(real.body, gone.body);
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Inside the allowlist, a param or a `set` field the board never sends is
/// refused, so `task.done {force}` or `task.modify {set:{title}}` cannot ride
/// in on a listed method.
#[test]
fn a_param_outside_the_allowlist_is_refused() {
    let r = rig();
    let (sid, rev) = add(&r.socket, "target");
    let before = events(&r.socket).len();
    for (method, params) in [
        (
            "task.done",
            json!({ "ref": sid, "expected_rev": rev, "force": true }),
        ),
        (
            "task.start",
            json!({ "ref": sid, "expected_rev": rev, "keep": true }),
        ),
        (
            "task.start",
            json!({ "ref": sid, "expected_rev": rev, "actor": "mcp:x" }),
        ),
        (
            "task.modify",
            json!({ "ref": sid, "expected_rev": rev, "set": { "title": "x" } }),
        ),
        (
            "task.modify",
            json!({ "ref": sid, "expected_rev": rev, "set": {} }),
        ),
        ("task.modify", json!({ "ref": sid, "expected_rev": rev })),
        ("task.stop", json!([sid, rev])),
        // The panel's writes (#639): no evidence, position, tombstone or title.
        (
            "check.set",
            json!({ "ref": sid, "expected_rev": rev, "check_id": "c", "state": "passed", "evidence": "x" }),
        ),
        (
            "annotation.add",
            json!({ "ref": sid, "expected_rev": rev, "body": "b", "created": "x" }),
        ),
        (
            "dependency.add",
            json!({ "ref": sid, "expected_rev": rev, "depends_on": 1, "force": true }),
        ),
        (
            "task.modify",
            json!({ "ref": sid, "expected_rev": rev, "set": { "tags": ["x"] } }),
        ),
    ] {
        let rep = write(r.port, method, params.clone());
        assert_eq!(rep.status, 400, "{method} {params}: {}", rep.body);
        assert_eq!(envelope(&rep)["error"]["code"], "bad_request");
    }
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
}

#[test]
fn a_write_without_expected_rev_is_refused() {
    let r = rig();
    let (sid, _) = add(&r.socket, "target");
    let before = events(&r.socket).len();
    for (method, _) in WRITE_METHODS {
        for params in [
            json!({ "ref": sid, "set": { "priority": "H" } }),
            json!({ "ref": sid, "expected_rev": null, "set": { "priority": "H" } }),
            json!({ "ref": sid, "expected_rev": "2", "set": { "priority": "H" } }),
            json!({ "expected_rev": 2, "set": { "priority": "H" } }),
        ] {
            let mut params = params;
            if *method != "task.modify" {
                params.as_object_mut().unwrap().remove("set");
            }
            let rep = write(r.port, method, params.clone());
            assert_eq!(rep.status, 400, "{method} {params}: {}", rep.body);
            assert_eq!(envelope(&rep)["error"]["code"], "bad_request");
        }
    }
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
}

/// A write needs the board's own Origin: a foreign one is a CSRF page, and a
/// missing one is not a browser on this page at all (reads still allow it).
#[test]
fn a_write_from_a_foreign_or_missing_origin_is_refused() {
    let r = rig();
    let (sid, rev) = add(&r.socket, "target");
    let before = events(&r.socket).len();
    for origin in [
        Some("http://evil.example"),
        Some("null"),
        Some("http://127.0.0.1:1"),
        None,
    ] {
        let rep = write_from(
            r.port,
            origin,
            "task.start",
            json!({ "ref": sid, "expected_rev": rev }),
        );
        assert_eq!(rep.status, 403, "{origin:?}: {}", rep.body);
    }
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
    assert_eq!(task(&r.socket, sid)["status"], "pending");
}

/// `--scope read` refuses every write server-side, however well-formed, and
/// still serves the reads.
#[test]
fn read_scope_refuses_every_write() {
    let r = read_rig();
    let (sid, rev) = add(&r.socket, "target");
    let before = events(&r.socket).len();
    for (method, _, _) in PARAMS {
        if READ_METHODS.contains(method) {
            continue;
        }
        let rep = write(
            r.port,
            method,
            json!({ "ref": sid, "expected_rev": rev, "set": { "priority": "H" } }),
        );
        assert_eq!(rep.status, 403, "{method}: {}", rep.body);
        if WRITE_METHODS.iter().any(|(m, _)| m == method) {
            assert!(rep.body.contains("--scope read"), "{method}: {}", rep.body);
        }
    }
    assert_eq!(events(&r.socket).len(), before, "the store did not change");
    let rep = write(r.port, "task.get", json!({ "ref": sid }));
    assert_eq!(rep.status, 200, "{}", rep.body);
}

#[test]
fn every_listed_method_and_param_is_a_real_api_one() {
    for m in READ_METHODS {
        assert!(PARAMS.iter().any(|(name, _, _)| name == m), "{m}");
    }
    for (m, keys) in WRITE_METHODS {
        let (_, api_keys, _) = PARAMS
            .iter()
            .find(|(name, _, _)| name == m)
            .unwrap_or_else(|| panic!("{m} is not an API method"));
        for k in *keys {
            assert!(api_keys.contains(k), "{m} takes no `{k}`");
        }
        assert!(
            keys.contains(&"expected_rev"),
            "{m} must carry expected_rev"
        );
    }
    assert_eq!(
        SET_FIELDS,
        ["priority", "wait", "scheduled", "due", "estimate"]
    );
}

/// A caller that never calls `with_writes` keeps phase 1's read-only board.
#[test]
fn a_board_is_read_only_until_writes_are_asked_for() {
    let shutdown = Arc::new(AtomicBool::new(false));
    let board = Board::bind(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        0,
        BoardOptions {
            socket: scratch().socket,
            token: TOKEN.into(),
            nonce: "n".into(),
            page: PAGE.into(),
        },
        shutdown.clone(),
    )
    .expect("bind loopback");
    let port = board.port();
    thread::spawn(move || board.serve());
    let rep = write(port, "task.start", json!({ "ref": 1, "expected_rev": 1 }));
    assert_eq!(rep.status, 403, "{}", rep.body);
    assert!(rep.body.contains("--scope read"), "{}", rep.body);
    shutdown.store(true, Ordering::SeqCst);
}
