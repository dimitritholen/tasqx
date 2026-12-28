//! What a command's page needs that neither `cmddoc` nor clap can say, each
//! built from a table this crate owns.
//!
//! Generated, never prose: a sentence that reads no table belongs in the
//! command's `cmddoc` notes, which `-h`, the manual and the page all show.

use tasqx_core::engine::{SORT_KEYS, TASK_FIELDS};

use crate::docs::grid::table;
use crate::docs::parts::p;
use crate::docs::term::snippet;
use crate::docs::verbs::DOCUMENTED_CLEAR_FIELDS;
use crate::html::esc;
use crate::tui::{dashboard, pick};

/// More about a command's options.
pub(super) fn options(verb: &str) -> String {
    match verb {
        "modify" => p(&format!(
            "<code>--clear</code> can be repeated, and takes {}.",
            names(&DOCUMENTED_CLEAR_FIELDS)
        )),
        "list" => list(),
        "dashboard" => dashboard_keys(),
        "pick" => pick_keys(),
        _ => String::new(),
    }
}

/// `a`, `b`, `c` as code spans.
fn names<S: std::fmt::Display>(list: &[S]) -> String {
    let list: Vec<String> = list.iter().map(|k| format!("<code>{k}</code>")).collect();
    list.join(", ")
}

/// Both lists are the engine's own: a stale one here would send a reader to a
/// key the engine refuses.
fn list() -> String {
    let sort = p(&format!(
        "<code>--sort</code> takes {}. Put <code>-</code> in front of one to turn the order \
         around. <code>title</code> and <code>project</code> ignore case and accents; \
         <code>status</code> follows the life of a task, from triage to cancelled.",
        names(&SORT_KEYS)
    ));
    let fields = p(&format!(
        "<code>--fields</code> takes {}. The table has these columns, in the order you name \
         them. An unknown name is refused, so a typo does not leave \
         an empty column.",
        names(&TASK_FIELDS)
    ));
    format!("{sort}{fields}")
}

/// The screen and its `--json` document carry different panels, so the sentence
/// reads both tables.
fn dashboard_keys() -> String {
    let payload = dashboard::json::PAYLOAD_PANELS;
    let count = dashboard::model::PANEL_NAMES.len();
    let json = p(&format!(
        "The screen has {count} panels. <code>--json</code> carries the data of {} of them \
         ({}), next to a <code>status</code> header and a <code>panels</code> list of what \
         was asked for. The others are drawn from the screen's own state and have no data \
         there.",
        payload.len(),
        names(&payload),
    ));
    let rows = dashboard::KEYS.iter().map(|k| (k.keys, k.help));
    format!("{json}{}", key_table(rows))
}

fn pick_keys() -> String {
    let modes = [
        ("In the list:", pick::LIST_KEYS),
        ("In the list, with a search kept:", pick::LIST_FILTERED_KEYS),
        ("In the search:", pick::SEARCH_KEYS),
        ("Reading a task:", pick::DETAIL_KEYS),
    ];
    modes
        .iter()
        .map(|(mode, keys)| {
            let rows = keys.iter().map(|k| (k.keys, k.help));
            format!("{}{}", p(mode), key_table(rows))
        })
        .collect()
}

/// Keys and what they do, from the table the screen's own help is drawn from.
fn key_table<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let rows: Vec<Vec<String>> = rows
        .map(|(keys, help)| vec![format!("<code>{}</code>", esc(keys)), esc(help)])
        .collect();
    table(&["Key", "What it does"], &rows)
}

/// Output a capture cannot make: a second `archive` exits 5, and the capture
/// refuses a row that fails.
/// `the_archive_pages_refusal_is_the_one_the_engine_actually_gives` holds the
/// text to what `project.archive` answers.
pub(super) fn output(verb: &str) -> String {
    if verb != "archive" {
        return String::new();
    }
    snippet(
        "tasqx archive home",
        "error [conflict]: project is already archived: home (`tasqx projects --all` \
         lists it; archiving it again would change nothing)",
    )
}
