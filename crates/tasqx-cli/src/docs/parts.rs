//! The small pieces of markup every page is built from.

use crate::html::esc;

#[cfg(test)]
mod tests;

/// A lead paragraph, emitted as trusted HTML so it can carry `<code>`/`<em>` like
/// the table cells already do. Every caller is a compile-time literal in this file
/// and this page renders no store data, so there is no untrusted input to escape.
/// Escaping here silently printed the tags as text instead. Note the contrast with
/// `html.rs`, which renders task titles and must keep escaping them.
pub(super) fn lead(text: &str) -> String {
    format!("<p class=\"lead\">{text}</p>")
}

/// A section heading, anchored `h-` + its [`slug`].
pub(super) fn h3(text: &str) -> String {
    format!("<h3 id=\"h-{}\">{}</h3>", slug(text), esc(text))
}

/// A prose paragraph. **Trusted markup**: the argument is a literal in this file,
/// never user input, so inline `<code>`/`<a>` are intentional. Nothing reaching
/// these builders comes from the store or from argv.
pub(super) fn p(html: &str) -> String {
    format!("<p>{html}</p>")
}

pub(super) fn note(html: &str) -> String {
    format!("<div class=\"callout note\"><span class=\"tag\">Note</span><p>{html}</p></div>")
}

/// A preformatted block with no command line (grammar, config, JSON). Escaped.
pub(super) fn pre_plain(text: &str) -> String {
    format!("<pre class=\"plain\"><code>{}</code></pre>", esc(text))
}

/// The site's one slug: an ASCII letter or digit lowercased, anything else a
/// `-` of its own.
///
/// Not collapsing, on purpose: it is the scheme every `#h-…` anchor already
/// shipped under (`h-work-it--finish-it`), and those links are frozen. A
/// caller that wants the readable spelling collapses the runs itself
/// ([`param_table`]'s row ids).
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

/// [`slug`] with each run of dashes collapsed and the ends trimmed:
/// `--theme <name>` is `theme-name`, the id a parameter row has always carried.
pub(super) fn row_slug(name: &str) -> String {
    slug(name)
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// A two-column reference block: prose left, the code that goes with it right.
///
/// The shape every API reference the reader already knows uses, and the reason
/// is the same one: the sentence explaining a call and the call itself are read
/// together, not one after the other. `.ref-code` is `position: sticky` inside
/// its own grid row, so the example stays put while its prose scrolls and is
/// gone the moment the next section starts — a page-level sticky panel would
/// instead show the previous section's code next to this one's words.
///
/// Under 60rem the grid collapses to one column and the code follows the prose,
/// because two 20rem columns are worse than one of either.
///
/// `title` is escaped; `left_html` and `right_html` are trusted markup built by
/// the helpers above, like every other builder in this file.
pub(super) fn ref_section(id: &str, title: &str, left_html: &str, right_html: &str) -> String {
    format!(
        "<section class=\"ref\" id=\"{id}\">\
           <div class=\"ref-main\"><h3 class=\"ref-h\" id=\"h-{id}\">{title}</h3>{left_html}</div>\
           <div class=\"ref-code\">{right_html}</div>\
         </section>",
        title = esc(title),
    )
}

/// A tab strip over alternative renderings of one thing: `(label, html)`.
///
/// The first tab is the one a fresh reader sees. After that the *label* — CLI,
/// JSON API, MCP — is remembered in `localStorage` and applied to every strip
/// on the page, so a reader who came for the JSON API is not re-choosing it in
/// every section. It is a label and not an index on purpose: strips do not all
/// carry the same tabs in the same order, and an index would land on whatever
/// happened to be third.
pub(super) fn tabs(panels: &[(&str, &str)]) -> String {
    let mut strip = String::new();
    let mut body = String::new();
    for (i, (label, html)) in panels.iter().enumerate() {
        let on = if i == 0 { " active" } else { "" };
        let key = esc(label);
        strip.push_str(&format!(
            "<button class=\"tab{on}\" type=\"button\" data-tab=\"{key}\">{key}</button>"
        ));
        body.push_str(&format!(
            "<div class=\"tabpanel{on}\" data-tab=\"{key}\">{html}</div>"
        ));
    }
    format!("<div class=\"tabs\"><div class=\"tabstrip\">{strip}</div>{body}</div>")
}

/// A tab panel for content that does not exist yet.
///
/// Marked with a class the script reads: a remembered tab label is *not*
/// applied to a strip whose panel for that label is one of these. Otherwise one
/// click on "JSON API" would turn every code column on the page into a promise,
/// which reads as a broken page rather than an unfinished section.
pub(super) fn soon(what: &str) -> String {
    format!("<div class=\"soon\"><p>{}</p></div>", esc(what))
}
