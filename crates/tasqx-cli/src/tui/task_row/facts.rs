//! What a row says about its task: its number, its state, its edge.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::markdown::dur_compact;

use super::text::cells;
use crate::render;

/// The one fact the right edge carries, most urgent first: a running clock
/// outranks a blocker (the reader is working on it now), a blocker outranks a
/// deadline (nothing can be done about the date until it clears), and an
/// overdue deadline says so in words, because a past date in a grey column is
/// the one the eye skips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Nothing,
    Due(String),
    Overdue,
    Blocked,
    /// Seconds this run has been going: the active session, never the
    /// stored tracked total (D312).
    Running(i64),
}

impl Edge {
    /// The words, in the glyph the terminal can draw. The running mark is
    /// the rail's (`▶`, `*` without Unicode, terminal-style.md §4); `!` and
    /// the words keep overdue and blocked apart from it in monochrome.
    pub(crate) fn text(&self, unicode: bool) -> String {
        match self {
            Edge::Nothing => String::new(),
            Edge::Due(d) => d.clone(),
            Edge::Overdue => "! overdue".to_string(),
            Edge::Blocked => "blocked".to_string(),
            Edge::Running(secs) => {
                format!("{} {}", if unicode { "▶" } else { "*" }, dur_compact(*secs))
            }
        }
    }

    pub(super) fn width(&self) -> usize {
        // The running glyph is one cell either way, so the width does not
        // depend on the terminal.
        cells(&self.text(false))
    }
}

/// What a task row shows, read once when the list is built rather than on
/// every frame: the screen's instant is fixed for the life of the list, so
/// the due words and the running clock are too.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    pub short_id: i64,
    pub(super) title: String,
    pub(super) priority: Option<String>,
    pub(super) urgency: f64,
    pub(super) estimate: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) project: Option<String>,
    /// `due_cell`'s words, for the context line of a task whose edge is
    /// taken by something more urgent than its date.
    pub(super) due: Option<String>,
    pub(super) blocked: bool,
    /// When this run started, in UTC, `11:48`.
    pub(super) since: Option<String>,
    /// When this run began, kept so a redraw can measure it again.
    started: Option<Timestamp>,
    pub(super) edge: Edge,
}

/// Whether the deadline of one `task.list` / `task.get` row has passed.
///
/// Core's one definition of overdue (D131), and a proposal in triage is never
/// late: nobody has agreed to its date (D238). The same rule
/// `dashboard::model::Task::is_overdue` applies.
pub(crate) fn late(v: &Value, now: Timestamp) -> bool {
    let status = v.get("status").and_then(Value::as_str).unwrap_or("");
    let due = v.get("due").and_then(Value::as_str);
    render::status_is_open(status)
        && status != tasqx_core::types::Status::Triage.as_str()
        && due
            .and_then(|d| d.parse::<Timestamp>().ok())
            .is_some_and(|d| tasqx_core::filter::overdue_at(d, now))
}

impl Facts {
    /// The facts of one `task.list` / `task.get` row at `now`. Every string
    /// goes through the shared sanitiser here, as `pick::Row` and the
    /// dashboard model do with theirs (D19).
    pub(crate) fn from_json(v: &Value, now: Timestamp) -> Self {
        let text = |key: &str| v.get(key).and_then(Value::as_str);
        let ts = |key: &str| text(key).and_then(|s| s.parse::<Timestamp>().ok());
        let due = ts("due");
        let overdue = late(v, now);
        let blocked = v.get("blocked").and_then(Value::as_bool).unwrap_or(false);
        let since = ts("active_since");
        let due_words = due.map(|d| render::due_cell(d, now));
        let edge = match (since, blocked, overdue, &due_words) {
            // The clock of THIS run: `now` less the moment it started. The
            // row's `tracked` already holds earlier runs and the open one
            // up to the read (D166), so it answers a different question —
            // and a task started for the first time at 11:48 has tracked
            // nothing before it, yet reads 12m at 12:00.
            (Some(s), ..) => Edge::Running(run_secs(s, now)),
            (None, true, ..) => Edge::Blocked,
            (None, false, true, _) => Edge::Overdue,
            (None, false, false, Some(d)) => Edge::Due(d.clone()),
            _ => Edge::Nothing,
        };
        Facts {
            short_id: v.get("short_id").and_then(Value::as_i64).unwrap_or(0),
            title: render::san(text("title").unwrap_or("")),
            priority: text("priority").map(render::san),
            urgency: v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0),
            estimate: text("estimate")
                .and_then(tasqx_core::datetime::duration_secs)
                .map(dur_compact),
            tags: v
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(render::san)
                        .collect()
                })
                .unwrap_or_default(),
            project: text("project").map(render::san),
            due: due_words,
            blocked,
            started: since,
            since: since.map(|s| {
                let t = s.to_zoned(jiff::tz::TimeZone::UTC).time();
                format!("{:02}:{:02}", t.hour(), t.minute())
            }),
            edge,
        }
    }

    /// The running clock measured again at `now`, from the run's persisted
    /// start: what a screen that redraws without re-reading the store calls
    /// once per frame, so the clock moves while the rows stay as they were
    /// read.
    pub(crate) fn retime(&mut self, now: Timestamp) {
        if let Some(s) = self.started {
            self.edge = Edge::Running(run_secs(s, now));
        }
    }

    #[cfg(test)]
    pub(crate) fn edge(&self) -> &Edge {
        &self.edge
    }
}

/// Seconds from `start` to `now`: none, rather than a negative span, when a
/// pinned or skewed clock reads earlier than the start.
fn run_secs(start: Timestamp, now: Timestamp) -> i64 {
    (now.as_second() - start.as_second()).max(0)
}
