//! No production fn in tasqx-core runs past [`MAX_FN_LINES`] lines, unless it is
//! on [`EXCEPTIONS`] with a reason (#43).
//!
//! A fn's length is counted from the line its `fn` keyword is on through the
//! line of its closing brace; doc comments and attributes above it do not count.
//! Test code is not production: a `tests.rs` file, an item under `#[cfg(test)]`
//! and an item under `#[cfg(feature = "test-support")]` are skipped.
//!
//! The scan reads the source text itself, so it needs no tool beyond `cargo
//! test`. `support/rust_source.rs` blanks comments, string and char literals first, so a `{` or `fn`
//! inside one cannot move a count. The self-tests at the bottom pin that, and
//! that the gate flags a fn one line over the cap.

#[path = "support/rust_source.rs"]
mod rust_source;

use rust_source::rust_files;
use std::fs;
use std::path::Path;

/// The cap. A fn past it is a god function: split it into named steps, the way
/// #44 split `import_task`, `import_docs` and `run_theme`.
const MAX_FN_LINES: usize = 200;

/// Production fns allowed over the cap, as `(path under src/, fn name, why)`.
///
/// Every entry is a debt with a reason, not a waiver: the gate also fails when
/// a listed fn is back under the cap, so the list only shrinks. An entry says
/// either why splitting would make the code worse, or which open task splits
/// it; "not done yet" with no task is not a reason.
const EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "response_docs.rs",
        "result_shape",
        "a static method -> result-shape lookup, one arm per JSON API method; split \
         by area it would scatter one table the conformance suite checks key for key",
    ),
    (
        "daemon.rs",
        "serve_scoped",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "engine/git.rs",
        "git_event_as_git",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "engine/notes.rs",
        "import_notes",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "engine/task.rs",
        "plan_modify",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "engine/task.rs",
        "task_triage",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "engine/transfer.rs",
        "parse_task",
        "found by this gate after #43's audit; task #81",
    ),
    (
        "storage.rs",
        "migrate_memory",
        "found by this gate after #43's audit; task #81",
    ),
];

/// One fn the scan found.
#[derive(Debug, PartialEq)]
struct FnSpan {
    name: String,
    /// 1-based line of the `fn` keyword.
    line: usize,
    lines: usize,
}

#[test]
fn no_production_fn_in_core_is_over_the_cap_outside_the_exception_list() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut over = Vec::new();
    let mut listed_seen = vec![false; EXCEPTIONS.len()];
    for path in rust_files(&src) {
        if path.file_name().is_some_and(|n| n == "tests.rs") {
            continue;
        }
        let rel = path
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {rel}: {e}"));
        for f in over_cap(&text, MAX_FN_LINES) {
            match EXCEPTIONS
                .iter()
                .position(|(p, n, _)| *p == rel && *n == f.name)
            {
                Some(i) => listed_seen[i] = true,
                None => over.push(format!(
                    "  src/{rel}:{} `{}` is {} lines",
                    f.line, f.name, f.lines
                )),
            }
        }
    }
    let stale: Vec<String> = EXCEPTIONS
        .iter()
        .zip(&listed_seen)
        .filter(|(_, seen)| !**seen)
        .map(|((p, n, _), _)| format!("  src/{p} `{n}`"))
        .collect();
    assert!(
        over.is_empty() && stale.is_empty(),
        "production fns over {MAX_FN_LINES} lines and not on EXCEPTIONS:\n{}\n\
         EXCEPTIONS entries no longer over the cap (remove them):\n{}\n\
         Split a long fn into named steps; list it in tests/fn_length.rs only with a reason.",
        over.join("\n"),
        stale.join("\n"),
    );
}

/// The fns in `text` that production builds compile, with their lengths.
fn fn_spans(text: &str) -> Vec<FnSpan> {
    rust_source::fn_items(text)
        .into_iter()
        .filter(|f| f.body.is_some())
        .map(|f| FnSpan {
            name: f.name,
            line: f.line,
            lines: f.lines,
        })
        .collect()
}

/// The fns in `text` longer than `cap` lines.
fn over_cap(text: &str, cap: usize) -> Vec<FnSpan> {
    fn_spans(text)
        .into_iter()
        .filter(|f| f.lines > cap)
        .collect()
}

// ---- self-tests ------------------------------------------------------------

fn long_fn(name: &str, body_lines: usize) -> String {
    let mut f = format!("fn {name}() {{\n");
    for n in 0..body_lines {
        f.push_str(&format!("    let _x{n} = {n};\n"));
    }
    f.push_str("}\n");
    f
}

#[test]
fn a_fn_one_line_over_the_cap_is_flagged_and_one_at_it_is_not() {
    // `fn` line + body + `}` line.
    let at = long_fn("at_cap", MAX_FN_LINES - 2);
    let over = long_fn("over_cap", MAX_FN_LINES - 1);
    let spans = fn_spans(&format!("{at}{over}"));
    let lens: Vec<(&str, usize)> = spans.iter().map(|f| (f.name.as_str(), f.lines)).collect();
    assert_eq!(
        lens,
        [("at_cap", MAX_FN_LINES), ("over_cap", MAX_FN_LINES + 1)]
    );
}

#[test]
fn braces_and_fn_inside_literals_and_comments_do_not_move_a_count() {
    let text = r####"
fn tricky<'a>(x: &'a str) -> char {
    let _s = "} fn fake() { {";
    let _r = r#"} "fn" { "#;
    let _b = b"}";
    let _c = '}';
    let _e = '\'';
    // } fn commented() {
    /* } /* nested } */ fn nope() { */
    '{'
}
"####;
    let spans = fn_spans(text);
    assert_eq!(
        spans,
        [FnSpan {
            name: "tricky".into(),
            line: 2,
            lines: 10
        }]
    );
}

#[test]
fn test_only_items_are_skipped_and_nested_fns_are_measured() {
    let text = "\
#[cfg(test)]
mod tests {
    fn in_tests() {}
}
#[cfg(feature = \"test-support\")]
pub mod test_support;
#[cfg(any(windows, test))]
fn on_windows() {}
trait T { fn declared(&self); }
fn outer() {
    fn inner() {}
    let _f: fn() = inner;
}
";
    let names: Vec<String> = fn_spans(text).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["on_windows", "outer", "inner"]);
}

/// Task #95: the shared mutation fixture turns the gate red on its one long
/// fn, a `pub async fn`, and the decoys add no fn and move no count: not the
/// signature in a comment or a raw string, not the nested test-only items.
#[test]
fn the_gate_flags_only_the_real_long_fn_in_the_shared_fixture() {
    let text = rust_source::GUARD_FIXTURE;
    let names: Vec<String> = fn_spans(text).into_iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        [
            "doc",
            "with_test_param",
            "offender",
            "after_attr_literal",
            "writes_event",
            "test_event_only",
            "delegating",
            "delegating_within",
            "outer_reader",
            "arms",
            "bounded",
            "exported"
        ]
    );
    let first = text
        .lines()
        .position(|l| l.contains("pub async fn offender"))
        .unwrap()
        + 1;
    let over: Vec<(String, usize, usize)> = over_cap(text, 15)
        .into_iter()
        .map(|f| (f.name, f.line, f.lines))
        .collect();
    assert_eq!(over, [("offender".to_string(), first, 22)]);
}
