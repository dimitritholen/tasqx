//! `mcp serve` over stdio, its flags, and the line `watch` prints.

use clap::Parser;
use serde_json::{json, Value};

use crate::command::{Cli, Command, Mcp, McpAction};
use crate::serve::{mcp_stdio_loop, watch_stream_line, MCP_MAX_LINE_BYTES};

/// #249: the daemon announces a congested subscriber's loss with a gap
/// frame carrying the exact count, and the non-TTY renderer read `op` and
/// `short_id` and nothing else — so the line a script saw was
/// `task.changed op=gap`, the one field that made the frame actionable
/// dropped at the last hop. The count must render, and must keep rendering
/// without something going red.
#[test]
fn the_watch_stream_renders_the_dropped_count_it_used_to_print_away() {
    assert_eq!(
        watch_stream_line(&json!({ "op": "gap", "dropped": 372 })),
        "task.changed op=gap dropped=372",
        "the daemon computed, sent and logged this number; the renderer \
         is not where it dies"
    );
    assert_eq!(
        watch_stream_line(&json!({ "op": "add", "short_id": 7 })),
        "task.changed op=add short_id=7",
        "ordinary events are unchanged"
    );
    assert_eq!(
        watch_stream_line(&json!({})),
        "task.changed op=change",
        "a frame with no fields still renders a line"
    );
}

#[test]
fn mcp_serve_takes_an_explicit_scope_with_a_read_only_default() {
    for (args, expected) in [
        (vec!["tasqx", "mcp", "serve"], "read"),
        (vec!["tasqx", "mcp", "serve", "--scope", "read"], "read"),
        (vec!["tasqx", "mcp", "serve", "--scope", "write"], "write"),
    ] {
        let cli = Cli::try_parse_from(args).expect("explicit MCP scope should parse");
        match cli.command.expect("mcp command") {
            Command::Mcp(Mcp {
                action: McpAction::Serve { scope, .. },
            }) => {
                assert_eq!(scope, expected);
            }
            _ => panic!("expected mcp serve"),
        }
    }
}

/// D291: the legacy aliases are listed only on request, and `--tools core`
/// trims the listing to the work-session tools; both default off/full.
#[test]
fn mcp_serve_takes_legacy_tools_and_a_tool_profile() {
    for (args, legacy, profile) in [
        (vec!["tasqx", "mcp", "serve"], false, "full"),
        (
            vec!["tasqx", "mcp", "serve", "--legacy-tools"],
            true,
            "full",
        ),
        (
            vec!["tasqx", "mcp", "serve", "--tools", "core"],
            false,
            "core",
        ),
    ] {
        let cli = Cli::try_parse_from(args).expect("mcp serve flags should parse");
        match cli.command.expect("mcp command") {
            Command::Mcp(Mcp {
                action:
                    McpAction::Serve {
                        legacy_tools,
                        tools,
                        ..
                    },
            }) => {
                assert_eq!(legacy_tools, legacy);
                assert_eq!(tools, profile);
            }
            _ => panic!("expected mcp serve"),
        }
    }
    assert!(Cli::try_parse_from(["tasqx", "mcp", "serve", "--tools", "most"]).is_err());
}

/// Run the stdio loop over a canned input, returning `(stdout, stderr)`.
fn drive_mcp_loop(input: &str, dispatch: impl Fn(&Value) -> Option<Value>) -> (String, String) {
    let mut reader = std::io::BufReader::new(input.as_bytes());
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    mcp_stdio_loop(
        &mut reader,
        &mut out,
        &mut errs,
        MCP_MAX_LINE_BYTES,
        dispatch,
        null_id_error,
        Vec::new,
    );
    (
        String::from_utf8(out).expect("stdout frames are UTF-8"),
        String::from_utf8(errs).expect("diagnostics are UTF-8"),
    )
}

/// A panic in one tool call must cost that one call, not the session. The
/// MCP server runs unsupervised inside an agent's process, so it mirrors the
/// daemon's dispatch containment: without it the whole process dies and the
/// agent sees tasqx vanish mid-conversation with no JSON-RPC error to
/// explain it — indistinguishable from a transport fault.
#[test]
fn a_panicking_mcp_dispatch_becomes_an_internal_error_and_the_session_survives() {
    let (out, _errs) = drive_mcp_loop(
        "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\"}\n\
         {\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"ping\"}\n",
        |msg| {
            if msg["id"] == json!(7) {
                panic!("simulated panic reachable from a tool call");
            }
            Some(json!({ "jsonrpc": "2.0", "id": msg["id"].clone(), "result": {} }))
        },
    );

    let frames: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).expect("every stdout frame is JSON"))
        .collect();
    assert_eq!(
        frames.len(),
        2,
        "expected one frame per request, got {out:?}"
    );
    assert_eq!(frames[0]["id"], json!(7));
    assert_eq!(frames[0]["error"]["code"], json!(-32603));
    // The request after the panicking one is still answered: the loop kept
    // reading rather than the process disappearing.
    assert_eq!(frames[1]["id"], json!(8));
    assert!(frames[1].get("result").is_some(), "id 8 should be a result");
}

/// The error envelope is gated on a present, non-null `id`: `handle_message`
/// returns `None` for notifications on purpose, and an unsolicited
/// `id: null` error would put a frame nobody asked for on the stdout channel
/// the module doc reserves for responses.
#[test]
fn a_panicking_mcp_notification_emits_nothing_on_stdout() {
    for msg in [
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"notifications/cancelled\"}",
    ] {
        let (out, _errs) = drive_mcp_loop(&format!("{msg}\n"), |_| {
            panic!("simulated panic while handling a notification");
        });
        assert!(out.is_empty(), "notification produced a response: {out:?}");
    }
}

/// A read failure ends the session, so it is the last thing the operator can
/// learn anything from: swallowing the error leaves an I/O fault on stdin
/// looking exactly like a clean EOF.
#[test]
fn a_failed_stdin_read_is_reported_on_stderr_before_the_loop_ends() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("pipe broke"))
        }
    }
    let mut reader = std::io::BufReader::new(Broken);
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    mcp_stdio_loop(
        &mut reader,
        &mut out,
        &mut errs,
        MCP_MAX_LINE_BYTES,
        |_| panic!("dispatch must not be reached for an unreadable stream"),
        null_id_error,
        Vec::new,
    );

    let errs = String::from_utf8(errs).expect("diagnostics are UTF-8");
    assert!(
        errs.contains("tasqx mcp: stdin read failed: pipe broke"),
        "read failure went unreported: {errs:?}"
    );
    assert!(out.is_empty(), "nothing belongs on stdout: {out:?}");
}

/// D314: a request the server queues while handling a line (`roots/list`
/// on `notifications/initialized`) goes out on its own line after that
/// line's reply, and a line with no reply still sends it.
#[test]
fn a_queued_server_request_is_written_after_the_reply_on_its_own_line() {
    let queued = std::cell::RefCell::new(Vec::new());
    let mut reader = std::io::BufReader::new(&b"{\"id\":1}\n{\"note\":true}\n"[..]);
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    mcp_stdio_loop(
        &mut reader,
        &mut out,
        &mut errs,
        MCP_MAX_LINE_BYTES,
        |m| {
            queued.borrow_mut().push(json!({ "req": m.clone() }));
            m.get("id").map(|id| json!({ "reply": id }))
        },
        null_id_error,
        || std::mem::take(&mut *queued.borrow_mut()),
    );
    let frames: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("one JSON value per line"))
        .collect();
    assert_eq!(
        frames,
        vec![
            json!({ "reply": 1 }),
            json!({ "req": { "id": 1 } }),
            json!({ "req": { "note": true } }),
        ]
    );
}

/// The answer to a line whose `id` cannot be read, as JSON-RPC 2.0 spells
/// it; the server's own depends on the negotiated revision (D309).
fn null_id_error(code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": message } })
}

/// Frames of a canned byte input, one JSON value per stdout line.
fn mcp_frames(input: &[u8], max: usize) -> Vec<Value> {
    let mut reader = std::io::BufReader::with_capacity(16, input);
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    mcp_stdio_loop(
        &mut reader,
        &mut out,
        &mut errs,
        max,
        |msg| Some(json!({ "jsonrpc": "2.0", "id": msg["id"].clone(), "result": {} })),
        null_id_error,
        Vec::new,
    );
    String::from_utf8(out)
        .expect("stdout frames are UTF-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("every stdout frame is JSON"))
        .collect()
}

/// D309: one byte that is not UTF-8 ended the session, because `read_line`
/// fails on it and the loop broke. It is a Parse error for that line, and
/// the next request is still served.
#[test]
fn an_invalid_utf8_line_is_a_parse_error_and_the_session_survives() {
    let frames = mcp_frames(
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}\n\
          {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
        MCP_MAX_LINE_BYTES,
    );
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert_eq!(frames[0]["id"], Value::Null);
    assert_eq!(frames[0]["error"]["code"], json!(-32700));
    assert_eq!(frames[1]["id"], json!(2));
}

/// D309: stdin had no line cap, so a peer that never sent `\n` grew the
/// buffer without bound. A line past the cap is refused, its bytes are
/// skipped rather than kept, and the next line is served.
#[test]
fn a_line_over_the_cap_is_refused_and_the_next_line_is_served() {
    let long = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"pad\":\"{}\"}}\n",
        "x".repeat(200)
    );
    let fits = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
    let frames = mcp_frames(format!("{long}{fits}").as_bytes(), 64);
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert_eq!(frames[0]["id"], Value::Null);
    assert_eq!(frames[0]["error"]["code"], json!(-32600));
    assert!(
        frames[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("64"),
        "the refusal names the cap: {frames:?}"
    );
    assert_eq!(frames[1]["id"], json!(2));

    // Exactly at the cap, newline included, is still a line.
    let at_cap = mcp_frames(fits.as_bytes(), fits.len());
    assert_eq!(at_cap[0]["id"], json!(2), "{at_cap:?}");
    // A capped line with no newline before EOF is refused too.
    let tail = mcp_frames(long.trim_end().as_bytes(), 64);
    assert_eq!(tail[0]["error"]["code"], json!(-32600), "{tail:?}");
}

/// D309: every answer to a line whose `id` cannot be read (not UTF-8, past
/// the cap, not JSON) is spelt by the session, because 2025-11-25 wants the
/// `id` left out where earlier revisions want `null`. The loop wrote
/// `"id": null` itself, whatever had been negotiated.
#[test]
fn an_unreadable_line_is_answered_in_the_sessions_own_spelling() {
    let mut reader = std::io::BufReader::new(&b"\xff\nnot json\n{\"pad\":\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"}\n"[..]);
    let (mut out, mut errs) = (Vec::new(), Vec::new());
    mcp_stdio_loop(
        &mut reader,
        &mut out,
        &mut errs,
        64,
        |_| panic!("no line here is dispatched"),
        |code, message| json!({ "jsonrpc": "2.0", "error": { "code": code, "message": message } }),
        Vec::new,
    );
    let frames: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let codes: Vec<&Value> = frames.iter().map(|f| &f["error"]["code"]).collect();
    assert_eq!(
        codes,
        [&json!(-32700), &json!(-32700), &json!(-32600)],
        "{frames:?}"
    );
    assert!(frames.iter().all(|f| f.get("id").is_none()), "{frames:?}");
}

/// A panic while serving a batch has no single `id` to answer, and an array
/// has none at all, so it got silence. Each request in it gets its own
/// internal error instead.
#[test]
fn a_panicking_batch_answers_each_of_its_requests() {
    let (out, _errs) = drive_mcp_loop(
        "[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"},\
          {\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}]\n",
        |_| panic!("simulated panic inside a batch"),
    );
    let frame: Value = serde_json::from_str(out.trim()).expect("one JSON frame");
    assert_eq!(
        frame,
        json!([{ "jsonrpc": "2.0", "id": 1,
        "error": { "code": -32603, "message": "internal error" } }])
    );
}

#[test]
fn removed_mcp_token_forms_are_rejected_even_when_the_value_looks_plausible() {
    assert!(Cli::try_parse_from(["tasqx", "mcp", "token", "--scope", "read"]).is_err());
    for token in ["tasqx_mcp_write_", "tasqx_mcp_write_anything", "random"] {
        assert!(
            Cli::try_parse_from(["tasqx", "mcp", "serve", "--token", token]).is_err(),
            "removed token form unexpectedly accepted {token:?}"
        );
    }
}
