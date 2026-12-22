//! What a row says about its task: its number, its state, its edge.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::engine::task::SHELL_HOLDER;
use tasqx_core::markdown::{dur_compact, silent_short, silent_words};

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
    /// Running, and without progress for this long (D359): `3d`.
    Stalled(String),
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
            Edge::Stalled(silent) => {
                format!("{} stalled {silent}", render::stalled_glyph(unicode))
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
    pub(super) stalled: Option<Stalled>,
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

/// The tags of a row, sanitised.
fn tags_of(v: &Value) -> Vec<String> {
    let tags = v["tags"].as_array().map_or(&[][..], Vec::as_slice);
    let names = tags.iter().filter_map(Value::as_str);
    names.map(render::san).collect()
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
        let stalled = Stalled::from_json(v, now);
        let edge = match (since, blocked, overdue, &due_words) {
            (Some(s), ..) => clock_edge(s, stalled.as_ref(), now),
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
            tags: tags_of(v),
            project: text("project").map(render::san),
            due: due_words,
            blocked,
            started: since,
            stalled,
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
            self.edge = clock_edge(s, self.stalled.as_ref(), now);
        }
    }

    #[cfg(test)]
    pub(crate) fn edge(&self) -> &Edge {
        &self.edge
    }
}

/// A running task without progress, as its row was read.
#[derive(Clone, Debug)]
pub(super) struct Stalled {
    pub(super) short: String,
    pub(super) words: String,
    /// Who else holds a live claim on it.
    pub(super) holder: Option<String>,
}

impl Stalled {
    fn from_json(v: &Value, now: Timestamp) -> Option<Self> {
        let holder = v["claimed_by"].as_str().filter(|who| *who != SHELL_HOLDER);
        Some(Stalled {
            short: silent_short(v, now)?,
            words: silent_words(v, now)?,
            holder: holder.map(render::san),
        })
    }
}

/// The edge of a running task: the clock of THIS run, `now` less the moment it
/// started, unless nobody made progress on it. The row's `tracked` already
/// holds earlier runs and the open one up to the read (D166), so it answers a
/// different question — and a task started for the first time at 11:48 has
/// tracked nothing before it, yet reads 12m at 12:00.
fn clock_edge(start: Timestamp, stalled: Option<&Stalled>, now: Timestamp) -> Edge {
    match stalled {
        Some(s) => Edge::Stalled(s.short.clone()),
        None => Edge::Running(run_secs(start, now)),
    }
}

/// Seconds from `start` to `now`: none, rather than a negative span, when a
/// pinned or skewed clock reads earlier than the start.
fn run_secs(start: Timestamp, now: Timestamp) -> i64 {
    (now.as_second() - start.as_second()).max(0)
}
