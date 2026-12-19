//! No production fn in tasqx-core runs past [`MAX_FN_LINES`] lines, unless it is
//! on [`EXCEPTIONS`] with a reason (#43).
//!
//! A fn's length is counted from the line its `fn` keyword is on through the
//! line of its closing brace; doc comments and attributes above it do not count.
//! Test code is not production: a `tests.rs` file, an item under `#[cfg(test)]`
//! and an item under `#[cfg(feature = "test-support")]` are skipped.
//!
//! The scan reads the source text itself, so it needs no tool beyond `cargo
//! test`. It blanks comments, string and char literals first, so a `{` or `fn`
//! inside one cannot move a count. The self-tests at the bottom pin that, and
//! that the gate flags a fn one line over the cap.

use std::fs;
use std::path::{Path, PathBuf};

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
        "serve_with_options",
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
        for f in fn_spans(&text) {
            if f.lines <= MAX_FN_LINES {
                continue;
            }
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

/// Every `.rs` file under `dir`, in sorted path order.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap_or_else(|e| panic!("reading {}: {e}", d.display())) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The fns in `text` that production builds compile, with their lengths.
fn fn_spans(text: &str) -> Vec<FnSpan> {
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let line_of = |i: usize| src[..i].iter().filter(|c| **c == '\n').count() + 1;
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if src[i] == '#' && src.get(i + 1) == Some(&'[') {
            let end = matching(&src, i + 1);
            let attr: String = src[i + 2..end]
                .iter()
                .filter(|c| !c.is_whitespace())
                .collect();
            i = end + 1;
            if attr == "cfg(test)" || attr == "cfg(feature=\"test-support\")" {
                i = item_end(&src, i);
            }
            continue;
        }
        if is_word_at(&src, i, "fn") {
            let mut j = skip_ws(&src, i + 2);
            let name_start = j;
            while j < src.len() && is_ident(src[j]) {
                j += 1;
            }
            if j > name_start {
                if let Some(open) = body_open(&src, j) {
                    let close = matching(&src, open);
                    let (first, last) = (line_of(i), line_of(close));
                    out.push(FnSpan {
                        name: src[name_start..j].iter().collect(),
                        line: first,
                        lines: last - first + 1,
                    });
                }
            }
            // Continue inside the body, so a nested fn is measured too.
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// The index of the `{` opening the body of the fn whose signature starts at
/// `from`, or `None` for a bodiless declaration ending in `;`.
fn body_open(src: &[char], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, c) in src.iter().enumerate().skip(from) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if depth == 0 => return Some(k),
            ';' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The index just past the item that starts at or after `from`: its first
/// top-level `;`, or the brace closing its first top-level `{`. Further
/// attributes in front of it are part of the item.
fn item_end(src: &[char], from: usize) -> usize {
    let mut k = from;
    let mut depth = 0i32;
    while k < src.len() {
        match src[k] {
            '#' if depth == 0 && src.get(k + 1) == Some(&'[') => {
                k = matching(src, k + 1);
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if depth == 0 => return matching(src, k) + 1,
            ';' if depth == 0 => return k + 1,
            _ => {}
        }
        k += 1;
    }
    src.len()
}

/// The index of the bracket closing the one at `open` (`{`, `[` or `(`).
fn matching(src: &[char], open: usize) -> usize {
    let (o, c) = match src[open] {
        '{' => ('{', '}'),
        '[' => ('[', ']'),
        '(' => ('(', ')'),
        other => panic!("matching called on {other:?}"),
    };
    let mut depth = 0;
    for (k, ch) in src.iter().enumerate().skip(open) {
        if *ch == o {
            depth += 1;
        } else if *ch == c {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    panic!("unbalanced {o} at char {open}")
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_word_at(src: &[char], i: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    src.get(i..i + w.len()) == Some(&w[..])
        && (i == 0 || !is_ident(src[i - 1]))
        && src.get(i + w.len()).is_none_or(|c| !is_ident(*c))
}

fn skip_ws(src: &[char], mut i: usize) -> usize {
    while i < src.len() && src[i].is_whitespace() {
        i += 1;
    }
    i
}

/// `text` with every comment, string literal and char literal replaced by
/// spaces, newlines kept, so brackets and keywords left are code.
fn blank_literals_and_comments(text: &str) -> String {
    let s: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, span: &[char]| {
        out.extend(span.iter().map(|c| if *c == '\n' { '\n' } else { ' ' }));
    };
    let mut i = 0;
    while i < s.len() {
        let prev_ident = i > 0 && is_ident(s[i - 1]);
        let end = if s[i] == '/' && s.get(i + 1) == Some(&'/') {
            s[i..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(s.len(), |p| i + p)
        } else if s[i] == '/' && s.get(i + 1) == Some(&'*') {
            block_comment_end(&s, i)
        } else if !prev_ident && raw_string_start(&s, i).is_some() {
            let (quote, hashes) = raw_string_start(&s, i).unwrap();
            let mut k = quote + 1;
            loop {
                if s[k] == '"'
                    && s[k + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|c| **c == '#')
                        .count()
                        == hashes
                {
                    break k + 1 + hashes;
                }
                k += 1;
            }
        } else if s[i] == '"'
            || (!prev_ident && matches!(s[i], 'b' | 'c') && s.get(i + 1) == Some(&'"'))
        {
            let mut k = if s[i] == '"' { i + 1 } else { i + 2 };
            while s[k] != '"' {
                k += if s[k] == '\\' { 2 } else { 1 };
            }
            k + 1
        } else if s[i] == '\'' && s.get(i + 1) == Some(&'\\') {
            let mut k = i + 2;
            while s[k] != '\'' {
                k += 1;
            }
            k + 1
        } else if s[i] == '\'' && s.get(i + 2) == Some(&'\'') {
            i + 3
        } else {
            out.push(s[i]);
            i += 1;
            continue;
        };
        blank(&mut out, &s[i..end]);
        i = end;
    }
    out
}

/// The index just past the (possibly nested) block comment opening at `i`.
fn block_comment_end(s: &[char], i: usize) -> usize {
    let mut depth = 0;
    let mut k = i;
    while k + 1 < s.len() {
        if s[k] == '/' && s[k + 1] == '*' {
            depth += 1;
            k += 2;
        } else if s[k] == '*' && s[k + 1] == '/' {
            depth -= 1;
            k += 2;
            if depth == 0 {
                return k;
            }
        } else {
            k += 1;
        }
    }
    s.len()
}

/// For a raw string literal (`r"`, `r#"`, `br"`, `cr#"`, …) opening at `i`,
/// the index of its opening quote and its count of `#`.
fn raw_string_start(s: &[char], i: usize) -> Option<(usize, usize)> {
    let mut k = i;
    if matches!(s[k], 'b' | 'c') {
        k += 1;
    }
    if s.get(k) != Some(&'r') {
        return None;
    }
    k += 1;
    let hashes = s[k..].iter().take_while(|c| **c == '#').count();
    (s.get(k + hashes) == Some(&'"')).then_some((k + hashes, hashes))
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
