use std::collections::BTreeSet;

use serde_json::{Map, Value};
use tasqx_core::response_docs::{result_shape, FieldDoc};

use super::examples::EXAMPLES;
use super::param_docs::PARAM_DOCS;
use super::params::{accepted_params, described_property, params_of};
use super::*;
use crate::docs::tests::page;

const MANIFEST: &str = include_str!("../../../docs-fixtures/manifest.tsv");

#[test]
fn every_method_has_exactly_one_example() {
    let served: BTreeSet<&str> = tasqx_core::PARAMS.iter().map(|(m, _, _)| *m).collect();
    let documented: BTreeSet<&str> = EXAMPLES.iter().map(|e| e.method).collect();
    assert_eq!(served, documented);
    assert_eq!(EXAMPLES.len(), served.len(), "a method has two examples");
}

/// A hand-typed answer looks just like a captured one, and is wrong the moment
/// the shape moves. So it says that it is typed, and why.
#[test]
fn an_example_is_either_captured_or_labelled() {
    for e in EXAMPLES.iter() {
        let captured = !e.fixture.is_empty();
        let typed = !e.response.is_empty() || !e.why.is_empty();
        assert!(captured != typed, "`{}` is both or neither", e.method);
        assert!(
            !typed || e.why.len() > 30,
            "`{}` gives no reason: {:?}",
            e.method,
            e.why
        );
        let labelled =
            page(&format!("api-{}", e.method)).contains("This answer is written by hand");
        assert_eq!(labelled, typed, "`{}`", e.method);
    }
    let captured = EXAMPLES.iter().filter(|e| !e.fixture.is_empty()).count();
    // No capture has a daemon, so it cannot ask what only a daemon answers.
    let of_a_daemon = tasqx_core::dispatch::DAEMON_METHODS;
    let can_be = EXAMPLES.iter().filter(|e| !of_a_daemon.contains(&e.method));
    assert!(
        captured * 3 >= can_be.count() * 2,
        "only {captured} are captured"
    );
}

/// The request above a captured answer is the one that produced it.
#[test]
fn a_captured_example_shows_the_request_that_produced_it() {
    let rows: Vec<Vec<&str>> = MANIFEST
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split('\t').collect())
        .collect();
    for e in EXAMPLES.iter().filter(|e| !e.fixture.is_empty()) {
        let row = rows.iter().find(|r| r[0] == e.fixture);
        let row = row.unwrap_or_else(|| panic!("`{}` names no manifest row", e.fixture));
        assert_eq!((row[4], row[6]), ("api", e.request), "`{}`", e.fixture);
    }
}

#[test]
fn every_example_request_is_one_the_engine_would_accept() {
    for e in EXAMPLES.iter() {
        let v: Value = serde_json::from_str(e.request)
            .unwrap_or_else(|err| panic!("`{}`'s request is not JSON: {err}", e.method));
        assert_eq!((&v["tasqx"], &v["method"]), (&"1".into(), &e.method.into()));
        let accepted = accepted_params(e.method);
        for key in v["params"].as_object().into_iter().flat_map(Map::keys) {
            assert!(
                accepted.contains(&key.as_str()),
                "`{}` sends `{key}`",
                e.method
            );
        }
    }
}

/// Every object in `v` under the path `result_shape` gives it:
/// `result.hits[]` for each element of a list of objects.
fn objects<'a>(path: &str, v: &'a Value, out: &mut Vec<(String, &'a Map<String, Value>)>) {
    match v {
        Value::Array(items) => {
            items
                .iter()
                .for_each(|item| objects(&format!("{path}[]"), item, out));
        }
        Value::Object(map) => {
            map.iter()
                .for_each(|(k, child)| objects(&format!("{path}.{k}"), child, out));
            out.push((path.to_string(), map));
        }
        _ => {}
    }
}

/// Rows whose columns the request picks with `metrics`: a real answer lacks the
/// others, so only a key the shape does not have is wrong there.
const CALLER_SELECTED_ROWS: [(&str, &str); 2] = [
    ("report.summary", "result.groups[]"),
    ("report.outcomes", "result.groups[]"),
];

/// What keeps a typed example honest: it carries exactly the keys the
/// documented shape has, at `result` and in every nested row. An object with an
/// elision key (`"…"`) stands for a row that is left out.
#[test]
fn every_example_response_matches_the_documented_shape() {
    let mut checked = 0;
    for e in EXAMPLES
        .iter()
        .filter(|e| !(e.fixture.is_empty() && e.response.is_empty()))
    {
        let value = response_json(e);
        assert_eq!(value["ok"], true, "`{}`'s example is not ok", e.method);
        assert!(value["result"].is_object(), "`{}`", e.method);
        let mut found = Vec::new();
        objects("result", &value["result"], &mut found);
        for (path, obj) in found.iter().filter(|(_, obj)| !obj.contains_key("…")) {
            checked += compare_keys(e.method, path, obj);
        }
    }
    assert!(checked > 150, "only {checked} keys compared");
}

/// How many keys of `obj` the shape requires, after checking they are there.
fn compare_keys(method: &str, path: &str, obj: &Map<String, Value>) -> usize {
    let shape = result_shape(method);
    let groups = shape.iter().filter(|(p, _)| *p == path);
    let fields: Vec<&FieldDoc> = groups.flat_map(|(_, group)| group.iter()).collect();
    // A path the shape does not name is one it leaves open, such as `payload`.
    if fields.is_empty() {
        return 0;
    }
    for key in obj.keys() {
        let known = fields.iter().any(|f| f.key == key);
        assert!(
            known,
            "`{method}` answers with `{path}.{key}`, which the shape does not have"
        );
    }
    if CALLER_SELECTED_ROWS.contains(&(method, path)) {
        return 0;
    }
    let required: Vec<_> = fields.iter().filter(|f| !f.optional).collect();
    for f in &required {
        assert!(
            obj.contains_key(f.key),
            "`{method}` lacks `{path}.{}`",
            f.key
        );
    }
    required.len()
}

#[test]
fn every_parameter_is_documented_once() {
    for (method, accepted, _) in tasqx_core::PARAMS {
        let rows = params_of(method);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_ref()).collect();
        assert_eq!(names, accepted.to_vec(), "`{method}`");
        for row in &rows {
            let has_type = !row.ty.is_empty() && row.ty != "any";
            assert!(has_type, "`{method}.{}` has no type", row.name);
            assert!(
                row.html_desc.len() > 8,
                "`{method}.{}`: {:?}",
                row.name,
                row.html_desc
            );
        }
    }
}

/// One key with two descriptions is how the page and the tool start teaching
/// different things.
#[test]
fn the_fallback_table_covers_only_what_no_schema_does() {
    for (method, param, ..) in PARAM_DOCS.iter() {
        let accepted = accepted_params(method).contains(param);
        assert!(accepted, "the engine does not accept `{method}.{param}`");
        let twice = described_property(method, param).is_some();
        assert!(
            !twice,
            "the MCP schema describes `{method}.{param}` already"
        );
    }
}

/// A command lost to a typo in the Method column would make a page say that no
/// command calls the method.
#[test]
fn only_the_expected_methods_have_no_command() {
    let methods = tasqx_core::PARAMS.iter().map(|(m, _, _)| *m);
    let orphans: BTreeSet<&str> = methods.filter(|m| verbs_for(m).is_empty()).collect();
    let expected = [
        "core.capabilities",
        "event.redo",
        "graph.query",
        "link.add",
        "link.list",
        "link.remove",
        "otlp.status",
        "reminder.fire",
        "sync.automatic",
        "sync.start",
        "sync.status",
        "task.bulk",
        "token.remove",
    ];
    assert_eq!(orphans, BTreeSet::from(expected));
}

#[test]
fn every_method_has_a_page_with_all_its_parts_and_is_in_the_index() {
    for (method, ..) in tasqx_core::PARAMS {
        let page_of = page(&format!("api-{method}"));
        for part in ["parameters", "response", "example", "mcp", "cli"] {
            let heading = format!("<h2 id=\"h-api-{method}-{part}\"");
            assert!(page_of.contains(&heading), "`{method}` has no {part}");
        }
        assert!(
            page_of.contains("<pre class=\"out json"),
            "`{method}` shows no answer"
        );
        assert!(
            page("api").contains(&format!("href=\"#api-{method}\"")),
            "`{method}`"
        );
    }
}

/// The comments beside the request's keys start in one column.
#[test]
fn the_comments_in_the_request_line_up() {
    let block = page("api")
        .split_once("id=\"h-request\"")
        .expect("a Request part")
        .1;
    let block = block
        .split("</pre>")
        .next()
        .unwrap_or_default()
        .replace("&quot;", "\"");
    let block = block.split_once("<pre").expect("a block").1;
    let columns: BTreeSet<usize> = block
        .lines()
        .map(|l| l.rsplit_once("<code>").map_or(l, |(_, l)| l))
        .filter_map(|l| l.find("//").map(|i| l[..i].chars().count()))
        .collect();
    assert_eq!(columns.len(), 1, "comments start at columns {columns:?}");
}

#[test]
fn a_response_is_a_row_per_field() {
    let out = response_tables("task.done");
    assert!(
        out.contains("<code class=\"fname\">blocked_by</code>"),
        "{out}"
    );
}

/// Bare `tasqx undo` reverts a change, so the page of the method that only
/// reads must not send a reader there.
#[test]
fn the_page_of_the_steps_names_the_list_and_not_the_undo() {
    for id in ["api-event.steps", "api-event.revert"] {
        let html = page(id);
        let listed =
            html.contains(">tasqx undo --list</a>") || html.contains(">tasqx undo --list</code>");
        assert_eq!(listed, id == "api-event.steps", "{id}");
    }
    assert!(page("api-event.steps").contains("It only reads."));
}
