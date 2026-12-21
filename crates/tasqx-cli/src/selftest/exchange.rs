//! The client's side of MCP: the handshake, the tool list, and one task worked
//! from `add` to `complete`.

use std::path::Path;

use serde_json::{json, Value};

use super::clients::Client;
use super::{report, text};

/// One newline-delimited JSON-RPC connection to a server.
pub(super) trait Wire {
    fn send(&mut self, message: &Value) -> Result<(), String>;
    fn recv(&mut self) -> Result<Value, String>;
}

/// What one client's run got from the server, as far as it came.
#[derive(Default)]
pub(super) struct Seen {
    pub instructions: Option<String>,
    pub tools: Vec<Value>,
    pub steps: Vec<Value>,
}

struct Session<'a> {
    wire: &'a mut dyn Wire,
    root: String,
    id: i64,
}

/// Everything selftest says about one client, as `--json` prints it.
pub(super) fn check(client: &Client, wire: &mut dyn Wire, root: String) -> Value {
    let mut session = Session { wire, root, id: 0 };
    let mut seen = Seen::default();
    seen.steps = match session.connect(client, &mut seen) {
        Ok(()) => session.run_loop(&seen.tools),
        Err(e) => vec![report::failed_to_connect(&e)],
    };
    report::report(client, &seen)
}

impl Session<'_> {
    /// Send one request and return its `result`, answering what the server
    /// asks in between.
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        self.wire.send(
            &json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params }),
        )?;
        loop {
            let mut got = self.wire.recv()?;
            if got["jsonrpc"] != "2.0" {
                return Err(format!("{method}: a message without \"jsonrpc\": \"2.0\""));
            }
            if got["method"].is_string() {
                self.answer(&got)?;
            } else if got["id"] == self.id {
                if let Some(e) = got.get("error") {
                    return Err(format!("{method} was refused: {}", text(&e["message"])));
                }
                return match got["result"].take() {
                    Value::Object(result) => Ok(Value::Object(result)),
                    _ => Err(format!("{method} answered no result object")),
                };
            }
        }
    }

    fn answer(&mut self, asked: &Value) -> Result<(), String> {
        let Some(id) = asked.get("id") else {
            return Ok(());
        };
        let reply = if asked["method"] == "roots/list" {
            json!({ "jsonrpc": "2.0", "id": id,
                    "result": { "roots": [{ "uri": self.root, "name": "selftest" }] } })
        } else {
            json!({ "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "Method not found" } })
        };
        self.wire.send(&reply)
    }

    fn connect(&mut self, client: &Client, seen: &mut Seen) -> Result<(), String> {
        let hand = &client.handshake;
        let offers = if hand.roots {
            json!({ "roots": { "listChanged": true } })
        } else {
            json!({})
        };
        let version = client.smoke.as_ref().map_or("0", |s| s.version);
        let hello = self.request(
            "initialize",
            json!({
                "protocolVersion": hand.asks,
                "capabilities": offers,
                "clientInfo": { "name": hand.name, "version": version },
            }),
        )?;
        seen.instructions = hello["instructions"].as_str().map(str::to_string);
        check_hello(&hello, hand.accepts)?;
        self.wire
            .send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        let mut listed = self.request("tools/list", json!({}))?;
        if !listed["nextCursor"].is_null() {
            return Err("tools/list answered a nextCursor; selftest reads one page".to_string());
        }
        match listed["tools"].take() {
            Value::Array(tools) if !tools.is_empty() => seen.tools = tools,
            _ => return Err("tools/list answered no tools".to_string()),
        }
        Ok(())
    }

    /// Call a listed tool and return its text blocks. The server decides
    /// whether the arguments are right.
    fn call(&mut self, tools: &[Value], name: &str, args: Value) -> Result<Vec<String>, String> {
        if !tools.iter().any(|t| t["name"] == name) {
            return Err(format!("tools/list names no {name}"));
        }
        let got = self.request("tools/call", json!({ "name": name, "arguments": args }))?;
        let mut blocks = Vec::new();
        for block in got["content"].as_array().into_iter().flatten() {
            match (block["type"].as_str(), block["text"].as_str()) {
                (Some("text"), Some(said)) => blocks.push(said.to_string()),
                (Some("image" | "audio" | "resource" | "resource_link"), _) => {}
                _ => return Err(format!("{name} answered a content block MCP does not have")),
            }
        }
        match got.get("isError") {
            None | Some(Value::Bool(false)) => Ok(blocks),
            Some(Value::Bool(true)) => {
                Err(format!("{name} answered an error: {}", blocks.join(" ")))
            }
            Some(_) => Err(format!("{name} answered an isError that is not a boolean")),
        }
    }

    /// Take one task through [`STEPS`]. Nothing after a failed step is tried.
    fn run_loop(&mut self, tools: &[Value]) -> Vec<Value> {
        let mut id = String::new();
        let mut failed = false;
        let mut rows = Vec::new();
        for step in &STEPS {
            let (result, error) = if failed {
                ("skipped", None)
            } else {
                match self.take(step, tools, &mut id) {
                    Ok(()) => ("pass", None),
                    Err(e) => ("fail", Some(e)),
                }
            };
            failed |= result == "fail";
            rows.push(json!({ "step": step.name, "tool": step.tool,
                              "result": result, "error": error }));
        }
        rows
    }

    fn take(&mut self, step: &Step, tools: &[Value], id: &mut String) -> Result<(), String> {
        let blocks = self.call(tools, step.tool, (step.args)(id))?;
        let last = blocks.last().map_or("", String::as_str);
        let answer: Value = serde_json::from_str(last).unwrap_or(Value::Null);
        if step.name == "add" {
            *id = answer["short_id"].to_string();
        }
        let said = blocks.join("\n");
        if (step.holds)(id, &said, &answer) {
            Ok(())
        } else {
            Err(format!("{} answered something else: {said}", step.tool))
        }
    }
}

/// What a client needs of `initialize` before it asks for tools.
fn check_hello(hello: &Value, accepts: &[&str]) -> Result<(), String> {
    let version = text(&hello["protocolVersion"]);
    if !accepts.contains(&version.as_str()) {
        return Err(format!(
            "initialize answered MCP \"{version}\", which is not a revision known for this client"
        ));
    }
    if !hello["capabilities"]["tools"].is_object() {
        return Err("initialize declares no tools capability".to_string());
    }
    let info = &hello["serverInfo"];
    if !info["name"].is_string() || !info["version"].is_string() {
        return Err("initialize answered no serverInfo name and version".to_string());
    }
    Ok(())
}

const TITLE: &str = "tasqx selftest task";
const CHECK: &str = "the loop reaches complete";
const NOTE: &str = "selftest: annotated over MCP";

/// One call of the loop, and what its answer must say.
struct Step {
    name: &'static str,
    tool: &'static str,
    args: fn(id: &str) -> Value,
    /// Given the task's id, the answer's text, and its last block as JSON.
    holds: fn(id: &str, said: &str, answer: &Value) -> bool,
}

const STEPS: [Step; 7] = [
    Step {
        name: "add",
        tool: "tasqx_add_task",
        args: |_| json!({ "title": TITLE, "checks": [CHECK] }),
        holds: |_, _, answer| answer["short_id"].is_i64(),
    },
    Step {
        name: "next",
        tool: "tasqx_next",
        args: |_| json!({}),
        holds: |id, said, _| said.contains(&format!("#{id} ")) && said.contains(TITLE),
    },
    Step {
        name: "brief",
        tool: "tasqx_get_task",
        args: |id| json!({ "ref": id, "brief": true }),
        holds: |_, said, _| said.contains(TITLE) && said.contains(CHECK),
    },
    Step {
        name: "start",
        tool: "tasqx_start_task",
        args: |id| json!({ "ref": id, "claim": true }),
        holds: |_, _, answer| answer["status"] == "active",
    },
    Step {
        name: "annotate",
        tool: "tasqx_annotate_task",
        args: |id| json!({ "ref": id, "body": NOTE }),
        holds: |_, _, answer| answer["annotation"]["body"] == NOTE,
    },
    Step {
        name: "complete",
        tool: "tasqx_complete_task",
        args: |id| json!({ "ref": id, "checks_passed": ["1"] }),
        holds: |_, _, answer| answer["status"] == "done",
    },
    // `complete` said "done"; this is what the store holds.
    Step {
        name: "read back",
        tool: "tasqx_get_task",
        args: |id| json!({ "ref": id, "include_json": true }),
        holds: |_, _, task| {
            task["status"] == "done"
                && task["checks"][0]["state"] == "passed"
                && task["annotations"][0]["body"] == NOTE
        },
    },
];

/// `dir` as the `file://` URI a client names its root by.
pub(super) fn file_uri(dir: &Path) -> String {
    let path = dir.to_string_lossy().replace('\\', "/");
    let mut uri = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/:._-~".contains(&b) {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}
