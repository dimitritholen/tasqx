//! Tables, whose cells carry their column header for a phone and for a screen
//! reader.

use crate::html::esc;

/// A table. Headers are escaped; cells are **trusted markup** (literals in this
/// file) so they can carry `<code>` and cross-page links.
pub(super) fn table(headers: &[&str], rows: &[&[&str]]) -> String {
    let owned: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| (*c).to_string()).collect())
        .collect();
    table_owned(headers, &owned)
}

/// [`table`] for rows built at runtime (the verb and method tables, generated
/// from `VERBS` / `METHODS`). Same contract: headers escaped, cells trusted.
pub(super) fn table_owned(headers: &[&str], rows: &[Vec<String>]) -> String {
    table_with_id(&next_table_id(), headers, rows)
}

/// [`table_owned`] under a table id the caller chose.
pub(super) fn table_with_id(tid: &str, headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut h = String::new();
    let mut header_ids: Vec<String> = Vec::with_capacity(headers.len());
    for (i, x) in headers.iter().enumerate() {
        let hid = format!("{tid}-h{i}");
        h.push_str(&format!("<th id=\"{hid}\">{}</th>", esc(x)));
        header_ids.push(hid);
    }
    let mut b = String::new();
    for row in rows {
        b.push_str("<tr>");
        // `data-label` is the column header a cell shows under 60rem, where a
        // row stacks into a card; `headers` is the same pairing for
        // assistive tech, which the stacked breakpoint keeps `thead` visible
        // to (PR #61 review) rather than `display: none`.
        for (i, cell) in row.iter().enumerate() {
            let label = headers.get(i).copied().unwrap_or_default();
            let hid = header_ids.get(i).map(String::as_str).unwrap_or_default();
            b.push_str(&format!(
                "<td data-label=\"{}\" headers=\"{hid}\">{cell}</td>",
                esc(label)
            ));
        }
        b.push_str("</tr>");
    }
    // The wrapper is what scrolls, so a wide table never scrolls the page.
    format!(
        "<div class=\"tw\"><table class=\"grid\"><thead><tr>{h}</tr></thead><tbody>{b}</tbody></table></div>"
    )
}

/// Start the ids of [`next_table_id`] over.
pub(super) fn reset_table_ids() {
    TABLE_SEQ.with(|c| c.set(0));
}

thread_local! {
    static TABLE_SEQ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A fresh table id, unique within one [`generate`] call: `tbl-<n>`, reset at
/// its top. [`markdown`]'s table rewrite uses `<page id>-tbl<n>` and the
/// generated settings table `settings` (those pages are built once, lazily,
/// ahead of any particular `generate` call) — the prefixes can never collide,
/// so the ids stay unique across the whole single-file site without the
/// builders sharing state.
fn next_table_id() -> String {
    TABLE_SEQ.with(|c| {
        let n = c.get();
        c.set(n + 1);
        format!("tbl-{n}")
    })
}
