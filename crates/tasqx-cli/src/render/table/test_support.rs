//! The chrome around a table, which the layout tests step over.

/// How many lines of chrome a `task_table` draws before its first row:
/// summary, blank, header.
///
/// A constant rather than a `skip(3)` written out at each call site. These
/// tests are about a COLUMN — how wide it is, whether it is drawn at all —
/// and every one of them that spelled its own row offset had to be edited
/// when the summary line moved in front of the header, none of them for a
/// reason to do with what they assert.
const CHROME: usize = 3;

/// The `ID … TAGS` label line of a rendered table.
pub(super) fn header_of(text: &str) -> &str {
    text.lines().nth(CHROME - 1).expect("header line")
}

/// The data rows of a rendered table. Not trailer-aware on purpose — the
/// health notes print flush against the last row, so a caller that cares
/// takes exactly as many rows as it put in.
pub(super) fn rows_of(text: &str) -> impl Iterator<Item = &str> {
    text.lines().skip(CHROME)
}

/// The gauge glyphs on the row carrying `title`, and nothing else.
pub(super) fn gauge_of(out: &str, title: &str) -> String {
    out.lines()
        .find(|l| l.contains(title))
        .unwrap_or_else(|| panic!("no row for {title:?} in {out}"))
        .chars()
        .filter(|c| matches!(c, '▁' | '▂' | '▃' | '▄'))
        .collect()
}
