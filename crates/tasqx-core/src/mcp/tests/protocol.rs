//! Client roots and batches.

use serde_json::json;

use super::super::jsonrpc::rpc_result;
use super::super::roots::file_uri_path;
use super::super::{McpServer, Scope};
use crate::engine::Engine;

/// D314: a root is a local directory only when its URI is `file://` with
/// no host or `localhost`, decodes to UTF-8 and names an absolute path.
#[test]
fn a_file_uri_root_decodes_to_a_local_absolute_path() {
    let abs = |unix: &str, win: &str| {
        Some(std::path::PathBuf::from(if cfg!(windows) {
            win
        } else {
            unix
        }))
    };
    if cfg!(windows) {
        assert_eq!(
            file_uri_path("file:///C:/Users/me/My%20Repo"),
            abs("", "C:/Users/me/My Repo")
        );
        assert_eq!(file_uri_path("file://localhost/d:/x"), abs("", "d:/x"));
        // VS Code-style clients encode the drive colon.
        assert_eq!(file_uri_path("file:///c%3A/src/x"), abs("", "c:/src/x"));
        // Review round 1, finding 4: after decoding, only a drive-rooted
        // path is local; a UNC share, a device path and a path with no
        // drive are not, however the URI spelled them.
        for bad in [
            "file:////server/share/repo",
            "file://localhost//server/share",
            "file:///%5C%5Cserver%5Cshare",
            "file:///%5C%5C%3F%5CC:%5Crepo",
            "file:///%5C%5C.%5Cpipe%5Cx",
            "file:///%2F%2Fserver/share",
            "file:///repo",
            "file:///C:",
            "file:///C:repo",
        ] {
            assert_eq!(file_uri_path(bad), None, "{bad}");
        }
    } else {
        assert_eq!(
            file_uri_path("file:///home/me/My%20Repo"),
            abs("/home/me/My Repo", "")
        );
        assert_eq!(file_uri_path("file://localhost/srv/x"), abs("/srv/x", ""));
    }
    for bad in [
        "https://example.com/repo",
        "file://server/share/repo",
        "file://",
        "file:///tmp/%zz",
        "file:///tmp/%+f",
        "file:///tmp/%2",
        "file:///tmp/%ff",
        "/home/me/repo",
    ] {
        assert_eq!(file_uri_path(bad), None, "{bad}");
    }
}

/// Finding from the round-1 review: the stdio loop caught a panic around
/// the whole batch, so a member that had already run (its write committed)
/// got `-32603` instead of its result, and the members after the panic
/// never ran, inviting a retry that repeats the write. Each member is now
/// contained on its own.
#[test]
fn a_panicking_batch_member_costs_only_that_member() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    let server = McpServer::new(&engine, Scope::Read);
    let ran = std::cell::RefCell::new(Vec::new());
    let reply = server
        .handle_batch_with(
            &[
                json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "method": "notifications/x" }),
                json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
            ],
            |m| {
                ran.borrow_mut().push(m["id"].clone());
                if m["id"] == json!(2) || m.get("id").is_none() {
                    panic!("simulated panic inside a batch member");
                }
                Some(rpc_result(m["id"].clone(), json!({})))
            },
        )
        .expect("answered");
    assert_eq!(
        reply,
        json!([
            { "jsonrpc": "2.0", "id": 1, "result": {} },
            { "jsonrpc": "2.0", "id": 2,
              "error": { "code": -32603, "message": "internal error" } },
            { "jsonrpc": "2.0", "id": 3, "result": {} }
        ])
    );
    assert_eq!(
        ran.borrow().len(),
        4,
        "every member ran: {:?}",
        ran.borrow()
    );
}
