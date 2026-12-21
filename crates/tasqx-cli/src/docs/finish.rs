//! The last step for the markup of every page, whoever built it.

use super::refs;

#[cfg(test)]
mod tests;

/// The longest name kept on one line. A longer one is a command or a path, and
/// has to be able to wrap on a phone.
const LONGEST_NAME: usize = 26;

/// Drop the decision numbers from a page's text, and let long code wrap. What
/// is inside a `<pre>` is a command or its output, and stays as it is.
pub(super) fn finish(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((text, block)) = rest.split_once("<pre") {
        let end = block.find("</pre>").expect("a pre is closed");
        out.push_str(&prose(text));
        out.push_str("<pre");
        out.push_str(&block[..end]);
        rest = &block[end..];
    }
    out.push_str(&prose(rest));
    out
}

/// Markup with no `<pre>` in it: what is between the tags is text.
fn prose(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    for (i, piece) in html.split('<').enumerate() {
        let (tag, text) = match piece.split_once('>') {
            Some((tag, text)) if i > 0 => (tag, text),
            _ => ("", piece),
        };
        if i > 0 {
            let long = tag == "code" && text.chars().count() > LONGEST_NAME;
            let tag = if long { "code class=\"long\"" } else { tag };
            out.push_str(&format!("<{tag}>"));
        }
        out.push_str(&refs::strip(text));
    }
    out
}
