//! The MCP server's stdio: one capped line in, one frame out, and a panic that
//! costs its own call only.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

/// D309: the longest stdin line `tasqx mcp serve` reads, newline included —
/// the daemon's frame cap (`MAX_FRAME_BYTES`), far past any real tool call. A
/// longer line is refused and skipped without being buffered, so a peer that
/// never sends `\n` cannot grow this process without bound.
pub(crate) const MCP_MAX_LINE_BYTES: usize = 1 << 20;

/// The read/dispatch/write half of `run_mcp_serve`, factored out so both the
/// panic containment and the stdin-failure diagnostic can be driven from tests
/// without a real process's stdio. `dispatch` is the injection seam: the server
/// passes `McpServer::handle_message`, tests pass a closure that panics; the
/// server passes [`MCP_MAX_LINE_BYTES`] as `max_line`, tests a small cap.
/// `unaddressed` spells the answer to a line whose `id` cannot be read; the
/// server passes `McpServer::unaddressed_error`, whose spelling depends on the
/// negotiated revision (D309). `outgoing` drains what the server sends
/// unprompted, a `roots/list` request (D314): each is its own line, written
/// after the reply to the message that queued it.
pub(crate) fn mcp_stdio_loop(
    reader: &mut impl BufRead,
    out: &mut impl Write,
    errs: &mut impl Write,
    max_line: usize,
    dispatch: impl Fn(&Value) -> Option<Value>,
    unaddressed: impl Fn(i64, String) -> Value,
    outgoing: impl Fn() -> Vec<Value>,
) {
    let mut line = Vec::new();
    // PowerShell puts one UTF-8 byte order mark in front of what it pipes.
    if matches!(reader.fill_buf(), Ok(b) if b.starts_with(b"\xEF\xBB\xBF")) {
        reader.consume(3);
    }

    loop {
        let resp = match read_capped_line(reader, &mut line, max_line) {
            Ok(StdinLine::Eof) => break, // EOF: peer closed stdin.
            Ok(StdinLine::TooLong) => Some(unaddressed(
                -32600,
                format!("Invalid Request: line exceeds the {max_line}-byte limit"),
            )),
            // D309: a byte that is not UTF-8 costs its line, not the session.
            Ok(StdinLine::Line) => match std::str::from_utf8(&line) {
                Err(e) => Some(unaddressed(
                    -32700,
                    format!("Parse error: invalid UTF-8: {e}"),
                )),
                Ok(text) if text.trim().is_empty() => continue,
                Ok(text) => match serde_json::from_str::<Value>(text.trim()) {
                    // Contain a dispatch panic the way the daemon does
                    // (daemon/connection.rs, `handle_conn`): this server runs unsupervised
                    // inside an agent's process, so a panic reachable from any
                    // tool call — today the recurrence overflow, tomorrow
                    // whatever a new verb introduces — must cost that one call,
                    // not the whole session. `AssertUnwindSafe` is required
                    // because rusqlite's `Connection` is not `RefUnwindSafe`,
                    // and sufficient because `MutationContext` rolls its
                    // `Transaction` back while unwinding and the `Engine` is
                    // held bare (no lock to poison, hence no `lock_recover`
                    // analogue here).
                    Ok(msg) => {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(&msg)))
                            .unwrap_or_else(|_| internal_errors(&msg))
                    }
                    Err(e) => Some(unaddressed(-32700, format!("Parse error: {e}"))),
                },
            },
            // A read failure ends the session, so it is the operator's last
            // chance to learn why: dropping `e` made an I/O fault on stdin
            // indistinguishable from the peer closing cleanly.
            Err(e) => {
                let _ = writeln!(errs, "tasqx mcp: stdin read failed: {e}");
                break;
            }
        };
        for frame in resp.into_iter().chain(outgoing()) {
            let _ = writeln!(out, "{}", serde_json::to_string(&frame).unwrap_or_default());
            let _ = out.flush();
        }
    }
}

/// What one capped read of stdin produced; a `Line`'s bytes are in the buffer.
pub(crate) enum StdinLine {
    Eof,
    Line,
    TooLong,
}

/// Read up to and including the next `\n` into `buf` as raw bytes, so a line
/// that is not UTF-8 is still a line. Past `max` bytes the rest of the line is
/// consumed and dropped, and the answer is `TooLong`.
pub(crate) fn read_capped_line(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<StdinLine> {
    buf.clear();
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(if buf.is_empty() {
                StdinLine::Eof
            } else {
                StdinLine::Line
            });
        }
        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.map_or(available.len(), |i| i + 1);
        if buf.len() + take > max {
            reader.consume(take);
            buf.clear();
            if newline.is_none() {
                skip_line(reader)?;
            }
            return Ok(StdinLine::TooLong);
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline.is_some() {
            return Ok(StdinLine::Line);
        }
    }
}

/// Consume the rest of an over-long line without keeping any of it.
fn skip_line(reader: &mut impl BufRead) -> std::io::Result<()> {
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(());
        }
        match available.iter().position(|&b| b == b'\n') {
            Some(i) => {
                reader.consume(i + 1);
                return Ok(());
            }
            None => {
                let n = available.len();
                reader.consume(n);
            }
        }
    }
}

/// The answer to a dispatch that panicked: an internal error for each request
/// in it. Gated on a present, non-null `id`: a notification is answered with
/// silence by contract, and an `id: null` error would put a frame nobody asked
/// for on the stdout channel reserved for responses. A batch (D309) has no `id`
/// of its own, so its requests are answered one by one. `McpServer` contains a
/// panic per batch member itself, so for a batch this is only the backstop for
/// one that escapes that.
fn internal_errors(msg: &Value) -> Option<Value> {
    let internal = |m: &Value| {
        m.get("id").filter(|id| !id.is_null()).map(|id| {
            json!({
                "jsonrpc": "2.0", "id": id.clone(),
                "error": { "code": -32603, "message": "internal error" }
            })
        })
    };
    match msg {
        Value::Array(batch) => {
            let replies: Vec<Value> = batch.iter().filter_map(internal).collect();
            (!replies.is_empty()).then_some(Value::Array(replies))
        }
        _ => internal(msg),
    }
}
