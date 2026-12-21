//! The invented harbor queue both screens are driven over.

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::theme::{Caps, Ctx};

/// The words the long annotation ends on.
pub(crate) const LAST_WORDS: &str = "the board at the far end";

const TASKS: [(&str, &str); 14] = [
    ("Correct Sunday departures at East Pier", "H"),
    ("Recheck transfer times at North Quay", "H"),
    (
        "Keep the last ferry timetable available offline when the harbor connection drops",
        "H",
    ),
    ("Add a route key to the pocket map", "M"),
    ("Check ferry fares against the ticket office", "M"),
    ("Make departure boards easier to read from ten metres", "M"),
    ("Sort the lost property by pier", "L"),
    ("Write the winter mooring plan", "L"),
    ("Repaint the bollards on West Pier", "L"),
    ("Order paper for the ticket printers", "L"),
    ("Update the emergency phone list", "L"),
    ("Plan the October crew training", "L"),
    ("Archive the photographs of last season", "L"),
    ("Replace the clock in the waiting room", "L"),
];

/// A store of fourteen tasks. #3 is the ferry task with two annotations, #6
/// has one far longer than any screen, #14 is the last row.
pub(crate) fn harbor() -> Backend {
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    call(&mut be, "project.create", json!({ "name": "harbor" }));
    for (title, priority) in TASKS {
        call(
            &mut be,
            "task.add",
            json!({ "title": title, "priority": priority, "project": "harbor", "estimate": "2h" }),
        );
    }
    let long = format!(
        "{} {LAST_WORDS}",
        "The board must read from ten metres. ".repeat(30)
    );
    for (n, body) in [
        (3, "Cache the timetable per pier, not per route."),
        (3, "Test in airplane mode after the 16:40 sailing."),
        (6, long.as_str()),
        (14, "The spare clock is behind the ticket desk."),
    ] {
        call(&mut be, "annotation.add", json!({ "ref": n, "body": body }));
    }
    be
}

/// One call that must succeed.
pub(crate) fn call(be: &mut Backend, method: &str, params: Value) -> Value {
    be.call(method, &params)
        .unwrap_or_else(|e| panic!("{method} {params}: {}", e.message))
}

/// Every event the store holds: what a screen that only reads leaves alone.
pub(crate) fn events(be: &mut Backend) -> usize {
    let all = call(be, "event.list", json!({ "limit": 10_000 }));
    all["events"].as_array().map_or(0, Vec::len)
}

/// Slate on a terminal without colour or Unicode, so a row is plain text.
pub(crate) fn plain() -> Ctx {
    Ctx::new(crate::theme::load("slate", None), Caps::PLAIN)
}

/// The rows of a frame as text.
pub(crate) fn rows_of(buf: &ratatui::buffer::Buffer) -> Vec<String> {
    buf.content
        .chunks(usize::from(buf.area.width).max(1))
        .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
        .collect()
}

/// The first row that holds `words`.
pub(crate) fn row_with(rows: &[String], words: &str) -> usize {
    rows.iter()
        .position(|r| r.contains(words))
        .unwrap_or_else(|| panic!("{words:?} is not on screen:\n{}", rows.join("\n")))
}
