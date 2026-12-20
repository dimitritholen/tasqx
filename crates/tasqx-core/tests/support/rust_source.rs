//! A small Rust source reader for the tests that check tasqx-core's own code:
//! `fn_length.rs`, `visibility.rs`, `source_guard.rs` and the handler-event
//! scan in `engine.rs`.
//!
//! It blanks comments, string literals and char literals before it looks at
//! anything, so a `{`, a `fn` or a `pub` inside one is not code. Items under
//! `#[cfg(test)]` or `#[cfg(feature = "test-support")]` are skipped, and no
//! other attribute is. Each test binary includes this file with `#[path]` and
//! uses part of it, hence the `dead_code` allowance.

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
    /// The body including its braces, blanked the same way; `None` when the
    /// declaration has no body.
    pub body: Option<String>,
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
    let original: Vec<char> = text.chars().collect();
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let line_of = |i: usize| src[..i].iter().filter(|c| **c == '\n').count() + 1;
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if let Some(next) = skip_attribute(&src, &original, i) {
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
    let original: Vec<char> = text.chars().collect();
    let src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut i = 0;
    while i < src.len() {
        if let Some(next) = skip_attribute(&src, &original, i) {
            i = next;
            continue;
        }
        match src[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && is_word_at(&src, i, "pub") {
            if let Some((item, end)) = vis_item_at(&src, i) {
                out.push(item);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The item whose visibility starts at `i`, and the index after its name.
fn vis_item_at(src: &[char], i: usize) -> Option<(VisItem, usize)> {
    let mut k = i + 3;
    let mut vis = String::from("pub");
    let after = skip_ws(src, k);
    if src.get(after) == Some(&'(') {
        let close = matching(src, after);
        let inner: String = src[after + 1..close]
            .iter()
            .filter(|c| !c.is_whitespace())
            .collect();
        vis = format!("pub({inner})");
        k = close + 1;
    }
    loop {
        k = skip_ws(src, k);
        let (word, end) = word_at(src, k);
        match word.as_str() {
            "async" | "unsafe" | "extern" => k = end,
            "const" if word_at(src, skip_ws(src, end)).0 == "fn" => k = end,
            "use" => {
                let semi = (end..src.len()).find(|&p| src[p] == ';')?;
                let name = src[end..semi]
                    .iter()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                return Some((
                    VisItem {
                        vis,
                        kind: word,
                        name,
                    },
                    semi,
                ));
            }
            "fn" | "struct" | "enum" | "trait" | "type" | "const" | "static" | "mod" | "union" => {
                let (name, name_end) = word_at(src, skip_ws(src, end));
                return (!name.is_empty()).then_some((
                    VisItem {
                        vis,
                        kind: word,
                        name,
                    },
                    name_end,
                ));
            }
            _ => return None,
        }
    }
}

/// When an attribute opens at `i`, the index just past it, or past the item
/// it gates when that item is test-only.
///
/// The attribute is read from `original`, the unblanked text at the same
/// positions: the blanked copy has lost the string in
/// `cfg(feature = "test-support")`.
fn skip_attribute(src: &[char], original: &[char], i: usize) -> Option<usize> {
    if src[i] != '#' || src.get(i + 1) != Some(&'[') {
        return None;
    }
    let end = matching(src, i + 1);
    let attr: String = original[i + 2..end]
        .iter()
        .filter(|c| !c.is_whitespace())
        .collect();
    let after = end + 1;
    Some(
        if attr == "cfg(test)" || attr == "cfg(feature=\"test-support\")" {
            item_end(src, after)
        } else {
            after
        },
    )
}

/// `text` as a production build compiles it: comments and literals blanked
/// as in [`blank_literals_and_comments`], and every test-only item blanked
/// whole, the rest of the file kept. Positions and newlines are unchanged.
pub fn production_text(text: &str) -> String {
    let original: Vec<char> = text.chars().collect();
    let mut src: Vec<char> = blank_literals_and_comments(text).chars().collect();
    let mut i = 0;
    while i < src.len() {
        match skip_attribute(&src, &original, i) {
            Some(next) => {
                let attr_end = matching(&src, i + 1) + 1;
                if next > attr_end {
                    for c in &mut src[i..next] {
                        if *c != '\n' {
                            *c = ' ';
                        }
                    }
                }
                i = next;
            }
            None => i += 1,
        }
    }
    src.into_iter().collect()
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
