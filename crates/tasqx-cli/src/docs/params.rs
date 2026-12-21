//! Lists of options, parameters, arguments and response fields.

use std::borrow::Cow;

use tasqx_core::response_docs::FieldDoc;

use super::parts::row_slug;
use crate::html::esc;

#[cfg(test)]
mod tests;

/// One row of a [`param_table`].
#[derive(Default)]
pub(super) struct Param<'a> {
    /// The option or parameter, as the reader types it.
    pub(super) name: Cow<'a, str>,
    /// Its shape: `string`, `<name>`, `H|M|L`. Empty for a switch.
    pub(super) ty: Cow<'a, str>,
    pub(super) required: bool,
    /// The value assumed when it is left out, when there is one to state.
    pub(super) default: Option<Cow<'a, str>>,
    /// Trusted markup.
    pub(super) html_desc: Cow<'a, str>,
    /// How to write the same thing inside a task's title: `due:`.
    pub(super) inline: &'a [&'a str],
}

/// A list with one addressable row per parameter: `id="<section>-<name>"`, so
/// a link can name a single option, and `data-param`, which the search reads.
///
/// A third column, for what to write in a task's title, is there when any row
/// has something in it.
pub(super) fn param_table(section: &str, what: &str, rows: &[Param]) -> String {
    let inline = rows.iter().any(|r| !r.inline.is_empty());
    let head = if inline { "<th>In the title</th>" } else { "" };
    let body: String = rows.iter().map(|r| param_row(section, r, inline)).collect();
    format!(
        "<table class=\"opts{}\"><thead class=\"vh\"><tr><th>{what}</th>{head}\
         <th>What it does</th></tr></thead><tbody>{body}</tbody></table>",
        if inline { " three" } else { "" },
    )
}

fn param_row(section: &str, r: &Param, inline: bool) -> String {
    let name = esc(&r.name);
    let ty = match r.ty.as_ref() {
        "" => String::new(),
        ty => format!(" <i>{}</i>", esc(ty)),
    };
    let required = if r.required { " <em>required</em>" } else { "" };
    let spellings: String = r
        .inline
        .iter()
        .map(|s| format!("<code>{s}</code>"))
        .collect();
    let inline = if inline {
        format!("<td>{spellings}</td>")
    } else {
        String::new()
    };
    let default = r.default.as_ref().map_or(String::new(), |d| {
        format!(" Default <code>{}</code>.", esc(d))
    });
    format!(
        "<tr id=\"{section}-{slug}\" data-param=\"{name}\"><td><code>{name}</code>{ty}{required}</td>\
         {inline}<td>{desc}{default}</td></tr>",
        slug = row_slug(&r.name),
        desc = r.html_desc,
    )
}

/// The opening tag of one [`field_list`] row, which tests split a page on.
pub(super) const FIELD_ROW: &str = "<tr class=\"field\">";

/// What a response carries: rows of `(head, description)`, both trusted
/// markup. The head is the key, its type and when it can be missing.
pub(super) fn field_list(rows: &[(String, String)]) -> String {
    let body: String = rows
        .iter()
        .map(|(head, desc)| format!("{FIELD_ROW}<td>{head}</td><td>{desc}</td></tr>"))
        .collect();
    format!(
        "<table class=\"opts\"><thead class=\"vh\"><tr><th>Field</th><th>What it holds</th></tr>\
         </thead><tbody>{body}</tbody></table>"
    )
}

/// The first cell of a [`field_list`] row: a response's key, its type, and
/// whether a reader has to check for it. A row that says neither is always
/// there and never `null`.
pub(super) fn field_head(name: &str, f: &FieldDoc) -> String {
    format!(
        "<code class=\"fname\">{}</code> <i>{}</i>{}",
        esc(name),
        esc(f.ty),
        presence(f.null_ok, f.optional),
    )
}

fn presence(null_ok: bool, optional: bool) -> &'static str {
    match (null_ok, optional) {
        (_, true) => " <em>can be missing</em>",
        (true, _) => " <em>can be null</em>",
        _ => "",
    }
}

/// Split a `(flag, effect)` cell like `<code>--theme &lt;name&gt;</code>` into
/// the name a [`Param`] row shows and the shape of its value, which is empty
/// for a switch.
pub(super) fn split_flag(cell: &str) -> (String, String) {
    let plain = cell
        .replace("<code>", "")
        .replace("</code>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    match plain.split_once(" <") {
        Some((name, shape)) => (name.to_string(), format!("<{shape}")),
        None => (plain, String::new()),
    }
}
