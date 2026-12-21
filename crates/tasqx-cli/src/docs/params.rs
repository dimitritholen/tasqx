//! Parameter and field lists.

use super::parts::row_slug;
use crate::html::esc;

#[cfg(test)]
mod tests;

/// One row of a [`param_table`].
pub(super) struct Param<'a> {
    /// The parameter or flag, as the reader types it.
    pub(super) name: &'a str,
    /// Its shape — `string`, `&lt;name&gt;`, `bool` — in a muted mono badge.
    pub(super) ty: &'a str,
    pub(super) required: bool,
    /// The value assumed when it is omitted, when there is one to state.
    pub(super) default: Option<&'a str>,
    /// Trusted markup, like every other description in this file.
    pub(super) html_desc: std::borrow::Cow<'a, str>,
}

/// A parameter list: one addressable row per parameter.
///
/// Each row carries `id="<section>-<name>"`, so a section can link to a single
/// parameter the way an API reference is actually quoted ("see `--socket`"),
/// and `data-param`, which is what the sidebar search scans — a parameter is
/// the thing a reader looks for by name, and it is not a heading.
///
/// `section` is the extra argument the id scheme needs: the row cannot know
/// which block it was rendered into, and two sections may well both document a
/// `--json`.
pub(super) fn param_table(section: &str, rows: &[Param]) -> String {
    let mut out = String::new();
    for r in rows {
        let name = esc(r.name);
        let pill = if r.required {
            "<span class=\"pill req\">required</span>"
        } else {
            "<span class=\"pill opt\">optional</span>"
        };
        let def = match r.default {
            Some(d) => format!(
                "<span class=\"pdef\">default <code>{}</code></span>",
                esc(d)
            ),
            None => String::new(),
        };
        // `dt`/`dd` inside a `<div>` is a valid group in a `<dl>` (the div
        // carries the id, target highlight and border; the list gives a
        // screen reader "term, definition" instead of an anonymous pair of
        // divs — PR #61 review).
        out.push_str(&format!(
            "<div class=\"param\" id=\"{section}-{slug}\" data-param=\"{name}\">\
               <dt class=\"param-h\"><code class=\"pname\">{name}</code>\
                 <span class=\"badge\">{ty}</span>{pill}{def}</dt>\
               <dd class=\"param-d\">{desc}</dd>\
             </div>",
            slug = row_slug(r.name),
            ty = esc(r.ty),
            desc = r.html_desc,
        ));
    }
    format!("<dl class=\"params\">{out}</dl>")
}

/// The opening tag of one [`field_list`] row, which tests split a page on.
pub(super) const FIELD_ROW: &str = "<div class=\"param field\">";

/// A response field list: the [`param_table`] look for what comes back.
///
/// Each row is `(head, desc)`, both trusted markup — the head is the name, its
/// type badge, presence pill and any variant label, the desc goes under them.
/// A four-column table in the half-width reference column let a long field
/// name push the description off the edge at every width; stacked, the name
/// and the sentence each get the whole column. No id and no `data-param`: a
/// response key is not what the sidebar search is for.
pub(super) fn field_list(rows: &[(String, String)]) -> String {
    let mut out = String::new();
    for (head, desc) in rows {
        out.push_str(&format!(
            "{FIELD_ROW}<dt class=\"param-h\">{head}</dt><dd class=\"param-d\">{desc}</dd></div>"
        ));
    }
    format!("<dl class=\"params\">{out}</dl>")
}

/// Split a `(flag, effect)` cell like `<code>--theme &lt;name&gt;</code>` into
/// the plain name a [`Param`] row shows and the value shape its badge carries.
///
/// The alternative was a second table spelling the two halves out beside
/// [`GLOBAL_FLAGS`], which the cmddoc guard already binds to clap — and a copy
/// of a guarded list is exactly the drift this file exists to refuse. A flag
/// with no value gets the badge `flag`, which is what it is.
pub(super) fn split_flag(cell: &str) -> (String, String) {
    let plain = cell
        .replace("<code>", "")
        .replace("</code>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    match plain.find(" <") {
        Some(i) => (plain[..i].to_string(), plain[i + 1..].to_string()),
        None => (plain, "flag".to_string()),
    }
}
