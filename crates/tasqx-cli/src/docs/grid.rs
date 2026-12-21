//! Tables. On a phone a row becomes a block: the first cell its heading, the
//! last its text, and a cell between them carries its column's name. With four
//! columns or more the last is one of many, and carries its name too.

use crate::html::esc;

#[cfg(test)]
mod tests;

/// A table. Headers are escaped; cells are **trusted markup**, so they can
/// carry `<code>` and links.
pub(super) fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let head: String = headers
        .iter()
        .map(|h| format!("<th>{}</th>", esc(h)))
        .collect();
    let body: String = rows.iter().map(|row| table_row(headers, row)).collect();
    format!("{OPEN}<thead><tr>{head}</tr></thead><tbody>{body}{CLOSE}")
}

pub(super) const OPEN: &str = "<table class=\"grid\">";
pub(super) const CLOSE: &str = "</tbody></table>";

fn table_row(headers: &[&str], cells: &[String]) -> String {
    let cells: String = cells
        .iter()
        .enumerate()
        .map(|(i, cell)| format!("{}{cell}</td>", cell_open(headers, i)))
        .collect();
    format!("<tr>{cells}</tr>")
}

/// The opening tag of cell `i` of a row under `headers`.
pub(super) fn cell_open<S: AsRef<str>>(headers: &[S], i: usize) -> String {
    let is_text = i + 1 >= headers.len() && headers.len() < 4;
    if i == 0 || is_text {
        return "<td>".to_string();
    }
    format!("<td data-label=\"{}\">", esc(headers[i].as_ref()))
}
