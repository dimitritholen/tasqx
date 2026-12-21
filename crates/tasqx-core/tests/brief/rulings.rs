//! The rulings section (D246) a brief adds on request (D248).

use crate::brief;
use crate::common::{add_with as add, call, engine};
use serde_json::{json, Value};
use tasqx_core::Engine;

/// `rulings: true` adds `rulings_section`: `McpServer::rulings_section` for
/// this task, ranked and pinned as D246 says, text or null; without it the
/// brief is unchanged. `workdir` is the caller's directory, for the project.
#[test]
fn rulings_true_adds_the_d246_section_for_this_task_and_nothing_otherwise() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "alpha" })).expect("project");
    let t = add(
        &e,
        "rotate the release signing keys",
        json!({ "project": "alpha" }),
    );
    let before = brief(&e, t);
    assert!(before.get("rulings_section").is_none(), "{before}");

    let asked = |e: &Engine| {
        call(
            e,
            "task.brief",
            json!({ "ref": t, "rulings": true, "workdir": "/" }),
        )
        .expect("task.brief")
    };
    assert!(asked(&e)["rulings_section"].is_null(), "no rulings, null");

    call(
        &e,
        "memory.add",
        json!({ "title": "signing ruling", "body": "Keys rotate quarterly.",
                "standing": true }),
    )
    .expect("memory.add");
    let want = tasqx_core::McpServer::rulings_section(
        &e,
        Some(std::path::Path::new("/")),
        Some(&json!(t)),
    )
    .unwrap()
    .expect("a section");
    let got = asked(&e);
    assert_eq!(got["rulings_section"], json!(want));
    assert!(want.contains("Keys rotate quarterly."), "{want}");
    // `rulings: false` is the plain brief.
    let off = call(&e, "task.brief", json!({ "ref": t, "rulings": false })).unwrap();
    assert!(off.get("rulings_section").is_none(), "{off}");
}

/// D332: `memory.rulings` answers the brief's section, with the packer's
/// counts, and `max_bytes` bounds it at every size.
#[test]
fn memory_rulings_answers_the_briefs_section_and_max_bytes_is_a_hard_bound() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "alpha" })).expect("project");
    let t = add(&e, "rotate the keys", json!({ "project": "alpha" }));
    let ask = |p: Value| call(&e, "memory.rulings", p).expect("memory.rulings");

    let none = ask(json!({ "workdir": "/no/such/alpha" }));
    assert!(none["section"].is_null(), "{none}");
    assert_eq!(none["project"], "alpha", "{none}");
    assert_eq!(none["inference"], "working directory", "{none}");
    assert_eq!((&none["shown"], &none["bytes"]), (&json!(0), &json!(0)));

    for i in 0..30 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("ruling {i} é"), "body": "Keys rotate. ".repeat(20),
                    "project": "alpha", "standing": true }),
        )
        .expect("memory.add");
    }
    let whole = ask(json!({ "workdir": "/no/such/alpha", "ref": t }));
    let brief = call(
        &e,
        "task.brief",
        json!({ "ref": t, "rulings": true, "workdir": "/no/such/alpha" }),
    )
    .expect("task.brief");
    assert_eq!(whole["section"], brief["rulings_section"]);
    assert_eq!(whole["shown"], 30, "{whole}");
    assert_eq!(whole["omitted"], 0, "{whole}");
    let gists = whole["gist"].as_u64().unwrap();
    assert!(gists > 0 && gists < 30, "{whole}");

    for max in 0..2_000_u64 {
        let got = ask(json!({ "workdir": "/no/such/alpha", "max_bytes": max }));
        let len = got["section"].as_str().map_or(0, str::len) as u64;
        assert!(len <= max, "{len} bytes under max_bytes {max}: {got}");
        assert_eq!(got["bytes"], len, "{got}");
        assert_eq!(got["budget"], max, "{got}");
        assert_eq!(
            got["shown"].as_u64().unwrap() + got["omitted"].as_u64().unwrap(),
            30,
            "every ruling is listed or counted: {got}"
        );
    }
    let unknown = call(&e, "memory.rulings", json!({ "ref": 999 })).unwrap_err();
    assert_eq!(unknown.code, tasqx_core::ErrorCode::NotFound);
}
