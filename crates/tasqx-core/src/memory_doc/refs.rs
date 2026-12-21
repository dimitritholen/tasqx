//! The code a doc cites: paths and symbols, from its source and its body.

/// One file or symbol a memory doc cites (D235).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeRef {
    /// Relative to the git toplevel, `/`-joined.
    pub path: String,
    /// The `path::symbol` part, when the doc named one.
    pub symbol: Option<String>,
    /// The doc's own D203 source, relative to the toplevel by construction,
    /// so checked even when its first segment is absent. A body span is
    /// checked only when its first segment exists at the toplevel: a branch
    /// name (`origin/main`), a bare file name living deeper (`memory.rs`) or
    /// a crate-relative path (`engine/memory.rs`) is never reported missing.
    pub anchored: bool,
}

impl CodeRef {
    /// How the ref is named in `stale_refs`: `path` or `path::symbol`.
    pub(crate) fn label(&self) -> String {
        match &self.symbol {
            Some(s) => format!("{}::{s}", self.path),
            None => self.path.clone(),
        }
    }
}

/// What a doc cites: the repo its `source` names (D203's `<repo>/<path>`),
/// if any, and its refs in citation order, deduplicated.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DocRefs {
    /// The `<repo>` segment of a D203 source, when the source is a file key.
    pub repo: Option<String>,
    /// The refs, in the order they were cited.
    pub refs: Vec<CodeRef>,
}

/// The most refs one doc is checked for (D235): a stat per ref per hit. A
/// ref [`verify_refs`] skips does not count against it, so junk spans cannot
/// crowd out the real ones.
pub(crate) const MAX_REFS: usize = 20;

/// The extensions that make a span read as a file name.
const CODE_EXTENSIONS: &[&str] = &[
    "rs", "md", "toml", "json", "yml", "yaml", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "sh",
    "go", "java", "kt", "swift", "c", "h", "cc", "cpp", "hpp", "cs", "rb", "php", "html", "css",
    "scss", "sql", "lock", "txt", "xml", "svelte", "vue",
];

/// `s` as a repo-relative path, or `None` when it cannot be one:
/// whitespace, a placeholder, ellipsis or URL character, an absolute or home
/// path, or a segment of dots alone (`..` would leave the toplevel, `...` is
/// an elision). A leading `./` and a trailing `/` are cut.
fn clean_path(s: &str) -> Option<String> {
    let s = s.strip_prefix("./").unwrap_or(s).trim_end_matches('/');
    if s.is_empty()
        || s.contains("...")
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        || s.starts_with('/')
        || s.split('/')
            .any(|seg| seg.is_empty() || seg.chars().all(|c| c == '.'))
    {
        return None;
    }
    Some(s.to_string())
}

/// A body span as a path: [`clean_path`], plus a `/` or a known extension,
/// which the flag says it has.
fn path_like(s: &str) -> Option<(String, bool)> {
    let s = clean_path(s)?;
    let slash = s.contains('/');
    let ext = has_code_ext(&s);
    (slash || ext).then_some((s, ext))
}

/// Does the path's last segment end in a known extension?
pub(super) fn has_code_ext(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(stem, ext)| !stem.is_empty() && CODE_EXTENSIONS.contains(&ext))
}

/// One backticked span as a ref: `path`, `path:line`, `path:line:col` or
/// `path::A::b`. A symbol whose segments are not all identifiers (a call
/// with arguments, a generic) is dropped and the path kept.
fn span_ref(span: &str) -> Option<CodeRef> {
    let (path, symbol) = match span.split_once("::") {
        Some((path, rest)) => {
            let rest = rest.trim_end_matches("()");
            let ok = rest
                .split("::")
                .all(|seg| !seg.is_empty() && seg.chars().all(|c| c.is_alphanumeric() || c == '_'));
            (path, ok.then(|| rest.to_string()))
        }
        None => {
            // Up to two trailing `:N` parts: a line, then a column.
            let mut path = span;
            for _ in 0..2 {
                match path.rsplit_once(':') {
                    Some((p, n))
                        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '-') =>
                    {
                        path = p
                    }
                    _ => break,
                }
            }
            if path.contains(':') {
                return None;
            }
            (path, None)
        }
    };
    let (path, _) = path_like(path)?;
    Some(CodeRef {
        path,
        symbol,
        anchored: false,
    })
}

/// The code spans on one line, as CommonMark reads them: a run of N
/// backticks opens a span that the next run of exactly N closes; a run with
/// no such partner is literal text. One leading and one trailing space are
/// cut when both are there, so a double-backtick span around a backticked
/// name keeps the inner backticks. A span is not followed across lines.
fn code_spans(line: &str) -> Vec<&str> {
    let b = line.as_bytes();
    let run = |i: usize| b[i..].iter().take_while(|c| **c == b'`').count();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let n = run(i);
        let start = i + n;
        let mut j = start;
        let mut close = None;
        while j < b.len() {
            if b[j] == b'`' {
                let m = run(j);
                if m == n {
                    close = Some(j);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match close {
            Some(j) => {
                let span = &line[start..j];
                let span = match span.strip_prefix(' ').and_then(|s| s.strip_suffix(' ')) {
                    Some(inner) if !inner.trim().is_empty() => inner,
                    _ => span,
                };
                out.push(span);
                i = j + n;
            }
            None => i = start,
        }
    }
    out
}

/// A fence opener or closer: the fence character and the run's length, when
/// `line` starts (after indentation) with three or more backticks or tildes.
fn fence(line: &str) -> Option<(char, usize)> {
    // Four columns of indentation make an indented code line, not a fence.
    let indent: usize = line
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    if indent >= 4 {
        return None;
    }
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|x| *x == c).count();
    // A backtick fence's info string holds no backtick: "```x```" is inline.
    let inline = c == '`' && t[n..].contains('`');
    (n >= 3 && !inline).then_some((c, n))
}

/// The paths and symbols a doc cites (D235): its `source` when that is a
/// D203 `<repo>/<path>` key naming a file (the repo segment stripped and
/// returned), plus every backticked span in the body, outside fenced blocks,
/// that reads as `path`, `path:line` or `path::symbol`. Deduplicated, in
/// order; [`verify_refs`] applies [`MAX_REFS`]. Pure: nothing is read from
/// disk here.
///
/// A fence closes, as CommonMark has it, only on a line of the opening
/// character at least as long as the opener and carrying nothing else.
pub(crate) fn extract_refs(source: Option<&str>, body: &str) -> DocRefs {
    let mut out = DocRefs::default();
    let push = |r: CodeRef, out: &mut DocRefs| {
        if !out
            .refs
            .iter()
            .any(|o| o.path == r.path && o.symbol == r.symbol)
        {
            out.refs.push(r);
        }
    };
    if let Some(src) = source {
        let src = src.split('#').next().unwrap_or(src);
        // An empty repo segment is an absolute path, not a D203 key.
        if let Some((repo, rest)) = src.split_once('/') {
            let repo_ok = !repo.is_empty()
                && repo
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            // Any D203 key names its repo and a file, extension or not
            // (`tasqx/Dockerfile`): the key is a path by construction.
            if let (true, Some(path)) = (repo_ok, clean_path(rest)) {
                out.repo = Some(repo.to_string());
                let r = CodeRef {
                    path,
                    symbol: None,
                    anchored: true,
                };
                push(r, &mut out);
            }
        }
    }
    let mut open: Option<(char, usize)> = None;
    for line in body.lines() {
        match (open, fence(line)) {
            (None, Some(f)) => {
                open = Some(f);
                continue;
            }
            (Some((c, n)), Some((c2, n2))) => {
                let rest = line.trim_start().trim_start_matches(c2);
                if c2 == c && n2 >= n && rest.trim().is_empty() {
                    open = None;
                }
                continue;
            }
            (Some(_), None) => continue,
            (None, None) => {}
        }
        for span in code_spans(line) {
            if let Some(r) = span_ref(span) {
                push(r, &mut out);
            }
        }
    }
    out
}
