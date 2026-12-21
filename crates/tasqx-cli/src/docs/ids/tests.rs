use std::collections::BTreeSet;

use super::*;
use crate::docs::tests::{doc, ids_of};

const DROPPED: &str = "# dropped: ";

/// The list is what the old guide had, so it cannot lose an id in silence.
#[test]
fn every_id_ever_shipped_is_inside_a_page() {
    let pages = doc().split_once("<main").expect("a main element").1;
    let live: BTreeSet<&str> = ids_of(pages).into_iter().collect();
    let (notes, ids): (Vec<&str>, Vec<&str>) = FROZEN.lines().partition(|l| l.starts_with('#'));
    let gone: Vec<&&str> = ids.iter().filter(|id| !live.contains(**id)).collect();
    assert!(gone.is_empty(), "links to these lead nowhere now: {gone:?}");

    let dropped: Vec<&str> = notes
        .iter()
        .filter_map(|n| n.strip_prefix(DROPPED))
        .collect();
    for row in &dropped {
        assert!(row.contains(": "), "no reason beside {row:?}");
    }
    let shipped = ids.len() + dropped.len();
    assert_eq!(shipped, 1574, "an id left the list without a reason");
}

/// What is right behind the anchor of an old id.
fn after(id: &str) -> &'static str {
    let anchor = format!("<span id=\"{id}\"></span>");
    let mut rest = doc().split_once(&anchor).expect("an anchor").1;
    while let Some(next) = rest.strip_prefix("<span id=\"") {
        rest = next.split_once("</span>").expect("a closed anchor").1;
    }
    rest
}

/// The old id of a column leads to its table: by the page in its name, by a row
/// for a table without one, and to the text when the table is gone.
#[test]
fn the_old_id_of_a_column_leads_to_its_table() {
    for (id, header) in [
        ("wiki-dates-reminders-and-recurrence-tbl0-h0", "Kind"),
        ("wiki-dates-reminders-and-recurrence-tbl4-h2", "Write"),
        ("tbl-6-h1", "Key"),
        ("tbl-10-h2", "Code"),
        ("settings-h3", "Setting"),
    ] {
        let table = format!("{}<thead><tr><th>{header}</th>", grid::OPEN);
        assert!(after(id).starts_with(&table), "#{id}: {:.120}", after(id));
    }
    let section = after("overview-tbl0-h0");
    assert!(section.contains("A task manager for you"), "{section:.120}");
}

#[test]
#[should_panic(expected = "there is no such id")]
fn a_moved_id_with_no_target_stops_the_build() {
    add_moved("<p id=\"x\">nothing here</p>");
}
