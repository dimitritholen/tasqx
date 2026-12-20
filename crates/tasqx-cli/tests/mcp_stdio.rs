//! `tasqx mcp serve` over its real stdio (D309): what a client that negotiated
//! one revision gets back for the lines the server cannot read or will not
//! take, spelt the way that revision's schema accepts.

mod common;

use common::scratch;
use serde_json::{json, Value};
use std::io::Write;

/// Run a real `tasqx mcp serve` over `lines` after an `initialize` asking for
/// `version`, returning every frame after the handshake's answer.
fn served(tag: &str, version: &str, lines: &[&[u8]]) -> Vec<Value> {
    let dir = scratch(tag);
    let mut child = common::bin(&dir, &dir.join("store.db"))
        .env_remove("TASQX_SOCK")
        .current_dir(&dir)
        .args(["mcp", "serve", "--scope", "write"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx mcp serve");
    let mut stdin = child.stdin.take().expect("stdin");
    let init = json!({"jsonrpc":"2.0","id":0,"method":"initialize",
                      "params":{"protocolVersion":version,"capabilities":{}}});
    writeln!(stdin, "{init}").unwrap();
    for line in lines {
        stdin.write_all(line).unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let frames: Vec<Value> = String::from_utf8(out.stdout)
        .expect("stdout is UTF-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("one JSON-RPC message per line"))
        .collect();
    assert_eq!(
        frames[0]["result"]["protocolVersion"], version,
        "{frames:?}"
    );
    frames[1..].to_vec()
}

const UNREADABLE: &[&[u8]] = &[
    b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}\n",
    b"not json\n",
    b"[]\n",
    b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
];

/// 2025-11-25's JSONRPCErrorResponse has an optional `id` that is a string or
/// a number, so the `"id": null` the server wrote for an unreadable line
/// failed its schema. Under it the `id` is left out.
#[test]
fn under_2025_11_25_an_unreadable_line_is_answered_without_an_id() {
    let frames = served("mcp-stdio-1125", "2025-11-25", UNREADABLE);
    assert_eq!(frames.len(), 4, "{frames:?}");
    for (f, code) in frames[..3].iter().zip([-32700, -32700, -32600]) {
        assert_eq!(f["error"]["code"], code, "{f}");
        assert!(f.get("id").is_none(), "{f}");
    }
    assert_eq!(frames[3]["id"], 2, "the session kept serving: {frames:?}");
}

/// Earlier revisions follow JSON-RPC 2.0, whose answer to an unreadable `id`
/// is `"id": null`.
#[test]
fn under_2025_06_18_an_unreadable_line_is_answered_with_a_null_id() {
    let frames = served("mcp-stdio-0618", "2025-06-18", UNREADABLE);
    assert_eq!(frames.len(), 4, "{frames:?}");
    for f in &frames[..3] {
        assert_eq!(f["id"], Value::Null, "{f}");
        assert!(f.get("id").is_some(), "{f}");
    }
    assert_eq!(frames[3]["id"], 2, "the session kept serving: {frames:?}");
}

/// D309: a batch is answered as an array only under the revision that defines
/// batching; under 2025-06-18 it is one Invalid Request.
#[test]
fn a_batch_is_an_array_under_2025_03_26_and_refused_under_2025_06_18() {
    let batch: &[&[u8]] = &[b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]\n"];
    let old = served("mcp-stdio-batch-0326", "2025-03-26", batch);
    assert_eq!(
        old,
        vec![json!([{ "jsonrpc": "2.0", "id": 1, "result": {} }])]
    );
    let new = served("mcp-stdio-batch-0618", "2025-06-18", batch);
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0]["error"]["code"], -32600, "{new:?}");
}
