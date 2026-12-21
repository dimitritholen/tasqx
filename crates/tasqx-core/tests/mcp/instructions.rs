//! The workflow text of the handshake: what `initialize` tells an agent to do,
//! per scope, and the `session` prompt that serves the same string.

use crate::common::engine;
use crate::rulings::add_doc;
use crate::session_project::temp_workdir;
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

/// The `instructions` string as a live server answers it over the wire, so
/// every claim below is about the handshake a host actually reads and not
/// about a helper nobody is wired to.
fn instructions_of(scope: Scope) -> String {
    let engine = engine();
    let server = McpServer::new(&engine, scope);
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        }))
        .expect("initialize is a request");
    init["result"]["instructions"]
        .as_str()
        .expect("initialize carries instructions as a string")
        .to_string()
}

/// Every `tasqx_…` run in a piece of prose, however it is punctuated around.
///
/// The same scan the guides' drift guard uses (`readme/links.rs`), kept regex-free
/// for the same reason: a tool name is an identifier run, and stopping at the
/// first character that cannot be in one is the whole parser.
pub(super) fn tool_names_in(text: &str) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("tasqx_") {
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(tail.len());
        let run = &tail[..end];
        if run.len() > "tasqx_".len() {
            named.push(run.to_string());
        }
        rest = &tail[end..];
    }
    named.sort();
    named.dedup();
    named
}

/// The MCP server tells a host what it CAN call and, until now, nothing told it
/// WHEN. `instructions` is the one in-band place a cross-tool workflow can live
/// — hosts such as Claude Code inject it into the agent's system prompt — so a
/// write-scoped handshake has to carry the whole loop: search, then track, then
/// write back.
#[test]
fn initialize_instructions_carry_the_write_scope_workflow() {
    let text = instructions_of(Scope::Write);
    assert!(!text.is_empty(), "instructions must not be an empty string");
    for phrase in [
        "tasqx_search_memory",
        "tasqx_start_task",
        "tasqx_complete_task",
        "tasqx_memory",
        "@working",
    ] {
        assert!(
            text.contains(phrase),
            "the write-scope instructions must name {phrase:?}:\n{text}"
        );
    }
}

/// Under a read-only scope the write tools are not in `tools/list`, so naming
/// one in the instructions is worse than saying nothing: it sends the agent at
/// a tool it will be refused, and the refusal is the first it hears of the
/// scope. The read variant says the scope out loud instead.
#[test]
fn initialize_instructions_under_read_scope_name_no_write_tool() {
    let text = instructions_of(Scope::Read);
    assert!(
        text.contains("tasqx_search_memory"),
        "the read-only instructions must still point at the one tool that works:\n{text}"
    );
    assert!(
        text.contains("read-only"),
        "the read-only instructions must say the server is read-only:\n{text}"
    );
    let roster = tasqx_core::mcp::tool_roster();
    let writes: Vec<&str> = roster
        .iter()
        .filter(|(_, write)| *write)
        .map(|(n, _)| *n)
        .collect();
    assert!(
        writes.len() >= 10,
        "the write half of the roster shrank to {writes:?} — an empty scan \
         must not pass as a clean one"
    );
    for name in writes {
        assert!(
            !text.contains(name),
            "the read-only instructions tell an agent to call {name:?}, which is \
             not listed under this scope:\n{text}"
        );
    }
}

/// The instructions are prose with no generator behind them, and a tool name
/// misspelled in them is a tool call that fails as `unknown tool` — in the
/// agent's system prompt, where nothing in the build would ever look. Both
/// scopes are scanned: the read variant drops two paragraphs, so a rename
/// could survive in exactly the half the other test does not read.
#[test]
fn initialize_instructions_name_only_tools_that_exist() {
    let roster = tasqx_core::mcp::tool_roster();
    for scope in [Scope::Read, Scope::Write] {
        let text = instructions_of(scope);
        let named = tool_names_in(&text);
        assert!(
            !named.is_empty(),
            "the scan of the {} instructions found only {named:?} — an empty \
             scan must not pass as a clean one",
            scope.as_str()
        );
        for name in &named {
            assert!(
                roster.iter().any(|(n, _)| n == name),
                "the {} instructions tell an agent to call {name:?}, which is not \
                 in the MCP roster: {:?}",
                scope.as_str(),
                roster.iter().map(|(n, _)| *n).collect::<Vec<_>>()
            );
        }
    }
}

/// [`instructions_of`] for a server the test built itself, so it can carry a
/// store and a working directory.
pub(super) fn instructions_from(server: &McpServer) -> String {
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        }))
        .expect("initialize is a request");
    init["result"]["instructions"]
        .as_str()
        .expect("initialize carries instructions as a string")
        .to_string()
}

/// #96/D157: with nothing standing and nothing topical to show, the handshake
/// is exactly D141's text — a store full of unscoped imported docs must not
/// start charging every prompt for them.
#[test]
fn initialize_instructions_on_an_empty_store_are_byte_identical_to_the_workflow_text() {
    let dir = temp_workdir("empty/sub");
    for filled in [false, true] {
        let engine = engine();
        if filled {
            add_doc(&engine, "an imported adr", "not standing", None, false);
        }
        for scope in [Scope::Read, Scope::Write] {
            for workdir in [None, Some(dir.clone())] {
                let server = McpServer::new(&engine, scope).with_workdir(workdir);
                assert_eq!(
                    instructions_from(&server),
                    tasqx_core::mcp::instructions(scope),
                    "filled={filled}, scope={}",
                    scope.as_str()
                );
            }
        }
    }
}

/// The write-scope instructions tell an agent to store a correction when it
/// lands (D222); the read-scope text names no write tool.
#[test]
fn write_instructions_say_to_store_a_correction_the_moment_it_lands() {
    assert!(instructions_of(Scope::Write).contains("the moment it lands"));
    assert!(!instructions_of(Scope::Read).contains("the moment it lands"));
}

// ---- the handshake as a prompt (D306) ------------------------------------------

/// D306: `prompts/get` of `session` on a server that already ran `initialize`.
fn session_prompt(server: &McpServer, id: u64) -> Value {
    server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": id, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .expect("prompts/get is a request")
}

/// D306: a client that drops `initialize.instructions` still lists one prompt,
/// and its text is the handshake string byte for byte, in either scope, rulings
/// included.
#[test]
fn the_session_prompt_is_the_handshake_instructions_byte_for_byte() {
    for scope in [Scope::Read, Scope::Write] {
        let engine = engine();
        add_doc(&engine, "never push to main", "branch first", None, true);
        let server = McpServer::new(&engine, scope);
        let init = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
            }))
            .unwrap();
        assert!(
            init["result"]["capabilities"]["prompts"].is_object(),
            "{init}"
        );
        let handshake = init["result"]["instructions"].as_str().unwrap();
        assert!(handshake.contains("never push to main"), "{handshake}");

        let listed = server
            .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "prompts/list" }))
            .unwrap();
        let prompts = listed["result"]["prompts"].as_array().expect("prompts");
        assert_eq!(prompts.len(), 1, "{listed}");
        assert_eq!(prompts[0]["name"], "session");
        assert!(prompts[0]["description"].is_string());

        let got = session_prompt(&server, 3);
        let messages = got["result"]["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 1, "{got}");
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"]["type"], "text");
        assert_eq!(messages[0]["content"]["text"].as_str().unwrap(), handshake);
    }
}

/// D306: a ruling stored after `initialize` reaches the prompt, which packs
/// afresh like `tasqx mcp instructions` does.
#[test]
fn the_session_prompt_packs_the_rulings_as_they_stand_now() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let before = instructions_from(&server);
    add_doc(&engine, "always rebase", "never merge commits", None, true);
    let got = session_prompt(&server, 2);
    let text = got["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(!before.contains("always rebase"));
    assert!(text.contains("always rebase"), "{text}");
}

/// D306: an unknown prompt name is a JSON-RPC invalid-params error, not an
/// empty prompt.
#[test]
fn an_unknown_prompt_name_is_invalid_params() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    for params in [json!({ "name": "nope" }), json!({})] {
        let resp = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 4, "method": "prompts/get", "params": params
            }))
            .unwrap();
        assert_eq!(resp["error"]["code"], -32602, "{resp}");
        assert!(resp.get("result").is_none());
    }
}
