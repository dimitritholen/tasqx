use super::clients::{Client, CLIENTS, IDS};
use super::exchange::{check, file_uri, Wire};
use super::*;
use crate::test_common::strip_sgr;
use crate::theme::{default_theme, ColorDepth};
use std::cell::RefCell;
use std::collections::VecDeque;
use tasqx_core::engine::Engine;
use tasqx_core::mcp::{McpServer, Scope};

/// A real `McpServer` in this process, with every frame it sends passed
/// through `edit` first: the drift a schema or server change would bring.
struct Edited<'e> {
    server: McpServer<'e>,
    frames: RefCell<VecDeque<Value>>,
    edit: &'e dyn Fn(&mut Value),
}

impl Wire for Edited<'_> {
    fn send(&mut self, message: &Value) -> Result<(), String> {
        let replies = self.server.handle_message(message);
        for mut frame in replies.into_iter().chain(self.server.take_outgoing()) {
            (self.edit)(&mut frame);
            self.frames.borrow_mut().push_back(frame);
        }
        Ok(())
    }

    fn recv(&mut self) -> Result<Value, String> {
        self.frames
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| "no answer in time".to_string())
    }
}

fn client(id: &str) -> &'static Client {
    CLIENTS.into_iter().find(|c| c.id == id).unwrap()
}

/// `id`'s report on a server whose frames went through `edit`.
fn with(id: &str, edit: &dyn Fn(&mut Value)) -> Value {
    let engine = Engine::open(":memory:").unwrap();
    let mut wire = Edited {
        server: McpServer::new(&engine, Scope::Write),
        frames: RefCell::default(),
        edit,
    };
    check(client(id), &mut wire, "file:///nowhere".to_string())
}

/// `id`'s report when `edit` changes one listed tool.
fn with_tool(id: &str, name: &str, edit: impl Fn(&mut Value)) -> Value {
    with(id, &|frame| {
        let tools = frame["result"]["tools"].as_array_mut();
        for tool in tools.into_iter().flatten() {
            if tool["name"] == name {
                edit(tool);
            }
        }
    })
}

/// What each client makes of `tasqx_work`, a tool the loop never calls, when
/// `edit` changes its input schema. Order: claude, codex, gemini, cursor.
fn schemas(edit: impl Fn(&mut Value)) -> [String; 4] {
    IDS.map(|id| {
        let r = with_tool(id, "tasqx_work", |tool| edit(&mut tool["inputSchema"]));
        text(&r["schema"]["result"])
    })
}

fn step<'r>(r: &'r Value, name: &str) -> &'r Value {
    let steps = r["loop"]["steps"].as_array().unwrap();
    steps.iter().find(|s| s["step"] == name).unwrap()
}

fn keywords(r: &Value, how: &str) -> Vec<String> {
    let found = r["schema"][how].as_array().unwrap();
    found.iter().map(|f| text(&f["keyword"])).collect()
}

/// No source says how Gemini takes `minimum` and `maximum` in a function
/// declaration, or how Cursor takes any keyword.
#[test]
fn todays_verdicts_say_unknown_where_no_source_decides() {
    let verdicts = IDS.map(|id| text(&with(id, &|_| {})["result"]));
    assert_eq!(verdicts, ["pass", "pass", "unknown", "unknown"]);
    let gemini = with("gemini", &|_| {});
    assert_eq!(keywords(&gemini, "unknown"), ["maximum", "minimum"]);
    assert_eq!(keywords(&gemini, "rejected"), Vec::<String>::new());
}

/// Each of these left Gemini at `pass` while it could not find a tool.
#[test]
fn a_listing_gemini_cannot_read_fails_and_names_the_tool() {
    let no_capability = with("gemini", &|frame| {
        if let Some(c) = frame["result"]["capabilities"].as_object_mut() {
            c.remove("tools");
        }
    });
    assert_eq!(no_capability["result"], "fail");
    let why = text(&step(&no_capability, "connect")["error"]);
    assert!(why.contains("tools capability"), "{why}");

    let null = |tool: &mut Value| tool["inputSchema"]["properties"] = Value::Null;
    let output = |tool: &mut Value| tool["outputSchema"] = json!({ "type": "string" });
    for (edit, keyword) in [
        (&null as &dyn Fn(&mut Value), "properties"),
        (&output, "type"),
    ] {
        let r = with_tool("gemini", "tasqx_work", edit);
        assert_eq!(r["result"], "fail", "{keyword}");
        assert_eq!(r["schema"]["rejected"][0]["tool"], "tasqx_work");
        assert_eq!(r["schema"]["rejected"][0]["keyword"], keyword);
    }

    let nameless = with_tool("gemini", "tasqx_work", |tool| {
        tool.as_object_mut().unwrap().remove("name");
    });
    assert_eq!(nameless["result"], "fail");
    let named = text(&nameless["schema"]["rejected"][0]["tool"]);
    assert!(named.starts_with("tool "), "{named}");
}

#[test]
fn a_schema_change_that_breaks_a_client_is_rejected_for_that_client() {
    assert_eq!(schemas(|s| s["type"] = json!("string")), ["rejected"; 4]);
    assert_eq!(schemas(|s| s["required"] = json!(true)), ["rejected"; 4]);
    // Boolean shorthand is valid JSON Schema, and it costs Gemini CLI and
    // Cursor the whole server.
    assert_eq!(
        schemas(|s| s["properties"]["ref"] = json!(true)),
        ["unknown", "accepted", "rejected", "rejected"]
    );
    assert_eq!(
        schemas(|s| s["properties"]["a b"] = json!({ "type": "string" })),
        ["rejected", "accepted", "unknown", "unknown"]
    );
}

#[test]
fn a_ref_must_have_its_target_in_the_schema() {
    let lost = |s: &mut Value| s["properties"]["ref"] = json!({ "$ref": "#/$defs/ref" });
    assert_eq!(schemas(lost), ["rejected"; 4]);
    let found = |s: &mut Value| {
        lost(s);
        s["$defs"] = json!({ "ref": { "type": "string" } });
    };
    assert_eq!(schemas(found)[..2], ["accepted", "accepted"]);
    // A URI fragment, an anchor and another document are not followed.
    for elsewhere in ["#/$defs/a%20b", "#ref", "other.json#/$defs/ref"] {
        let known = schemas(|s| s["properties"]["ref"] = json!({ "$ref": elsewhere }));
        assert!(!known.contains(&"rejected".to_string()), "{elsewhere}");
    }
}

/// Gemini CLI rewrites a list only when it is a type's name and "null".
#[test]
fn a_type_list_is_nullable_only_beside_the_name_of_a_type() {
    let listed = |list: Value| {
        with_tool("gemini", "tasqx_work", |tool| {
            tool["inputSchema"]["properties"]["ref"] = json!({ "type": list });
        })
    };
    let nullable = listed(json!(["string", "null"]));
    assert!(keywords(&nullable, "changed").contains(&"type (list with null)".to_string()));
    let odd = listed(json!(["null", 7]));
    assert!(keywords(&odd, "unknown").contains(&"type (list)".to_string()));
}

#[test]
fn what_a_client_rewrites_or_drops_is_reported_and_is_not_a_failure() {
    let codex = with("codex", &|_| {});
    assert_eq!(keywords(&codex, "changed"), ["maximum", "minimum"]);
    assert_eq!(codex["result"], "pass");

    let claude = with_tool("claude", "tasqx_work", |tool| {
        tool["inputSchema"]["anyOf"] = json!([{ "required": ["ref"] }]);
    });
    assert_eq!(keywords(&claude, "changed"), ["anyOf"]);
    assert_eq!(claude["result"], "pass");

    // Codex can keep `encrypted`, so it is not among what it drops.
    let marked = with_tool("codex", "tasqx_work", |tool| {
        tool["inputSchema"]["properties"]["ref"]["encrypted"] = json!(true);
    });
    assert_eq!(keywords(&marked, "unknown"), ["encrypted"]);
}

/// The server decides whether a call is right: leaving an optional argument
/// out of an open schema does not make it wrong.
#[test]
fn a_valid_call_passes_when_the_schema_does_not_list_its_argument() {
    let r = with_tool("claude", "tasqx_start_task", |tool| {
        let props = tool["inputSchema"]["properties"].as_object_mut().unwrap();
        props.remove("claim").unwrap();
    });
    assert_eq!(r["result"], "pass", "{:#}", r["loop"]);
}

#[test]
fn the_loop_stops_at_a_tool_that_is_gone_or_answers_wrongly() {
    let gone = with_tool("claude", "tasqx_next", |tool| {
        tool["name"] = json!("tasqx_later")
    });
    assert_eq!(gone["result"], "fail");
    assert_eq!(step(&gone, "add")["result"], "pass");
    assert_eq!(step(&gone, "next")["result"], "fail");
    assert_eq!(step(&gone, "read back")["result"], "skipped");

    let on_next = |edit: fn(&mut Value)| {
        with("codex", &move |frame| {
            let said = text(&frame["result"]["content"][0]["text"]);
            if said.starts_with("## Next") {
                edit(&mut frame["result"]);
            }
        })
    };
    let refused = on_next(|result| result["isError"] = json!(true));
    assert_eq!(step(&refused, "next")["result"], "fail");
    let words = on_next(|result| result["isError"] = json!("false"));
    assert_eq!(step(&words, "next")["result"], "fail");
    let null = on_next(|result| result["isError"] = Value::Null);
    assert_eq!(step(&null, "next")["result"], "fail");
    let odd = on_next(|result| result["content"][0]["type"] = json!("words"));
    assert_eq!(step(&odd, "next")["result"], "fail");

    // `complete` says done, and the store says otherwise.
    let forgot = with("codex", &|frame| {
        let blocks = frame["result"]["content"].as_array_mut();
        for b in blocks.into_iter().flatten() {
            let said = text(&b["text"]).replace("\"state\":\"passed\"", "\"state\":\"open\"");
            b["text"] = json!(said);
        }
    });
    assert_eq!(step(&forgot, "read back")["result"], "fail");
}

#[test]
fn an_answer_that_is_not_json_rpc_fails() {
    let r = with("gemini", &|frame| {
        frame.as_object_mut().unwrap().remove("jsonrpc");
    });
    assert_eq!(r["result"], "fail");
    let why = text(&step(&r, "connect")["error"]);
    assert!(why.contains("jsonrpc"), "{why}");
}

#[test]
fn a_revision_the_client_supports_is_taken_and_another_is_not() {
    let answering = |version: &'static str| {
        with("gemini", &move |frame| {
            if frame["result"]["protocolVersion"].is_string() {
                frame["result"]["protocolVersion"] = json!(version);
            }
        })
    };
    assert_eq!(answering("2025-06-18")["loop"]["result"], "pass");
    let other = answering("1999-01-01");
    assert_eq!(step(&other, "connect")["result"], "fail");
    assert_eq!(other["result"], "fail");
}

/// A client that reads one page would miss the rest; and what `initialize`
/// said stays known when the list fails.
#[test]
fn a_paged_or_failed_list_fails_and_keeps_the_instructions() {
    let paged = |frame: &mut Value| {
        if frame["result"]["tools"].is_array() {
            frame["result"]["nextCursor"] = json!("2");
        }
    };
    let empty = |frame: &mut Value| {
        if frame["result"]["tools"].is_array() {
            frame["result"]["tools"] = json!([]);
        }
    };
    for edit in [&paged as &dyn Fn(&mut Value), &empty] {
        let r = with("codex", edit);
        assert_eq!(r["result"], "fail");
        assert_eq!(r["instructions"]["reach"], "expected");
        assert_eq!(r["roster"]["tools"], 0);
    }
}

#[test]
fn instructions_count_when_what_the_loop_needs_survives_the_cut() {
    let sending = |edit: fn(&str) -> String| {
        with("claude", &move |frame| {
            if let Some(said) = frame["result"]["instructions"].as_str() {
                frame["result"]["instructions"] = json!(edit(said));
            }
        })
    };
    let blank = sending(|_| "  \n ".to_string());
    assert_eq!(blank["instructions"]["reach"], "missing");
    assert_eq!(blank["result"], "fail");
    // Claude Code keeps 4,096 characters by default, and the note says so.
    let note = text(&with("claude", &|_| {})["instructions"]["note"]);
    assert!(note.contains("default limit of 4,096"), "{note}");
    let late = sending(|said| format!("{}{said}", "x".repeat(4_000)));
    assert_eq!(late["instructions"]["reach"], "cut");
    assert_eq!(late["result"], "fail");
    let long = sending(|said| format!("{said}{}", "x".repeat(4_000)));
    assert_eq!(long["instructions"]["reach"], "expected");
    assert_eq!(long["result"], "pass");
}

#[test]
fn a_root_is_named_by_a_uri() {
    assert_eq!(file_uri(Path::new("/tmp/a b")), "file:///tmp/a%20b");
    assert_eq!(file_uri(Path::new("C:\\t\\é")), "file:///C:/t/%C3%A9");
}

#[test]
fn no_line_is_wider_than_the_terminal_passing_or_failing() {
    let good: Vec<Value> = IDS.iter().map(|id| with(id, &|_| {})).collect();
    let bad: Vec<Value> = IDS
        .iter()
        .map(|id| {
            with(id, &|frame| {
                let tools = frame["result"]["tools"].as_array_mut();
                for tool in tools.into_iter().flatten() {
                    tool["inputSchema"]["type"] = json!("string");
                }
            })
        })
        .collect();
    let screen = |cols: usize, unicode: bool, reports: &[Value]| {
        let caps = Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode,
        };
        let ctx = Ctx::new(default_theme(), caps).with_cols(cols);
        strip_sgr(&screen::render(&ctx, reports))
    };
    for reports in [&good, &bad] {
        for cols in [40, 56, 80, 140] {
            let out = screen(cols, true, reports);
            for line in out.lines() {
                assert!(crate::render::width(line) <= cols, "{cols}: {line:?}");
                assert_eq!(line, line.trim_end(), "trailing blanks");
            }
            // The verdict is the column no width gives up.
            assert!(out.contains("RESULT"), "{out}");
        }
    }
    assert!(screen(80, false, &good).is_ascii());
    let red = screen(80, true, &bad);
    assert!(red.starts_with("4 failed\n"), "{red}");
    assert!(red.contains("Rejects 11 more, listed in --json."), "{red}");
}
