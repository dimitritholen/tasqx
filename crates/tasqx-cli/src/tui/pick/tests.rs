//! The task browser's tests (D55, D100, D124).
//!
//! Several of these were written against the chooser `pick` was before D124
//! and kept their intent through it: the cursor clamps, follows the task
//! through a refilter, never starts a task that is not highlighted, and the
//! screen marks the running task apart from the cursor. What moved is the key
//! that reaches each of those states — the query is behind `/` now, and `s`
//! starts where Enter did — so those tests press the new keys.

mod ascii;
mod card;
mod chooser;
mod header;
mod keys;
mod navigation;
mod rows;
mod search;
mod selected_task;

use jiff::Timestamp;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use serde_json::{json, Value};

use super::*;
use crate::theme::{self, Caps, ColorDepth, Ctx};

fn caps() -> Caps {
    Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

fn ascii() -> Caps {
    Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    }
}

fn now() -> Timestamp {
    "2026-09-10T12:00:00Z".parse().unwrap()
}

/// The UUID of the fixture's task `n`.
fn uid(n: i64) -> String {
    format!("019fd213-0000-7000-8000-{n:012}")
}

/// `s` (or the chooser's Enter) on the fixture's task `n`.
fn start(n: i64) -> Action {
    Action::Start {
        short_id: n,
        id: uid(n),
    }
}

fn task(id: i64, title: &str, project: &str, prio: &str, urgency: f64, tags: &[&str]) -> Value {
    let mut t = json!({
        "id": uid(id), "short_id": id, "title": title, "project": project,
        "urgency": urgency, "tags": tags, "status": "pending",
    });
    if prio != "-" {
        t["priority"] = json!(prio);
    }
    t
}

fn app_with(tasks: Vec<Value>, caps: Caps, theme: &str) -> App {
    let ctx = Ctx::new(theme::load(theme, None), caps);
    let mut a = App::new(
        tasks.into_iter().map(Row::new).collect(),
        &ctx,
        "@working",
        now(),
    );
    a.observe(100, 24);
    a
}

fn app_of(tasks: Vec<Value>) -> App {
    app_with(tasks, caps(), "nord")
}

/// Four tasks with deliberately overlapping words, so a query that narrows
/// has something to narrow away from.
fn app() -> App {
    app_of(vec![
        task(
            42,
            "Ship the v1 JSON API freeze",
            "work.tasqx",
            "H",
            11.8,
            &["release", "api"],
        ),
        task(43, "Publish API docs", "work.tasqx", "M", 6.0, &["docs"]),
        task(
            47,
            "Write API conformance tests",
            "work.tasqx",
            "M",
            9.4,
            &["api", "test"],
        ),
        task(55, "Draft README quickstart", "home", "L", 4.2, &["docs"]),
    ])
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.on_key(press(KeyCode::Char(c)));
    }
}

/// `/`, the query, and Enter: a search finished with its filter kept.
fn search(app: &mut App, text: &str) {
    app.on_key(press(KeyCode::Char('/')));
    typed(app, text);
}

fn ids(app: &App) -> Vec<i64> {
    app.matches()
        .iter()
        .map(|i| app.rows()[*i].short_id)
        .collect()
}

fn draw(app: &App, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(app, f)).unwrap();
    term.backend().buffer().clone()
}

fn line_at(buf: &Buffer, y: u16) -> String {
    (0..buf.area().width)
        .map(|x| buf[(x, y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn all_text(buf: &Buffer) -> String {
    (0..buf.area().height)
        .map(|y| line_at(buf, y))
        .collect::<Vec<_>>()
        .join("\n")
}

fn app_tasks() -> Vec<Value> {
    vec![
        task(
            42,
            "Ship the v1 JSON API freeze",
            "work.tasqx",
            "H",
            11.8,
            &[],
        ),
        task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]),
    ]
}

fn find(buf: &Buffer, needle: &str) -> (u16, u16) {
    let first = needle.chars().next().unwrap().to_string();
    for y in 0..buf.area().height {
        let line = line_at(buf, y);
        if let Some(pos) = line.find(needle) {
            let cells = line[..pos].chars().count() as u16;
            assert_eq!(buf[(cells, y)].symbol(), first);
            return (y, cells);
        }
    }
    panic!("{needle} not drawn");
}

const FERRY: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// The study's harbor queue at 12:00 UTC (pick's own `now()` is a different
/// day): the ferry task due today 17:00 with a two-hour estimate, and with
/// `running` its timer going since 11:48 after five hours of earlier runs.
fn harbor(running: bool, caps: Caps) -> App {
    let mut late = task(
        38,
        "Correct Sunday departures at East Pier",
        "harbor",
        "H",
        15.3,
        &[],
    );
    late["due"] = json!("2026-09-15T12:00:00Z");
    let mut ferry = task(42, FERRY, "harbor", "H", 13.5, &["mobile", "offline"]);
    ferry["due"] = json!("2026-09-16T17:00:00Z");
    ferry["estimate"] = json!("PT2H");
    if running {
        ferry["status"] = json!("active");
        ferry["active_since"] = json!("2026-09-16T11:48:00Z");
        ferry["tracked"] = json!("PT5H12M");
    }
    let rows = vec![
        late,
        task(51, "Recheck transfer times at North Quay", "harbor", "H", 14.4, &[]),
        ferry,
        task(37, "Add a route key to the pocket map", "harbor", "M", 12.6, &[]),
        task(
            53,
            "Check ferry fares against the ticket office, the kiosk, the harbor website and the night boat's own price list",
            "harbor",
            "M",
            9.9,
            &[],
        ),
    ];
    let ctx = Ctx::new(theme::load("slate", None), caps);
    App::new(
        rows.into_iter().map(Row::new).collect(),
        &ctx,
        "@working",
        "2026-09-16T12:00:00Z".parse().unwrap(),
    )
}

/// The `#id` of every task row drawn between the label and the key bar.
fn drawn_ids(buf: &Buffer) -> Vec<i64> {
    (3..buf.area().height.saturating_sub(2))
        .filter_map(|y| {
            let line = line_at(buf, y);
            let rest = line.trim_start().trim_start_matches("▸ ");
            let digits: String = rest
                .strip_prefix('#')?
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        })
        .collect()
}
