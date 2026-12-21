//! The small pieces of markup every page is built from.

use crate::html::esc;

#[cfg(test)]
mod tests;

pub(super) fn p(html: &str) -> String {
    format!("<p>{html}</p>")
}

pub(super) fn lead(html: &str) -> String {
    format!("<p class=\"lead\">{html}</p>")
}

/// A heading of a page, which its "On this page" list links to.
pub(super) fn h2(id: &str, text: &str) -> String {
    format!("<h2 id=\"{id}\">{}</h2>", esc(text))
}

pub(super) fn note(html: &str) -> String {
    format!("<div class=\"note\"><p>{html}</p></div>")
}

/// An identifier that links to its own page: `link("cli-add", "add")`.
pub(super) fn code_link(id: &str, name: &str) -> String {
    format!("<a href=\"#{id}\"><code>{}</code></a>", esc(name))
}

/// Text that is neither a command nor its output: a grammar, a synopsis, JSON.
pub(super) fn pre_plain(text: &str) -> String {
    format!(
        "<div class=\"term\">{}</div>",
        super::term::out_block(&esc(text))
    )
}

/// The id of a heading. **Frozen**: every dash is kept, so `a -- b` and `a b`
/// are two ids.
pub(super) fn slug(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// The id of a parameter's row: [`slug`] with the dashes run together, so
/// `-p, --priority` is `p-priority`.
pub(super) fn row_slug(name: &str) -> String {
    slug(name)
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// A description as the page's opening line and the rest under it: some are a
/// paragraph, and a paragraph in the size of a lead is hard to read.
pub(super) fn opening(html: &str) -> String {
    let (first, rest) = split_sentence(html);
    match rest {
        "" => lead(first),
        rest => format!("{}{}", lead(first), p(rest)),
    }
}

/// The first sentence of a text, and the rest of it. Cut at a sentence rather
/// than at a number of characters, so both halves are whole.
pub(super) fn split_sentence(text: &str) -> (&str, &str) {
    let ends = |i: &usize| !text[..*i].ends_with("incl") && !text[..*i].ends_with("e.g");
    let mut stops = text.match_indices(". ").map(|(i, _)| i);
    let cut = stops.find(ends).map_or(text.len(), |i| i + 1);
    (text[..cut].trim(), text[cut..].trim())
}

/// Inline `code` spans out of a plain sentence, escaped.
///
/// The descriptions the reference pages render are written for other readers
/// too: an agent (the MCP schemas), a terminal (`cmddoc`) and a Rust reader
/// (`tasqx_core::response_docs`). All three spell an identifier in backticks.
/// The code spans are added AFTER escaping, so nothing a description carries can
/// become a tag.
pub(super) fn describe(text: &str) -> String {
    let escaped = esc(text);
    let mut out = String::with_capacity(escaped.len());
    let mut open = false;
    for ch in escaped.chars() {
        if ch == '`' {
            out.push_str(if open { "</code>" } else { "<code>" });
            open = !open;
        } else {
            out.push(ch);
        }
    }
    if open {
        out.push_str("</code>");
    }
    out
}
