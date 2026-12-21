//! From the dashboard to `pick` with `p`, and back (task #69).

use std::time::Duration;

use ratatui::crossterm::event::KeyCode::{Enter, Tab};
use serde_json::json;

use super::dashboard_session;
use crate::backend::Backend;
use crate::tui;
use crate::tui::dashboard_screen::data::marked_data;
use crate::tui::dashboard_screen::options::dashboard_panels;
use crate::tui::testing::harbor::{call, events, harbor, plain, row_with};
use crate::tui::testing::{Recording, Script};

/// One dashboard session on a terminal of its own.
struct Visit {
    be: Backend,
    app: tui::dashboard::App,
    term: ratatui::Terminal<Recording>,
}

impl Visit {
    fn new(be: Backend) -> Self {
        Visit::of(be, dashboard_panels())
    }

    /// A dashboard that shows only `panels`, as `dashboard.panels` sets it.
    fn of(mut be: Backend, panels: Vec<tui::dashboard::model::PanelId>) -> Self {
        let (data, _) = marked_data(&mut be, 7).unwrap();
        Visit {
            be,
            app: tui::dashboard::App::new(data, panels, 7, false),
            term: ratatui::Terminal::new(Recording::new(80, 24)).unwrap(),
        }
    }

    /// Run `keys` until the script ends, and give the rows on the screen then,
    /// on whichever screen the last key left the reader.
    fn press(&mut self, mut keys: Script) -> Vec<String> {
        let (ctx, mark) = (plain(), marked_data(&mut self.be, 7).unwrap().1);
        self.term.clear().unwrap();
        let (term, be, app) = (&mut self.term, &mut self.be, &mut self.app);
        let end = dashboard_session(term, &mut keys, be, &ctx, app, mark, &mut None);
        assert!(end.is_err(), "the session ended: {end:?}");
        assert_eq!(keys.remaining(), 0);
        self.term.backend().rows()
    }

    fn keys(&mut self, keys: &str) -> Vec<String> {
        self.press(keys.chars().fold(Script::new(), Script::ch))
    }

    fn status(&mut self, n: i64) -> String {
        let task = call(&mut self.be, "task.get", json!({ "ref": n }));
        task["status"].as_str().unwrap().to_string()
    }
}

/// `p` keeps the task under the cursor, in `pick`'s own order, and `s` there
/// starts that task and no other.
#[test]
fn p_keeps_the_selected_task_and_s_starts_it() {
    let mut at = Visit::new(harbor());
    let was = events(&mut at.be);
    let rows = at.keys("jjp");
    let text = rows.join("\n");
    assert!(rows[0].starts_with(" pick   @working   14 tasks"), "{text}");
    assert!(rows[row_with(&rows, " > #")].contains("#3 "), "{text}");
    assert_eq!(events(&mut at.be), was, "opening pick wrote to the store");

    at.keys("jjps");
    let active: Vec<i64> = (1..=14).filter(|&n| at.status(n) == "active").collect();
    assert_eq!(active, [5], "two rows below #3");
}

/// A task that is blocked is not in `pick`'s scope: another row is selected, it
/// is said which task is missing, and nothing starts.
#[test]
fn a_task_out_of_scope_leaves_a_valid_selection_and_a_word_about_it() {
    let mut be = harbor();
    call(
        &mut be,
        "dependency.add",
        json!({ "ref": 3, "depends_on": 1 }),
    );
    let mut at = Visit::new(be);
    let was = events(&mut at.be);
    let shown = at.keys("");
    let down = row_with(&shown, "#3 ") - row_with(&shown, "|> #");
    let rows = at.keys(&format!("{}p", "j".repeat(down - 1)));
    let text = rows.join("\n");
    assert!(rows[row_with(&rows, " > #")].contains("#1 "), "{text}");
    assert!(rows[23].contains("#3 is not in this list"), "{text}");
    assert_eq!(events(&mut at.be), was);
    // The keys are back with the next one pressed.
    let rows = at.keys("");
    assert!(rows[0].starts_with("+tasqx"), "{}", rows.join("\n"));
}

/// An empty scope is an empty result with its scope and its count, on which
/// only the way out and the help do anything.
#[test]
fn an_empty_scope_is_an_empty_list_and_starts_nothing() {
    let mut be = harbor();
    call(&mut be, "project.create", json!({ "name": "attic" }));
    let mut at = Visit::new(be);
    let was = events(&mut at.be);
    let projects = at.press(Script::new().key(Duration::ZERO, Tab));
    let below = row_with(&projects, "attic") - row_with(&projects, "harbor");
    let to_attic = "j".repeat(below);
    let rows = at.keys(&format!("{to_attic}ps"));
    let text = rows.join("\n");
    assert!(
        rows[0].starts_with(" pick   project:\"attic\"   0 tasks"),
        "{text}"
    );
    assert!(text.contains("Nothing to pick"), "{text}");
    assert_eq!(rows[23].trim(), "? keys   q leave", "{text}");
    assert_eq!(events(&mut at.be), was);
}

/// Leaving `pick` without a start brings back the dashboard as it was: the
/// row, the order and the panel.
#[test]
fn cancelling_pick_brings_the_dashboard_back_as_it_was() {
    let mut at = Visit::new(harbor());
    // By last change the harbor list runs from #14 up.
    let before = at.keys("ssjj");
    let text = before.join("\n");
    assert!(text.contains("by touched"), "{text}");
    let after = at.keys("pjjjq");
    let marked = |rows: &[String]| rows[row_with(rows, "|> #")].clone();
    assert_eq!(marked(&after), marked(&before), "{}", after.join("\n"));
    assert_eq!(after[1], before[1]);
    assert_eq!(after[2..22], before[2..22]);
}

/// A start comes back to the queue, read again, with the cursor on the task
/// that runs, also when `p` was pressed on PROJECTS.
#[test]
fn a_start_comes_back_to_the_queue_with_the_running_task_selected() {
    for first in ["jj", "2"] {
        let mut at = Visit::new(harbor());
        let rows = at.keys(&format!("{first}pgjjjs"));
        let text = rows.join("\n");
        assert_eq!(at.status(4), "active", "{text}");
        assert!(rows[0].contains("1 active"), "{text}");
        let row = &rows[row_with(&rows, "|> #")];
        assert!(row.contains("#4 ") && row.contains("* "), "{text}");
        assert!(rows[1].contains(">TASKS"), "{text}");
    }
}

/// A refresh keeps the order the reader chose, and the task they are on.
#[test]
fn a_refresh_keeps_the_order_and_the_selected_task() {
    let mut at = Visit::new(harbor());
    let before = at.keys("ss");
    let row = |rows: &[String]| rows[row_with(rows, "|> #")].clone();
    call(&mut at.be, "task.add", json!({ "title": "coil the ropes" }));
    let after = at.keys("r");
    let text = after.join("\n");
    assert!(after[1].contains("by touched"), "{text}");
    assert!(
        row_with(&after, "coil the ropes") < row_with(&after, "|> #"),
        "{text}"
    );
    assert_eq!(row(&after), row(&before), "{text}");
}

/// A cursor move sends the rows that changed and not the screen, with a task
/// open and without: nothing flickers.
#[test]
fn a_cursor_move_does_not_draw_the_screen_again() {
    let mut at = Visit::new(harbor());
    at.press(
        Script::new()
            .ch('j')
            .ch('j')
            .ch('k')
            .key(Duration::ZERO, Enter),
    );
    let sent = at.term.backend().drawn().to_vec();
    let (whole, moves) = (80 * 24, &sent[sent.len() - 4..]);
    assert!(moves.iter().all(|n| *n < whole / 2), "{sent:?}");
    let cleared = String::from_utf8_lossy(&at.term.backend().bytes()).into_owned();
    assert_eq!(
        cleared.matches("\x1b[2J").count(),
        1,
        "the screen was cleared"
    );
}

/// Review of #69: `p` on PROJECTS carries the task selected in the list,
/// and `pick` opens on it when the project holds it.
#[test]
fn p_on_projects_keeps_the_task_selected_in_the_list() {
    let mut at = Visit::new(harbor());
    let rows = at.keys("jjj2p");
    let text = rows.join("\n");
    assert!(rows[0].contains("project:"), "{text}");
    assert!(rows[row_with(&rows, " > #")].contains("#4 "), "{text}");
    let mut at = Visit::new(harbor());
    at.keys("jjj2ps");
    assert_eq!(at.status(4), "active", "{text}");
}

/// Review of #69: from PROJECTS the project was the choice, so a list task
/// that is not in its scope is not reported missing, `(none)` included.
#[test]
fn p_on_projects_does_not_report_the_list_task_missing() {
    let mut be = harbor();
    // Out of every project; the store's default project is harbor.
    for title in ["coil the ropes", "tar the deck"] {
        let added = call(
            &mut be,
            "task.add",
            json!({ "title": title, "estimate": "1h" }),
        );
        let unset = json!({ "ref": added["short_id"], "set": { "project": null } });
        call(&mut be, "task.modify", unset);
    }
    call(
        &mut be,
        "dependency.add",
        json!({ "ref": 16, "depends_on": 1 }),
    );
    let mut at = Visit::new(be);
    let shown = at.keys("");
    let down = row_with(&shown, "#16 ") - row_with(&shown, "|> #");
    at.keys(&"j".repeat(down));
    let projects = at.press(Script::new().key(Duration::ZERO, Tab));
    let none = row_with(&projects, "(none)") - row_with(&projects, "harbor");
    let rows = at.keys(&format!("{}p", "j".repeat(none)));
    let text = rows.join("\n");
    assert!(rows[0].starts_with(" pick"), "{text}");
    assert!(!rows[23].contains("is not in this list"), "{text}");
}

/// Review of #69: with TASKS left out by `dashboard.panels`, a start from
/// PROJECTS keeps the focus there and says which task runs.
#[test]
fn a_start_keeps_the_focus_where_the_list_is_not_shown() {
    use tui::dashboard::model::PanelId;
    let mut at = Visit::of(harbor(), vec![PanelId::Projects]);
    let rows = at.keys("ps");
    let text = rows.join("\n");
    assert_eq!(at.status(1), "active", "{text}");
    assert!(!text.contains("TASKS"), "{text}");
    assert!(rows[23].contains("#1 is running"), "{text}");
    assert!(rows[1].contains(">PROJECTS"), "{text}");
}
