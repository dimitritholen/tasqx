//! What a call adds to its arguments, and how its view is fitted.

use serde_json::{json, Value};

use super::super::fit_task::view_only_text;
use super::super::limits::RESPONSE_BUDGET_BYTES;
use super::super::listing::tool_specs;
use super::super::{McpServer, Scope};
use super::engine;
use crate::dispatch::dispatch;

/// The response budget counts the notice the response adds.
///
/// `fit_to_budget` measured the bare view and the JSON-omission sentence
/// was appended afterwards, so a view landing within that sentence's
/// length of the limit shipped over it — the payload bound defeated by the
/// text explaining the payload bound. The window is narrower than any
/// hand-written fixture would reliably hit, so the fixture is searched for.
///
/// Driven with `include_json: true` since D151: the notice exists only on
/// that path now, and this test is about the notice.
#[test]
fn a_view_that_only_fits_without_its_own_notice_is_still_shrunk() {
    let notice = view_only_text("").len();
    assert!(
        notice > 0,
        "the notice must cost something to be worth guarding"
    );

    // Two annotations: an old fat one and a new small one, with the fat
    // body sized so the two-annotation view lands in the danger window —
    // under the budget on its own, over it once the notice is added.
    let target = RESPONSE_BUDGET_BYTES - notice / 2;
    let (mut lo, mut hi) = (1usize, RESPONSE_BUDGET_BYTES);
    let mut fixture = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let e = engine();
        e.task_add(&json!({ "title": "boundary" })).expect("task");
        e.annotation_add(&json!({ "ref": 1, "body": "x".repeat(mid) }))
            .expect("the old fat one");
        e.annotation_add(&json!({ "ref": 1, "body": "the newest, and small" }))
            .expect("the new small one");
        let full = dispatch(&e, "task.get", &json!({ "ref": 1 })).expect("get");
        let len = crate::markdown::task_detail(&full, &iso_opts()).len();
        if len <= target {
            fixture = Some((mid, len));
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    let (body, view_len) = fixture.expect("a body size landing under the budget exists");
    assert!(
        view_len > RESPONSE_BUDGET_BYTES - notice,
        "the search did not reach the window this guards: view {view_len}, budget \
         {RESPONSE_BUDGET_BYTES}, notice {notice}"
    );

    let e = engine();
    e.task_add(&json!({ "title": "boundary" })).expect("task");
    e.annotation_add(&json!({ "ref": 1, "body": "x".repeat(body) }))
        .expect("the old fat one");
    e.annotation_add(&json!({ "ref": 1, "body": "the newest, and small" }))
        .expect("the new small one");
    let server = McpServer::new(&e, Scope::Read);
    let out = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "tasqx_get_task",
                "arguments": { "ref": 1, "include_json": true }
            }
        }))
        .expect("tools/call is a request");
    let bytes: usize = out["result"]["result"]["content"]
        .as_array()
        .or_else(|| out["result"]["content"].as_array())
        .expect("content blocks")
        .iter()
        .map(|b| b["text"].as_str().unwrap_or("").len())
        .sum();
    assert!(
        bytes <= RESPONSE_BUDGET_BYTES,
        "the finished response is {bytes} bytes against a {RESPONSE_BUDGET_BYTES} budget: \
         the notice was added after the fit was decided"
    );
}

fn iso_opts() -> crate::markdown::DetailOpts {
    crate::markdown::DetailOpts {
        time: crate::markdown::TimeFormat::Iso,
        now: jiff::Timestamp::UNIX_EPOCH,
    }
}

/// The rev pin is the one `Prep` rewrite with no observable effect outside
/// a race, so it is pinned here on `prepare_args` itself.
#[test]
fn the_rev_pinning_tools_pin_an_omitted_expected_rev_and_keep_a_named_one() {
    let e = engine();
    dispatch(&e, "task.add", &json!({ "title": "t" })).expect("seed a task");
    dispatch(
        &e,
        "task.modify",
        &json!({ "ref": 1, "set": { "priority": "H" } }),
    )
    .expect("bump the task rev");
    let doc = dispatch(&e, "memory.add", &json!({ "title": "t", "body": "b" }))
        .expect("seed a doc")["id"]
        .clone();
    dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
    let server = McpServer::new(&e, Scope::Write);
    let rev_of = |method: &str, args: Value| dispatch(&e, method, &args).unwrap()["_rev"].clone();
    let cases = [
        (
            "tasqx_modify_task",
            json!({ "ref": 1 }),
            rev_of("task.get", json!({ "ref": 1 })),
        ),
        (
            "tasqx_update_annotation",
            json!({ "ref": 1 }),
            rev_of("task.get", json!({ "ref": 1 })),
        ),
        (
            "tasqx_update_memory",
            json!({ "id": doc }),
            rev_of("memory.get", json!({ "id": doc })),
        ),
        (
            "tasqx_update_note",
            json!({ "id": 1 }),
            rev_of("note.get", json!({ "id": 1 })),
        ),
    ];
    for (tool, args, rev) in cases {
        assert!(rev.is_i64(), "{tool}: the seeded entity has a rev");
        let spec = tool_specs().iter().find(|s| s.name == tool).expect("tool");
        let pinned = server
            .prepare_args(spec, &json!({ "arguments": args.clone() }))
            .unwrap_or_else(|_| panic!("{tool} prepares"));
        assert_eq!(
            pinned.args["expected_rev"], rev,
            "{tool} pins the current rev"
        );
        let mut named = args;
        named["expected_rev"] = json!(99);
        let kept = server
            .prepare_args(spec, &json!({ "arguments": named }))
            .unwrap_or_else(|_| panic!("{tool} prepares"));
        assert_eq!(
            kept.args["expected_rev"],
            json!(99),
            "{tool} keeps a named rev"
        );
    }
}
