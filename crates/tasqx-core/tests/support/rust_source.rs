//! The shared Rust source reader for these guards over tasqx-core's own code
//! (task #95): `fn_length.rs`, `visibility.rs`, `source_guard.rs`, the
//! handler and event-op scans in `engine.rs`, the roster in
//! `src/engine_sources.rs`, and the key, raw-accessor, lock and snapshot
//! guards in the `dispatch`, `params`, `engine`, `task`, `tokens`,
//! `transfer` and `relationships` unit tests, which include it from `lib.rs`
//! under `cfg(test)`. Other source scans in the workspace read text their
//! own way.
//!
//! It blanks comments, string literals and char literals before it looks at
//! anything, so a `{`, a `fn` or a `pub` inside one is not code. It reads fns
//! at any depth ([`fn_items`]) and top-level items with their attributes
//! ([`items`]). Items under `#[cfg(test)]` or `#[cfg(feature =
//! "test-support")]` are skipped, and no other attribute is. A scan that needs
//! the key or op a call passes reads [`production_code`], which keeps one-line
//! string literals. Every guard must flag the real offenders in
//! [`GUARD_FIXTURE`] and none of its decoys. Each includer uses part of this
//! file, hence the `dead_code` allowance.

#![allow(dead_code)]

/// One fn the reader found, at any depth.
#[derive(Debug, PartialEq)]
pub struct FnItem {
    pub name: String,
    /// `pub`, `pub(crate)`, `pub(super)`, ..., or empty for a private fn.
    pub vis: String,
    /// 1-based line of the `fn` keyword.
    pub line: usize,
    /// Lines from the `fn` keyword through the closing brace; 0 for a bodiless
    /// declaration.
    pub lines: usize,
    /// From `fn` to the body's `{` (or the `;`), comments and literals blanked.
    pub sig: String,
    /// The body including its braces, blanked the same way and with its
    /// test-only statements and items blanked too; `None` when the
    /// declaration has no body.
    pub body: Option<String>,
    /// The body's char range in the text, braces included, so a scan can cut
    /// the same body out of another view of it, such as
    /// [`production_code`]'s.
    pub span: Option<std::ops::RangeInclusive<usize>>,
}

/// One item at the top level of a file that carries a visibility.
#[derive(Debug, PartialEq)]
pub struct VisItem {
    /// `pub`, `pub(crate)`, ...
    pub vis: String,
    /// `fn`, `struct`, `enum`, `trait`, `type`, `const`, `static`, `mod`,
    /// `use` or `union`.
    pub kind: String,
    /// The item's name; for `use`, the path after `use` with whitespace
    /// removed.
    pub name: String,
}

/// Every fn in `text` that a production build compiles.
pub fn fn_items(text: &str) -> Vec<FnItem> {
    // Test-only items are blanked before any body is cut, so a
    // `#[cfg(test)]` statement or nested fn is not part of its parent's body.
    let src: Vec<char> = production_text(text).chars().collect();
    let line_of = line_index(&src);
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if let Some(next) = skip_attribute(&src, &src, i, false) {
            i = next;
            continue;
        }
        if is_word_at(&src, i, "fn") {
            let mut j = skip_ws(&src, i + 2);
            let name_start = j;
            while j < src.len() && is_ident(src[j]) {
                j += 1;
            }
            if j > name_start {
                let (sig_end, body) = match body_open(&src, j) {
                    Some(open) => (open, Some((open, matching(&src, open)))),
                    None => (signature_end(&src, j), None),
                };
                out.push(FnItem {
                    name: src[name_start..j].iter().collect(),
                    vis: vis_before(&src, i),
                    line: line_of(i),
                    lines: body.map_or(0, |(_, close)| line_of(close) - line_of(i) + 1),
                    sig: src[i..sig_end].iter().collect(),
                    body: body.map(|(open, close)| src[open..=close].iter().collect()),
                    span: body.map(|(open, close)| open..=close),
                });
            }
            // Continue inside the body, so a nested fn is found too.
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// The items at the top level of `text` that carry a visibility, outside
/// test-only items.
pub fn vis_items(text: &str) -> Vec<VisItem> {
    items(text)
        .into_iter()
        .filter(|i| i.vis.starts_with("pub") && !i.attrs.iter().any(|a| is_test_only(a)))
        .filter(|i| VIS_KINDS.contains(&i.kind.as_str()))
        .map(|i| VisItem {
            vis: i.vis,
            kind: i.kind,
            name: i.name,
        })
        .collect()
}

/// The item kinds [`VisItem::kind`] names.
const VIS_KINDS: [&str; 10] = [
    "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "use", "union",
];

/// One item at the top level of a file, test-only or not, with the outer
/// attributes written above it.
#[derive(Debug, PartialEq)]
pub struct Item {
    /// Each outer attribute's inside, comments and whitespace removed outside
    /// its string literals, which keep their complete decoded value:
    /// `cfg(test)`, `path="with space.rs"`, `path="sub\module.rs"`.
    pub attrs: Vec<String>,
    /// `pub`, `pub(crate)`, ..., or empty.
    pub vis: String,
    /// The keyword after the visibility and any `async`, `unsafe`, `extern`
    /// or `default` (`fn`, `mod`, `impl`, `struct`, ...), `macro_rules`, or
    /// empty for a macro call.
    pub kind: String,
    /// The item's name; for `use`, the path with whitespace removed; empty
    /// where the item has none (`impl`, a macro call).
    pub name: String,
    /// 1-based line the item (past its attributes) starts on.
    pub line: usize,
    /// Whether the item ends in a `{ ... }` block rather than a `;`:
    /// `mod name { ... }` against `mod name;`.
    pub block: bool,
    /// For a block item, the char range of the text inside its braces, so a
    /// scan can read an inline module's items.
    pub inner: Option<std::ops::Range<usize>>,
}

/// Every item at the top level of `text`, in order, with its attributes. Inner
/// attributes (`#![...]`) are skipped.
pub fn items(text: &str) -> Vec<Item> {
    let original: Vec<char> = text.chars().collect();
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let line_of = line_index(&src);
    let mut out = Vec::new();
    let mut attrs = Vec::new();
    let mut i = skip_ws(&src, 0);
    while i < src.len() {
        if src[i] == '#' {
            let inner = src.get(i + 1) == Some(&'!');
            let open = if inner { i + 2 } else { i + 1 };
            if src.get(open) == Some(&'[') {
                let close = matching(&src, open);
                if !inner {
                    attrs.push(attr_text(&original[open + 1..close]));
                }
                i = skip_ws(&src, close + 1);
                continue;
            }
        }
        if src[i] == ';' {
            i = skip_ws(&src, i + 1);
            continue;
        }
        // At least one char per pass, whatever `item_end` returns: a scan
        // that stops advancing would hang the guard instead of failing it.
        let end = item_end(&src, i, false).max(i + 1);
        let (vis, kind, name) = item_head(&src, i);
        out.push(Item {
            attrs: std::mem::take(&mut attrs),
            vis,
            kind,
            name,
            line: line_of(i),
            block: end > 0 && src[end - 1] == '}',
            inner: block_open(&src, i, end).map(|open| open + 1..end - 1),
        });
        i = skip_ws(&src, end);
    }
    out
}

/// Every attribute in `text` at any depth, outer or inner, its inside
/// spelled as in [`Item::attrs`].
pub fn attributes(text: &str) -> Vec<String> {
    let original: Vec<char> = text.chars().collect();
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if src[i] == '#' {
            let open = if src.get(i + 1) == Some(&'!') {
                i + 2
            } else {
                i + 1
            };
            if src.get(open) == Some(&'[') {
                let close = matching(&src, open);
                out.push(attr_text(&original[open + 1..close]));
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The `{` opening the block that closes the item spanning `start..end`,
/// when the item ends in one.
fn block_open(src: &[char], start: usize, end: usize) -> Option<usize> {
    if end == 0 || src[end - 1] != '}' {
        return None;
    }
    let mut depth = 0i32;
    for k in start..end {
        match src[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if depth == 0 => return (matching(src, k) == end - 1).then_some(k),
            _ => {}
        }
    }
    None
}

/// The visibility, kind and name of the item whose first token is at `i`.
fn item_head(src: &[char], i: usize) -> (String, String, String) {
    let mut k = i;
    let mut vis = String::new();
    if is_word_at(src, k, "pub") {
        vis = String::from("pub");
        k = skip_ws(src, k + 3);
        if src.get(k) == Some(&'(') {
            let close = matching(src, k);
            vis = format!("pub({})", squeezed(&src[k + 1..close]));
            k = close + 1;
        }
    }
    loop {
        k = skip_ws(src, k);
        let (word, end) = word_at(src, k);
        match word.as_str() {
            // `extern "C"`: the ABI string is blanked, so it reads as space.
            "async" | "unsafe" | "extern" | "default" => k = end,
            "const" if word_at(src, skip_ws(src, end)).0 == "fn" => k = end,
            "use" => {
                let semi = (end..src.len())
                    .find(|&p| src[p] == ';')
                    .unwrap_or(src.len());
                return (vis, word, squeezed(&src[end..semi]));
            }
            "macro_rules" => {
                let bang = skip_ws(src, end);
                let (name, _) = word_at(src, skip_ws(src, bang + 1));
                return (vis, word, name);
            }
            "impl" => return (vis, word, String::new()),
            _ if src.get(skip_ws(src, end)) == Some(&'!') => {
                return (vis, String::new(), String::new())
            }
            _ => {
                let (name, _) = word_at(src, skip_ws(src, end));
                return (vis, word, name);
            }
        }
    }
}

/// An attribute's inside, `source`, as [`Item::attrs`] spells it: comments
/// and whitespace removed outside string literals, and each literal written
/// `"..."` around its complete decoded value, so a `#[path]` keeps its
/// spaces and backslashes.
fn attr_text(source: &[char]) -> String {
    // Most attributes (`test`, `derive(..)`, `cfg(test)`) hold no literal and
    // no comment: nothing to decode.
    if !source.iter().any(|c| matches!(c, '"' | '/')) {
        return squeezed(source);
    }
    let code = blank(&source.iter().collect::<String>(), Literals::Decoded);
    let mut out = String::new();
    let mut in_string = false;
    for c in code.chars() {
        if c == '"' {
            in_string = !in_string;
        }
        if in_string || c == '"' || !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}

/// `chars` as a string with every whitespace character removed.
fn squeezed(chars: &[char]) -> String {
    chars.iter().filter(|c| !c.is_whitespace()).collect()
}

/// A lookup from a char index in `src` to its 1-based line, in log time.
fn line_index(src: &[char]) -> impl Fn(usize) -> usize {
    let starts: Vec<usize> = src
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '\n')
        .map(|(k, _)| k)
        .collect();
    move |i| starts.partition_point(|&nl| nl < i) + 1
}

/// The body of the first production fn named `name` in `text`, blanked as
/// [`FnItem::body`] is.
pub fn fn_body(text: &str, name: &str) -> Option<String> {
    fn_items(text)
        .into_iter()
        .find(|f| f.name == name && f.body.is_some())
        .and_then(|f| f.body)
}

/// Every `.rs` file under `dir`, in sorted path order.
pub fn rust_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in
            std::fs::read_dir(&d).unwrap_or_else(|e| panic!("reading {}: {e}", d.display()))
        {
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

/// When an attribute opens at `i`, the index just past it, or past the item
/// it gates when that item is test-only.
///
/// The attribute is read from `original`, the source at the same positions:
/// the blanked copy has lost the string in `cfg(feature = "test-support")`.
fn skip_attribute(src: &[char], original: &[char], i: usize, commas: bool) -> Option<usize> {
    if src[i] != '#' || src.get(i + 1) != Some(&'[') {
        return None;
    }
    let end = matching(src, i + 1);
    let attr = attr_text(&original[i + 2..end]);
    let after = end + 1;
    Some(if is_test_only(&attr) {
        item_end(src, after, commas).max(after)
    } else {
        after
    })
}

/// Whether the attribute `attr`, whitespace removed, compiles its item into
/// test builds only.
pub fn is_test_only(attr: &str) -> bool {
    attr == "cfg(test)" || attr == "cfg(feature=\"test-support\")"
}

/// `text` as a production build compiles it: comments and literals blanked
/// as in [`blank_literals_and_comments`], and every test-only item blanked
/// whole, the rest of the file kept. Positions and newlines are unchanged.
pub fn production_text(text: &str) -> String {
    let original: Vec<char> = text.chars().collect();
    let mut src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    for range in test_item_ranges(&original, &src) {
        blank_span(&mut src[range]);
    }
    src.into_iter().collect()
}

/// As [`production_text`], but with one-line string literals kept as
/// [`blank_comments_and_prose`] keeps them, for a scan that reads the key or
/// op a call passes.
pub fn production_code(text: &str) -> String {
    blank_test_items(text, blank_comments_and_prose(text))
}

/// `blanked`, a view of `text` at the same char positions, with every
/// test-only item blanked whole. Where those items start and end is read from
/// the fully blanked view only ([`test_item_ranges`]), so no literal kept in
/// `blanked` can move a boundary.
fn blank_test_items(text: &str, blanked: String) -> String {
    let original: Vec<char> = text.chars().collect();
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let mut out: Vec<char> = blanked.chars().collect();
    for range in test_item_ranges(&original, &src) {
        blank_span(&mut out[range]);
    }
    out.into_iter().collect()
}

/// Every char of `span` but newlines, turned to a space.
fn blank_span(span: &mut [char]) {
    for c in span {
        if *c != '\n' {
            *c = ' ';
        }
    }
}

/// The char ranges of the test-only items in `original`, attribute
/// included, read from `src`, its [`blank_literals_and_comments`] view.
fn test_item_ranges(original: &[char], src: &[char]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    // The open brackets around `i`. Whether a `,` ends an item there (inside
    // `(` and `[`, and inside the `{` of a struct, enum, union or match; not
    // in a block, an impl, a module or at the top level) is only worked out
    // when an attribute sits inside it.
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if src[i] == '#' && src.get(i + 1) == Some(&'[') {
            let in_list = open
                .last()
                .is_some_and(|&o| src[o] != '{' || is_list_brace(src, o));
            let next = skip_attribute(src, original, i, in_list).unwrap_or(i + 1);
            let attr_end = matching(src, i + 1) + 1;
            if next > attr_end {
                ranges.push(i..next);
            }
            i = next.max(i + 1);
            continue;
        }
        match src[i] {
            '(' | '[' | '{' => open.push(i),
            ')' | ']' | '}' => {
                open.pop();
            }
            _ => {}
        }
        i += 1;
    }
    ranges
}

/// The lines of `text` where `needle` appears in code a production build
/// compiles (see [`production_text`]), as (1-based line, trimmed line).
pub fn production_matches(text: &str, needle: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    production_text(text)
        .lines()
        .enumerate()
        .filter(|(_, code)| code.contains(needle))
        .map(|(n, _)| (n + 1, lines[n].trim().to_string()))
        .collect()
}

/// The visibility written in front of the `fn` keyword at `i`, past any
/// `async`, `const`, `unsafe`, `extern` or `default`.
fn vis_before(src: &[char], i: usize) -> String {
    let mut k = i;
    loop {
        while k > 0 && src[k - 1].is_whitespace() {
            k -= 1;
        }
        let end = k;
        while k > 0 && is_ident(src[k - 1]) {
            k -= 1;
        }
        let word: String = src[k..end].iter().collect();
        match word.as_str() {
            "async" | "const" | "unsafe" | "extern" | "default" => continue,
            "pub" => return word,
            "" if k > 0 && src[k - 1] == ')' => {
                let close = k - 1;
                let open = matching_back(src, close);
                let mut p = open;
                while p > 0 && src[p - 1].is_whitespace() {
                    p -= 1;
                }
                let is_pub =
                    p >= 3 && src[p - 3..p] == ['p', 'u', 'b'] && (p == 3 || !is_ident(src[p - 4]));
                if !is_pub {
                    return String::new();
                }
                let inner: String = src[open + 1..close]
                    .iter()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                return format!("pub({inner})");
            }
            _ => return String::new(),
        }
    }
}

/// The identifier starting at `i` (empty if none) and the index after it.
fn word_at(src: &[char], i: usize) -> (String, usize) {
    let mut j = i;
    while j < src.len() && is_ident(src[j]) {
        j += 1;
    }
    (src[i..j].iter().collect(), j)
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

/// The index of the `;` ending a bodiless signature that starts at `from`.
fn signature_end(src: &[char], from: usize) -> usize {
    let mut depth = 0i32;
    for (k, c) in src.iter().enumerate().skip(from) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => return k,
            _ => {}
        }
    }
    src.len()
}

/// Whether the `{` at `open` holds a comma-separated list (a struct, enum or
/// union body, or match arms) rather than statements or items: the code
/// since the previous `;`, `{` or `}` names `struct`, `enum`, `union` or
/// `match`.
fn is_list_brace(src: &[char], open: usize) -> bool {
    let start = src[..open]
        .iter()
        .rposition(|c| matches!(c, ';' | '{' | '}'))
        .map_or(0, |k| k + 1);
    let head = &src[start..open];
    let mut k = 0;
    while k < head.len() {
        if !is_ident(head[k]) {
            k += 1;
            continue;
        }
        let word = k;
        while k < head.len() && is_ident(head[k]) {
            k += 1;
        }
        let word = &head[word..k];
        if ["struct", "enum", "union", "match"]
            .iter()
            .any(|w| word.iter().copied().eq(w.chars()))
        {
            return true;
        }
    }
    false
}

/// The index just past the item, field, parameter, statement or arm that
/// starts at or after `from`, read in its own context:
///
/// - It ends at its `;` at depth 0, or just past the `{ ... }` closing it.
/// - When `commas` (it sits in a list: parameters, fields, variants, arms),
///   a `,` at depth 0 ends it. Elsewhere a comma ends nothing, so a where
///   clause's `T: Copy,` does not cut a top-level item. A closing bracket
///   that opened before `from` ends it without being consumed: a
///   `#[cfg(test)]` parameter does not run on past its fn's `)`.
/// - Once an `=` at depth 0 starts a value (`const X: T = if a { .. } else
///   { .. };`), braces are part of the value and only the `;` ends it; an
///   `if` block followed by `else` runs on as well.
/// - Before that `=`, `<`/`>` nest generics, so a `,` or `=` inside
///   `HashMap<K, V>` or `Iterator<Item = u8>` ends nothing.
///
/// Further attributes in front of it are part of the item.
fn item_end(src: &[char], from: usize, commas: bool) -> usize {
    let mut k = from;
    let mut depth = 0i32;
    let mut angle = 0i32;
    let mut value = false;
    while k < src.len() {
        let prev = if k > 0 { src[k - 1] } else { ' ' };
        let next = src.get(k + 1).copied().unwrap_or(' ');
        match src[k] {
            '#' if depth == 0 && next == '[' => {
                k = matching(src, k + 1);
            }
            '(' | '[' => depth += 1,
            ')' | ']' if depth == 0 => return k,
            ')' | ']' => depth -= 1,
            '}' if depth == 0 => return k,
            '<' if depth == 0 && !value => angle += 1,
            '>' if depth == 0 && !value && angle > 0 && prev != '-' && prev != '=' => angle -= 1,
            '=' if depth == 0
                && angle == 0
                && !value
                && next != '>'
                && next != '='
                && !matches!(prev, '=' | '!' | '<' | '>') =>
            {
                value = true;
            }
            ',' if commas && depth == 0 && angle == 0 => return k,
            '{' if depth == 0 => {
                let close = matching(src, k);
                let after = skip_ws(src, close + 1);
                if !value && word_at(src, after).0 != "else" {
                    return close + 1;
                }
                k = close;
            }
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

/// The index of the `(` opening the `)` at `close`.
fn matching_back(src: &[char], close: usize) -> usize {
    let mut depth = 0;
    for k in (0..=close).rev() {
        match src[k] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced ) at char {close}")
}

pub fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `text` as a whole identifier.
pub fn names(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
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
pub fn blank_literals_and_comments(text: &str) -> String {
    blank(text, Literals::Blank)
}

/// As [`blank_literals_and_comments`], but a string literal on one line,
/// plain, byte, C or raw, is kept so a scan can read the key or op a call
/// passes: written `"..."` with its escapes decoded (`"review\u{5f}key"`
/// reads `"review_key"`), padded with spaces to its width in the source so
/// every position and line stays where it was. A space, delimiter, quote,
/// backslash or control char inside it reads as [`LITERAL_STAND_IN`], so text
/// in a literal can neither make a `.get("` or `(p, "` of its own nor end
/// the call it sits in. A literal that spans lines (where code
/// samples live) is still blanked whole.
pub fn blank_comments_and_prose(text: &str) -> String {
    blank(text, Literals::Kept)
}

/// What a space, control char, quote, backslash, bracket, `,` or `;` inside
/// a kept literal reads as: one char, so widths hold, that no scan takes for
/// code and whitespace collapsing cannot remove. A key holding one can match
/// no `PARAMS` row, so the guard reports it rather than approving a
/// look-alike.
pub const LITERAL_STAND_IN: char = '\u{fffd}';

/// The kept form of the string literal `span` (prefix and quotes included),
/// as [`blank_comments_and_prose`] keeps it, or `None` when it spans lines.
fn kept_literal(span: &[char], raw: bool) -> Option<String> {
    if span.contains(&'\n') {
        return None;
    }
    let text = literal_value(span, raw);
    let mut out = String::from('"');
    out.extend(text.chars().map(|c| {
        if c.is_whitespace() || c.is_control() || "\"\\()[]{},;".contains(c) {
            LITERAL_STAND_IN
        } else {
            c
        }
    }));
    out.push('"');
    let width = out.chars().count();
    out.extend(std::iter::repeat_n(' ', span.len().saturating_sub(width)));
    Some(out)
}

/// The complete value the string literal `span` (prefix and quotes
/// included) spells: a raw string's body as written, any other's with its
/// escapes decoded.
fn literal_value(span: &[char], raw: bool) -> String {
    let open = span.iter().position(|c| *c == '"').unwrap_or(0);
    let close = span.iter().rposition(|c| *c == '"').unwrap_or(span.len());
    let body = &span[(open + 1).min(close)..close];
    if raw {
        body.iter().collect()
    } else {
        unescape(body)
    }
}

/// The text a plain string literal's `body` spells, its escapes decoded. A
/// decoded string is never longer than its source.
fn unescape(body: &[char]) -> String {
    let mut out = String::new();
    let mut k = 0;
    while k < body.len() {
        if body[k] != '\\' || k + 1 >= body.len() {
            out.push(body[k]);
            k += 1;
            continue;
        }
        let esc = body[k + 1];
        k += 2;
        match esc {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'x' => {
                let hex: String = body[k..(k + 2).min(body.len())].iter().collect();
                out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                k += 2;
            }
            'u' if body.get(k) == Some(&'{') => {
                let close = body[k..]
                    .iter()
                    .position(|c| *c == '}')
                    .map_or(body.len(), |p| k + p);
                let hex: String = body[k + 1..close].iter().filter(|c| **c != '_').collect();
                out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                k = close + 1;
            }
            other => out.push(other),
        }
    }
    out
}

/// What [`blank`] does with a string literal.
#[derive(Clone, Copy, PartialEq)]
enum Literals {
    /// Spaces, newlines kept.
    Blank,
    /// [`kept_literal`]'s form: one-line literals decoded, sanitized and
    /// padded to their width; the rest blanked.
    Kept,
    /// `"..."` around the complete decoded value, unpadded: for an
    /// attribute, whose positions no scan uses.
    Decoded,
}

fn blank(text: &str, literals: Literals) -> String {
    let s: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, span: &[char]| {
        out.extend(span.iter().map(|c| if *c == '\n' { '\n' } else { ' ' }));
    };
    let mut i = 0;
    while i < s.len() {
        let prev_ident = i > 0 && is_ident(s[i - 1]);
        // `Some(raw)` when the span below is a string literal.
        let mut literal = None;
        let end = if s[i] == '/' && s.get(i + 1) == Some(&'/') {
            s[i..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(s.len(), |p| i + p)
        } else if s[i] == '/' && s.get(i + 1) == Some(&'*') {
            block_comment_end(&s, i)
        } else if !prev_ident && raw_string_start(&s, i).is_some() {
            let (quote, hashes) = raw_string_start(&s, i).unwrap();
            literal = Some(true);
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
            literal = Some(false);
            let mut k = if s[i] == '"' { i + 1 } else { i + 2 };
            while s[k] != '"' {
                k += if s[k] == '\\' { 2 } else { 1 };
            }
            k + 1
        } else if s[i] == '\'' && s.get(i + 1) == Some(&'\\') {
            // Past the escaped char first: in `'\''` it is the quote itself.
            let mut k = i + 3;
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
        match (literal, literals) {
            (Some(raw), Literals::Kept) => match kept_literal(&s[i..end], raw) {
                Some(kept) => out.push_str(&kept),
                None => blank(&mut out, &s[i..end]),
            },
            (Some(raw), Literals::Decoded) => {
                out.push('"');
                out.push_str(&literal_value(&s[i..end], raw));
                out.push('"');
            }
            _ => blank(&mut out, &s[i..end]),
        }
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

/// The shared mutation fixture every source guard must turn red on (task
/// #95): `tests/fixtures/source-guards.rs`.
pub const GUARD_FIXTURE: &str = include_str!("../fixtures/source-guards.rs");
