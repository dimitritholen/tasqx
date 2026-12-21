//! What a report page may not hold: another request, or a script that reaches out.

const BANNED_TAGS: &[&str] = &["link", "iframe", "object", "embed", "base"];
const FETCHING_ATTRS: &[&str] = &[
    "src",
    "srcset",
    "poster",
    "action",
    "formaction",
    "ping",
    "data",
];
/// What the one inline script may not reach for: the network, the History
/// API (a `SecurityError` on `file://`), and dynamic code.
const SCRIPT_BANS: &[&str] = &[
    "fetch(",
    "XMLHttpRequest",
    "WebSocket",
    "EventSource",
    "importScripts",
    "import(",
    "pushState",
    "replaceState",
    "eval(",
    "new Function",
];

struct Tag {
    name: String,
    closing: bool,
    attrs: Vec<(String, String)>,
    /// Byte offset just past the closing `>`.
    end: usize,
}

pub(crate) fn violations(doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut scripts = 0usize;
    let mut rest = doc;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |i| &after[i + 3..]);
            continue;
        }
        let Some(tag) = parse_tag(rest) else {
            rest = &rest[1..];
            continue;
        };
        rest = &rest[tag.end..];
        if tag.closing {
            continue;
        }
        let name = tag.name.as_str();
        if BANNED_TAGS.contains(&name) {
            out.push(format!("<{name}> fetches or frames off-file content"));
        }
        for (attr, value) in &tag.attrs {
            let attr = attr.as_str();
            if attr == "href" || attr == "xlink:href" {
                if !value.starts_with('#') || value.len() < 2 {
                    out.push(format!(
                        "<{name} {attr}=\"{value}\"> is not an in-page anchor"
                    ));
                }
            } else if FETCHING_ATTRS.contains(&attr) {
                out.push(format!(
                    "<{name} {attr}=\"{value}\"> loads an external resource"
                ));
            } else if attr.starts_with("on") {
                out.push(format!("<{name} {attr}> is an inline event handler"));
            } else if attr == "style" {
                css_violations(value, &format!("<{name} style>"), &mut out);
            }
        }
        match name {
            "style" => {
                let (body, next) = raw_body(rest, "</style>");
                css_violations(body, "<style>", &mut out);
                rest = next;
            }
            "script" => {
                scripts += 1;
                let (body, next) = raw_body(rest, "</script>");
                for ban in SCRIPT_BANS {
                    if body.contains(ban) {
                        out.push(format!("<script> uses `{ban}`"));
                    }
                }
                rest = next;
            }
            _ => {}
        }
    }
    if scripts > 1 {
        out.push(format!("{scripts} <script> elements; the budget is one"));
    }
    out
}

fn css_violations(css: &str, at: &str, out: &mut Vec<String>) {
    if css.contains("@import") {
        out.push(format!("{at} contains @import"));
    }
    for (i, _) in css.match_indices("url(") {
        let target = css[i + 4..].trim_start_matches([' ', '\t', '\n', '"', '\'']);
        if !target.starts_with('#') {
            out.push(format!("{at} contains url() to something off-file"));
        }
    }
}

/// The raw body of a `<style>`/`<script>` element and what follows its
/// closing tag. Raw text may hold a bare `<`, so it is skipped as one
/// span rather than parsed for tags.
fn raw_body<'a>(rest: &'a str, close: &str) -> (&'a str, &'a str) {
    match rest.find(close) {
        Some(i) => (&rest[..i], &rest[i + close.len()..]),
        None => (rest, ""),
    }
}

/// `s` starts at `<`. `None` for a `<` that opens no element
/// (`<!doctype`, a stray bracket), which the caller steps over.
fn parse_tag(s: &str) -> Option<Tag> {
    let b = s.as_bytes();
    let mut i = 1;
    let closing = b.get(i) == Some(&b'/');
    if closing {
        i += 1;
    }
    let name_start = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b':' || b[i] == b'-') {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = s[name_start..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        if b[i] == b'>' {
            return Some(Tag {
                name,
                closing,
                attrs,
                end: i + 1,
            });
        }
        let attr_start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let attr = s[attr_start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if let Some(&q) = b.get(i).filter(|q| **q == b'"' || **q == b'\'') {
                i += 1;
                let v_start = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = s[v_start..i].to_string();
                i += 1;
            } else {
                let v_start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = s[v_start..i].to_string();
            }
        }
        attrs.push((attr, value));
    }
}
