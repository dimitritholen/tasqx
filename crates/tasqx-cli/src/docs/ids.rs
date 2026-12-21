//! The ids of pages, headings and tables that moved: every link ever shared
//! still lands on the words it named.

use std::collections::BTreeMap;

use super::grid;

#[cfg(test)]
mod tests;

/// Every id the guide had before it became a site. An id is **frozen** once it
/// has shipped; the head of the file says how the list was made.
const FROZEN: &str = include_str!("ids/frozen.txt");

/// `old id <tab> id that carries the text now`, one per line. When text moves to
/// another page its old id moves with it as a row here, and never leaves.
const MOVED: &str = include_str!("ids/moved.tsv");

/// The same for a table, by its old name: `old table <tab> id <space> n`, the
/// table after that id, counted from 0. Without `n` the table is gone and the
/// id is where its text went.
///
/// Every header cell had an id, `<table>-h<column>`. Tables named after their
/// page need no row: `<page>-tbl2` is the third table of that page.
const TABLES: &str = include_str!("ids/tables.tsv");

/// Put every old id back in the document, as an empty anchor at the start of
/// the text it named.
///
/// # Panics
/// When a row names an id the document does not have: the link it stands for
/// would lead nowhere.
pub(super) fn add_moved(doc: &str) -> String {
    let mut anchors: BTreeMap<usize, String> = BTreeMap::new();
    let mut add = |at: usize, old: &str| {
        let here = anchors.entry(at).or_default();
        here.push_str(&format!("<span id=\"{old}\"></span>"));
    };
    for (old, new) in rows(MOVED) {
        add(place(doc, new, None), old);
    }
    let homes: BTreeMap<&str, &str> = rows(TABLES).collect();
    for (table, header) in table_headers() {
        let home = homes
            .get(table)
            .map_or_else(|| by_name(table), |h| (*h).into());
        let (id, nth) = match home.split_once(' ') {
            Some((id, n)) => (id, Some(n.parse().expect("tables.tsv counts tables"))),
            None => (home.as_str(), None),
        };
        add(place(doc, id, nth), header);
    }
    let mut out = String::with_capacity(doc.len() + FROZEN.len());
    let mut done = 0;
    for (at, spans) in anchors {
        out.push_str(&doc[done..at]);
        out.push_str(&spans);
        done = at;
    }
    out + &doc[done..]
}

fn rows(tsv: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    tsv.lines()
        .map(|line| line.split_once('\t').expect("a row has two columns"))
}

/// Each old id of a table's header cell, with the name of its table.
fn table_headers() -> impl Iterator<Item = (&'static str, &'static str)> {
    FROZEN.lines().filter_map(|id| {
        let (table, column) = id.rsplit_once("-h")?;
        let is_cell = column.parse::<usize>().is_ok();
        let is_table = table == "settings" || table.starts_with("tbl-") || table.contains("-tbl");
        (is_cell && is_table && !id.starts_with('#')).then_some((table, id))
    })
}

/// `filters-tbl2` as a row of `tables.tsv`: `filters 2`.
fn by_name(table: &str) -> String {
    table.replacen("-tbl", " ", 1)
}

/// Where the anchor for an old id goes: before the `nth` table under the element
/// with this id, or inside that element when there is no such table.
fn place(doc: &str, id: &str, nth: Option<usize>) -> usize {
    let at = doc
        .find(&format!(" id=\"{id}\""))
        .unwrap_or_else(|| panic!("an old id leads to `{id}`, and there is no such id"));
    let inside = at + doc[at..].find('>').expect("a tag is closed") + 1;
    let Some(nth) = nth else { return inside };
    let rest = &doc[inside..];
    let ends: &[&str] = match doc[..at].ends_with("<section class=\"page\"") {
        true => &["</section>"],
        false => &["</section>", "<h2", "<h3"],
    };
    let end = ends.iter().filter_map(|e| rest.find(e)).min();
    let under = &rest[..end.expect("a page is closed")];
    let table = under.match_indices(grid::OPEN).nth(nth);
    table.map_or(inside, |(i, _)| inside + i)
}
