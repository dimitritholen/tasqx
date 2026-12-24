//! No Rust fn or file in this repository outgrows its limit, and what already
//! did can only shrink (D333).
//!
//! The limits are in `support/size_baseline.rs`; `size-baseline.txt` at the
//! root lists what is over them. This check holds the code and that file
//! equal. `scripts/size-baseline-delta.sh` holds the file to the one a pull
//! request started from. To lower the numbers after a split, or to move the
//! rows of fns that moved:
//!
//! ```console
//! TASQX_SIZE_LOWER=1 cargo test -p tasqx-core --test size_limits
//! ```
//!
//! That never raises a number or the number of rows, and writes nothing while
//! something grew.

use tasqx_scratch as _;

#[path = "support/size_baseline.rs"]
mod size_baseline;
#[path = "support/size_scan.rs"]
mod size_scan;

use size_baseline::{compare, parse, render, Kind, Problem, Sizes};
use size_scan::measure;
use std::fs;
use std::path::{Path, PathBuf};

const LOWER: &str = "TASQX_SIZE_LOWER";

const THREADS: usize = 8;

/// Checked-in files a script writes.
const GENERATED: [&str; 1] = ["crates/tasqx-core/src/embed/tables.rs"];

#[test]
fn nothing_is_over_a_size_limit_that_the_baseline_does_not_allow() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join("size-baseline.txt");
    let text = fs::read_to_string(&path).expect("size-baseline.txt is at the repository root");
    let baseline = parse(&text).unwrap_or_else(|e| panic!("size-baseline.txt: {e}"));
    let now = measure_tree(&root);
    let problems = compare(&baseline, &now);
    if may_lower(std::env::var(LOWER).ok().as_deref(), &problems) {
        fs::write(&path, render(&text, &now)).expect("writing the baseline");
        return;
    }
    assert!(problems.is_empty(), "{}", report(&problems));
}

/// Whether to write the measured sizes: asked for, and all of them lower.
fn may_lower(asked: Option<&str>, problems: &[Problem]) -> bool {
    asked == Some("1") && problems.iter().all(|p| p.lower)
}

fn report(problems: &[Problem]) -> String {
    let lines: String = problems.iter().map(|p| format!("  {}\n", p.text)).collect();
    format!(
        "size-baseline.txt and the code disagree (DESIGN.md D333):\n{lines}\
         Once nothing grew, {LOWER}=1 cargo test -p tasqx-core --test size_limits lowers the numbers \
         and moves the rows"
    )
}

/// Everything over a limit in the `.rs` files under `root`.
fn measure_tree(root: &Path) -> Sizes {
    let mut files = Vec::new();
    rust_files(root, &mut files);
    // An unoptimised parse of the whole tree takes seconds on one thread.
    let part = |n| files.iter().skip(n).step_by(THREADS);
    let read = |n| -> Sizes { part(n).flat_map(|f| measure_path(root, f)).collect() };
    std::thread::scope(|scope| {
        let read = &read;
        let parts: Vec<_> = (0..THREADS).map(|n| scope.spawn(move || read(n))).collect();
        let joined = parts.into_iter().map(|p| p.join().expect("a file parses"));
        joined.flatten().collect()
    })
}

fn measure_path(root: &Path, file: &Path) -> Sizes {
    let rel = file.strip_prefix(root).expect("found under the root");
    let rel = rel.to_string_lossy().replace('\\', "/");
    if GENERATED.contains(&rel.as_str()) {
        return Sizes::new();
    }
    let text = fs::read_to_string(file).unwrap_or_else(|e| panic!("{rel}: {e}"));
    measure_file(&rel, &text)
}

fn measure_file(path: &str, text: &str) -> Sizes {
    let items = measure(text).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut sizes = vec![(Kind::File, String::new(), text.lines().count())];
    for item in items {
        sizes.push((Kind::Lines, item.name.clone(), item.lines));
        sizes.push((Kind::Args, item.name.clone(), item.args));
        sizes.push((Kind::Nesting, item.name, item.nesting));
    }
    sizes
        .into_iter()
        .filter(|(kind, _, size)| *size > kind.limit(path))
        .map(|(kind, name, size)| ((path.to_string(), kind, name), size))
        .collect()
}

/// Every `.rs` file under `dir`, so a new crate is covered wherever it is.
/// Build output, packages and dot directories (`.git`, nested worktrees) hold
/// no source of ours.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("a readable entry").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let skipped = name.starts_with('.') || name == "target" || name == "node_modules";
        if path.is_dir() && !skipped {
            rust_files(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

// ---- self-tests ------------------------------------------------------------

/// `(name, lines, args, nesting)` of everything in `text`.
fn sizes(text: &str) -> Vec<(String, usize, usize, usize)> {
    let items = measure(text).unwrap_or_else(|e| panic!("{e}: {text}"));
    let row = |i: size_scan::Item| (i.name, i.lines, i.args, i.nesting);
    items.into_iter().map(row).collect()
}

fn assert_sizes(text: &str, want: &[(&str, usize, usize, usize)]) {
    let want: Vec<_> = want
        .iter()
        .map(|(n, l, a, d)| (n.to_string(), *l, *a, *d))
        .collect();
    assert_eq!(sizes(text), want);
}

fn nesting(body: &str) -> usize {
    sizes(&format!("fn f() {{\n{body}\n}}\n"))[0].3
}

fn fn_of(name: &str, body_lines: usize) -> String {
    format!("fn {name}() {{\n{}}}\n", "    step();\n".repeat(body_lines))
}

fn problems(baseline: &str, path: &str, text: &str) -> Vec<String> {
    let found = compare(&parse(baseline).unwrap(), &measure_file(path, text));
    found.into_iter().map(|p| p.text).collect()
}

const NONE: [&str; 0] = [];

/// The owner's limit: three levels of control flow in a method pass, a
/// fourth does not.
#[test]
fn three_levels_in_a_method_pass_and_a_fourth_does_not() {
    let method = |inner: &str| {
        format!("impl T {{ fn m(&self) {{ for a in b {{ if a {{ while c {{ {inner} }} }} }} }} }}")
    };
    assert_eq!(problems("", "a.rs", &method("step();")), NONE);
    assert_eq!(
        problems("", "a.rs", &method("if d { step(); }")),
        ["a.rs nesting impl T::m: 4, the limit is 3: split the fn on responsibility"]
    );
}

#[test]
fn a_fn_and_a_file_at_the_limit_pass_and_one_over_do_not() {
    assert_eq!(problems("", "a.rs", &fn_of("f", 40)), NONE);
    assert_eq!(
        problems("", "a.rs", &fn_of("f", 41)),
        ["a.rs lines f: 41, the limit is 40: split the fn on responsibility"]
    );
    let method =
        |more: &str| format!("impl T {{ fn f(&self, a: A, b: B, c: C, d: D, e: E{more}) {{}} }}");
    assert_eq!(problems("", "a.rs", &method("")), NONE);
    assert_eq!(problems("", "a.rs", &method(", f: F")).len(), 1);
    for (path, limit) in [
        ("src/a.rs", 300),
        ("tests.rs", 600),
        ("src/a_tests.rs", 600),
        ("tests/a.rs", 600),
    ] {
        assert_eq!(problems("", path, &"\n".repeat(limit)), NONE, "{path}");
        let over = problems("", path, &"\n".repeat(limit + 1));
        assert_eq!(over.len(), 1, "{path}");
    }
}

#[test]
fn a_grown_a_shrunken_and_a_gone_row_each_say_what_to_do() {
    let baseline = "# prose\na.rs\tlines\t50\tf\n";
    let now = |lines| problems(baseline, "a.rs", &fn_of("f", lines));
    assert_eq!(now(50), NONE);
    assert_eq!(
        now(51),
        ["a.rs lines f: grew from 50 to 51: split the fn on responsibility"]
    );
    assert_eq!(
        now(49),
        ["a.rs lines f: went from 50 to 49: lower the number"]
    );
    assert_eq!(
        now(40),
        ["a.rs lines f: 50 is no longer there: remove the row"]
    );
}

#[test]
fn lowering_takes_a_1_and_is_refused_while_anything_grew_or_is_new() {
    let found = |baseline: &str, code: &str| {
        compare(&parse(baseline).unwrap(), &measure_file("a.rs", code))
    };
    let shrunk = found("a.rs\tlines\t50\tf\n", &fn_of("f", 45));
    assert!(may_lower(Some("1"), &shrunk));
    for asked in [None, Some("0"), Some("")] {
        assert!(!may_lower(asked, &shrunk), "{asked:?}");
    }
    let code = fn_of("f", 45) + &fn_of("g", 60);
    let grown = found("a.rs\tlines\t50\tf\na.rs\tlines\t50\tg\n", &code);
    assert!(!may_lower(Some("1"), &grown));
    let new = found("a.rs\tlines\t50\tf\n", &code);
    assert!(!may_lower(Some("1"), &new));
}

#[test]
fn a_baseline_reads_back_as_written_and_a_broken_one_is_refused() {
    let text = "# prose\nsrc/with spaces.rs\tfile\t301\na.rs\tlines\t50\timpl A<T> for B::f #2\n";
    assert_eq!(render(text, &parse(text).unwrap()).lines().count(), 3);
    assert_eq!(
        parse(&render(text, &parse(text).unwrap())).unwrap(),
        parse(text).unwrap()
    );
    for broken in [
        "<<<<<<< HEAD\n",
        "=======\n",
        "a.rs\tlines\tmany\tf\n",
        "a.rs\tlines\t50\n",
        "a.rs\tfile\t301\na.rs\tfile\t301\n",
    ] {
        assert!(parse(broken).is_err(), "{broken}");
    }
}

/// Moving code keeps its row; one name for two fns does not let either grow
/// on the other's row.
#[test]
fn same_named_fns_have_a_row_each() {
    let a = format!("impl A {{\n{}}}\n", fn_of("new", 50));
    let b = format!(
        "impl<T> From<T> for B<{{ 1 }}> {{\n{}}}\n",
        fn_of("new", 60)
    );
    let baseline = "a.rs\tlines\t50\timpl A::new\n\
                    a.rs\tlines\t60\timpl<T> From<T> for B<{ 1 }>::new\n";
    assert_eq!(problems(baseline, "a.rs", &(a.clone() + &b)), NONE);
    assert_eq!(problems(baseline, "a.rs", &(b + "\n\n" + &a)), NONE);

    let twins = |unix, windows| {
        let (unix, windows) = (fn_of("f", unix), fn_of("f", windows));
        format!("#[cfg(unix)]\n{unix}#[cfg(windows)]\n{windows}")
    };
    let baseline = "a.rs\tlines\t55\tf\n";
    assert_eq!(problems(baseline, "a.rs", &twins(55, 40)), NONE);
    assert_eq!(
        problems(baseline, "a.rs", &twins(40, 56)),
        [
            "a.rs lines f: 55 is no longer there: remove the row",
            "a.rs lines f #2: 56, the limit is 40: split the fn on responsibility"
        ]
    );
}

/// What `compare` says of rows written as in the baseline, and whether the
/// command may write them.
fn after_a_move(was: &str, now: &str) -> (Vec<String>, bool) {
    let found = compare(&parse(was).unwrap(), &parse(now).unwrap());
    let lower = may_lower(Some("1"), &found);
    (found.into_iter().map(|p| p.text).collect(), lower)
}

#[test]
fn a_fn_moves_with_its_row_and_may_not_grow() {
    let was = "a.rs\tlines\t50\timpl A::f #2\n";
    let (texts, lower) = after_a_move(was, "b.rs\tlines\t50\tm::f\n");
    assert!(lower);
    assert_eq!(
        texts,
        [
            "a.rs lines impl A::f #2: 50 is no longer there: remove the row",
            "b.rs lines m::f: 50, moved from a.rs impl A::f #2: move the row"
        ]
    );
    for refused in [
        "b.rs\tlines\t51\tf\n",
        "b.rs\tlines\t50\tg\n",
        "b.rs\targs\t6\tf\n",
    ] {
        assert!(!after_a_move(was, refused).1, "{refused}");
    }
}

#[test]
fn a_row_that_left_makes_room_for_one() {
    let two = "a.rs\tlines\t50\tA::f\na.rs\tlines\t60\tB::f\n";
    let one_moved = "a.rs\tlines\t50\tA::f\nb.rs\tlines\t60\tB::f\n";
    assert!(after_a_move(two, one_moved).1);
    assert!(!after_a_move(two, &one_moved.replace("60", "61")).1);
    let both = "b.rs\tlines\t45\tA::f\nc.rs\tlines\t60\tB::f\n";
    assert!(after_a_move(two, both).1);
    assert!(!after_a_move("a.rs\tlines\t60\tf\n", both).1);
}

#[test]
fn a_file_row_does_not_move() {
    assert!(!after_a_move("a.rs\tfile\t700\n", "b.rs\tfile\t650\n").1);
}

#[test]
fn only_lines_with_a_token_count() {
    let text = "
fn f<'a, F: Fn(u8, u8) -> bool>(x: &'a str, f: F) -> char {
    // } fn commented() { if a {

    /* if b {
       if c { */
    let _s = \"} fn fake() { {
      still the string\";
    /// A doc comment
    /// on an item.
    fn g() {}
    mod m {
        //! An inner doc
        //! comment.
    }
    /** A block
    one. */
    #[doc = \"an attribute\"]
    fn h() { a / b }
    '{'
}
";
    assert_sizes(
        text,
        &[("f", 8, 2, 0), ("f::g", 0, 0, 0), ("f::h", 0, 0, 0)],
    );
}

#[test]
fn signatures_with_expressions_and_raw_names_are_read() {
    let six = "(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8)";
    let text = format!(
        "fn array(x: [u8; if 1 > 0 {{ 1 }} else {{ 0 }}], b: B) {{}}
fn buried() -> A<{{ 1 }}> {{
    if a {{ if b {{}} }}
}}
fn r#type{six} {{}}
extern \"C\" fn c{six} {{}}
trait T {{ fn required{six}; }}
impl T for S {{ fn required{six} {{ fn own{six} {{}} }} }}
"
    );
    assert_sizes(
        &text,
        &[
            ("array", 0, 2, 0),
            ("buried", 1, 0, 2),
            ("r#type", 0, 6, 0),
            ("c", 0, 6, 0),
            ("T::required", 0, 6, 0),
            ("impl T for S::required", 0, 0, 0),
            ("impl T for S::required::own", 0, 6, 0),
        ],
    );
}

#[test]
fn a_fn_in_a_trait_constant_has_its_own_parameters() {
    let text = "impl T for S { const C: u8 = { fn own(a: A, b: B) {} 0 }; fn m(a: A) {} }";
    assert_sizes(
        text,
        &[
            ("impl T for S::C::own", 0, 2, 0),
            ("impl T for S::m", 0, 0, 0),
        ],
    );
}

#[test]
fn a_wrapped_impl_header_names_the_same_method() {
    let one = "impl<A, B: Fn(A) -> A> T<A> for S<A, B> { fn m() {} }";
    let wrapped = "impl<\n    A,\n    B: Fn(\n        A,\n    ) -> A,\n> T<A>\n    \
                   for S<\n        A,\n        B,\n    >\n{\n    fn m() {}\n}\n";
    assert_eq!(sizes(wrapped)[0].0, sizes(one)[0].0);
}

#[test]
fn a_closure_counts_for_its_fn_and_stands_alone_in_a_const() {
    let text = "
const C: F = |a, b| {
    if a { if b {} }
};
static S: F = |a| match a {
    _ => { step() }
};
const U: F = || unsafe {
    step();
};
fn f() {
    let g = |a, b, c| -> Result<u8, ()> {
        if a { if b { if c {} } }
    };
}
#[cfg(test)]
mod tests { fn t() { if a {} } }
";
    assert_sizes(
        text,
        &[
            ("C::{closure}", 1, 2, 2),
            ("S::{closure}", 3, 1, 1),
            ("U::{closure}", 1, 0, 0),
            ("f", 3, 0, 4),
            ("f::{closure}", 0, 3, 0),
            ("tests::t", 0, 0, 1),
        ],
    );
}

#[test]
fn macro_tokens_are_not_measured() {
    let text = "
macro_rules! make {
    ($n:ident) => { fn $n(a: A) { if a {} } };
    (fn placeholder(a: A, b: B);) => { fn made() {} };
}
fn f() { json!({ \"a\": { \"b\": |c, d| { if c {} } } }); }
";
    assert_sizes(text, &[("f", 0, 0, 0)]);
}

#[test]
fn blocks_are_levels_and_other_braces_are_not() {
    assert_eq!(nesting("match a { A => { loop {} } B if c => {} }"), 2);
    assert_eq!(nesting("if a {} else if b {} else if c {} else {}"), 1);
    assert_eq!(nesting("let Some(x) = y else { return };"), 1);
    assert_eq!(nesting("let v = unsafe { *p }; let w = { 1 };"), 1);
    assert_eq!(nesting("if let A { b, c } = d {}"), 1);
    assert_eq!(nesting("let a = A { b: B { c: 1 } };"), 0);
    assert_eq!(nesting("match a { A { b } if b == c => d, _ => e }"), 0);
    assert_eq!(nesting("use a::{b, c}; struct D { e: F }"), 0);
}
