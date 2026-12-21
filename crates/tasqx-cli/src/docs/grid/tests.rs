use super::*;

/// A stacked row has no header above it: the first cell is its heading and the
/// last its text, so only a cell between them needs its column named.
#[test]
fn only_a_middle_cell_carries_its_columns_name() {
    let html = table(
        &["Code", "Exit <n>", "Means"],
        &[vec!["a".into(), "2".into(), "b".into()]],
    );
    assert!(html.contains("<th>Exit &lt;n&gt;</th>"), "{html}");
    assert!(
        html.contains("<tr><td>a</td><td data-label=\"Exit &lt;n&gt;\">2</td><td>b</td></tr>"),
        "{html}"
    );
}

#[test]
fn two_columns_need_no_names() {
    let html = table(&["A", "B"], &[vec!["1".into(), "2".into()]]);
    assert!(!html.contains("data-label"), "{html}");
}

/// On a phone only the name tells what the last of four cells is.
#[test]
fn the_last_cell_of_a_wide_table_carries_its_name() {
    assert_eq!(cell_open(&["A", "B", "C"], 2), "<td>");
    assert_eq!(cell_open(&["A", "B", "C", "D"], 3), "<td data-label=\"D\">");
}
