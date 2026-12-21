//! Task #164: a report over MCP stays inside the response budget and says how
//! to read the groups it left out (D332).

mod common;

use common::{engine, is_error, json_of, mcp_call as call, ok, recovered, text_of};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// A store of `names.len()` projects with one completed task each, every
/// other client's answer to both reports checked to still hold every group.
fn reported(names: &[String]) -> Engine {
    let e = engine();
    for name in names {
        ok(&e, "project.create", json!({ "name": name }));
        let id = common::add_with(&e, "shipped", json!({ "project": name }));
        ok(&e, "task.done", json!({ "ref": id }));
    }
    for method in ["report.summary", "report.outcomes"] {
        let whole = ok(
            &e,
            method,
            json!({ "group_by": "project", "filter": "status:done" }),
        );
        assert_eq!(whole["groups"].as_array().unwrap().len(), names.len());
        assert!(whole.get("groups_omitted").is_none(), "{method}");
    }
    e
}

/// Task #164: `outcomes` by project over 150 projects answered 89 KB. The
/// answer now keeps what fits, names every group it left out, and each named
/// group reads back with the filter the hint gives (D332).
#[test]
fn a_report_over_the_budget_names_the_groups_it_left_out() {
    let names: Vec<String> = (0..150).map(|i| format!("proj {i:03}")).collect();
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    let report = |args: Value| {
        let got = call(&server, 1, "tasqx_report", args);
        assert!(!is_error(&got), "{got}");
        let size = text_of(&got).len();
        assert!(size <= 24_576, "a report answered {size} B");
        json_of(&got)
    };
    let mut out = report(json!({ "action": "outcomes", "group_by": "project" }));
    let mut seen = Vec::new();
    let mut calls = 1;
    loop {
        let rows = out["groups"].as_array().unwrap();
        assert!(!rows.is_empty(), "{out}");
        seen.extend(
            rows.iter()
                .map(|r| r["project"].as_str().unwrap().to_string()),
        );
        let Some(left) = out["omitted_groups"].as_array() else {
            break;
        };
        assert_eq!(out["groups_omitted"], left.len(), "{out}");
        let hint = out["groups_hint"].as_str().unwrap();
        assert!(
            hint.contains("`filter`") && hint.contains("`metrics`"),
            "{hint}"
        );
        let filter: Vec<String> = left
            .iter()
            .map(|n| format!("project:\"{}\"", n.as_str().unwrap()))
            .collect();
        assert!(hint.contains(&filter[0]), "{hint}");
        out = report(json!({
            "action": "outcomes", "group_by": "project", "filter": filter.join(" or ")
        }));
        calls += 1;
    }
    assert!(calls > 1, "150 groups never fitted one answer");
    assert_eq!(seen, names);

    // Fewer metrics is the other lever, and an answer that fits is untouched.
    let args = json!({ "action": "outcomes", "group_by": "project", "metrics": ["rework"] });
    let narrow = report(args);
    assert_eq!(narrow["groups"].as_array().unwrap().len(), 150);
    assert!(narrow.get("groups_omitted").is_none(), "{narrow}");
}

/// D332: more names than fit are counted, a group too large for any answer is
/// left out without hiding the ones after it, and an oversized `filter` is
/// what the refusal names.
#[test]
fn a_report_stays_in_the_budget_with_huge_names_many_groups_and_a_huge_filter() {
    let mut names: Vec<String> = (0..700)
        .map(|i| format!("p{i:04}-{}", "n".repeat(60)))
        .collect();
    names.insert(0, format!("a{}", "é".repeat(13_000)));
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    for action in ["summary", "outcomes"] {
        let got = call(
            &server,
            1,
            "tasqx_report",
            json!({ "action": action, "group_by": "project" }),
        );
        assert!(!is_error(&got), "{got}");
        assert!(text_of(&got).len() <= 24_576, "{}", text_of(&got).len());
        let out = json_of(&got);
        let shown = out["groups"].as_array().unwrap();
        assert!(shown[0]["project"].as_str().unwrap().starts_with("p0000"));
        let omitted = out["groups_omitted"].as_u64().unwrap() as usize;
        assert_eq!(shown.len() + omitted, 701, "{action}");
        let named = out["omitted_groups"].as_array().unwrap();
        assert!(
            named.len() < omitted,
            "{action}: {} of {omitted} names, {} groups",
            named.len(),
            shown.len()
        );
        assert!(named[0].as_str().unwrap().ends_with('…'), "{}", named[0]);
        let hint = out["groups_hint"].as_str().unwrap();
        assert!(hint.contains("1 of the names are shortened"), "{hint}");
        let more = format!("{} more are not named", omitted - named.len());
        assert!(hint.contains(&more), "{hint}");
        let whole = recovered(&e, hint);
        assert_eq!(whole["groups"].as_array().unwrap().len(), 701);
    }
    let filter = "status:done or ".repeat(2_000) + "status:done";
    let got = call(
        &server,
        1,
        "tasqx_report",
        json!({ "action": "summary", "filter": filter }),
    );
    assert!(is_error(&got), "{}", text_of(&got).len());
    assert!(text_of(&got).contains("`filter`"), "{got}");
    assert!(text_of(&got).len() < 1_000);
}

/// D332: a group that fits the budget alone and not beside the report's own
/// fields hides neither of the small ones after it. No tool reads that group,
/// so the hint names the call that does.
#[test]
fn a_group_just_under_the_budget_hides_no_smaller_one() {
    let names = [format!("a{}", "q".repeat(23_920)), "b".into(), "c".into()];
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    let args = json!({ "action": "outcomes", "group_by": "project" });
    let got = call(&server, 1, "tasqx_report", args);
    assert!(text_of(&got).len() <= 24_576);
    let out = json_of(&got);
    let shown: Vec<_> = out["groups"].as_array().unwrap().iter().collect();
    assert_eq!(shown.len(), 2, "{} groups", shown.len());
    assert_eq!(shown[0]["project"], "b");
    assert_eq!(shown[1]["project"], "c");
    let whole = recovered(&e, out["groups_hint"].as_str().unwrap());
    assert_eq!(whole["groups"][0]["project"], names[0].as_str());
}

/// D332: the hint's example keeps the caller's own filter, whole and grouped,
/// or the call it names would answer other tasks than the report did.
#[test]
fn the_report_hint_keeps_the_callers_own_filter() {
    let names: Vec<String> = (0..150).map(|i| format!("p \"{i:03}\" \\ é")).collect();
    let e = reported(&names);
    common::add_with(&e, "open", json!({ "project": names[149] }));
    let server = McpServer::new(&e, Scope::Read);
    let own = "status:done or status:cancelled";
    let args = json!({ "action": "outcomes", "group_by": "project", "filter": own });
    let out = json_of(&call(&server, 1, "tasqx_report", args));
    let hint = out["groups_hint"].as_str().unwrap();
    let (_, rest) = hint.split_once("e.g. `").expect(hint);
    let (filter, _) = rest.split_once("`, or send").expect(hint);
    assert!(
        filter.starts_with(&format!("({own}) and project:")),
        "{filter}"
    );
    let args = json!({ "action": "outcomes", "group_by": "project", "filter": filter });
    let one = json_of(&call(&server, 1, "tasqx_report", args));
    assert_eq!(one["groups"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(one["groups"][0]["project"], out["omitted_groups"][0]);
    let whole = recovered(&e, hint);
    assert_eq!(whole["groups"].as_array().unwrap().len(), 150);
}
