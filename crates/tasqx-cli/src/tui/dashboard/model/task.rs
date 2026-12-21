//! A task row as the dashboard reads it.

use jiff::Timestamp;
use serde_json::Value;

use crate::render;

/// A task's lifecycle status.
///
/// `Other` is not defensive padding: the engine passes an unrecognised stored
/// status through verbatim beside a `status_unrecognized` flag rather than
/// refusing to list the row, so a closed enum here would panic or silently drop
/// a task the store is showing everyone else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Backlog,
    Pending,
    Active,
    Done,
    Cancelled,
    Other(String),
}

impl Status {
    pub(super) fn parse(s: &str) -> Self {
        match s {
            "backlog" => Status::Backlog,
            "pending" => Status::Pending,
            "active" => Status::Active,
            "done" => Status::Done,
            "cancelled" => Status::Cancelled,
            other => Status::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Status::Backlog => "backlog",
            Status::Pending => "pending",
            Status::Active => "active",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
            Status::Other(s) => s,
        }
    }

    /// Whether this status counts as still-open work.
    ///
    /// Delegates to `render::status_is_open` rather than re-deriving the rule:
    /// one answer, and an unknown status counts as open there too.
    pub fn is_open(&self) -> bool {
        render::status_is_open(self.as_str())
    }
}

/// Priority, as the store spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prio {
    H,
    M,
    L,
}

impl Prio {
    pub(super) fn parse(s: &str) -> Option<Self> {
        match s {
            "H" => Some(Prio::H),
            "M" => Some(Prio::M),
            "L" => Some(Prio::L),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Prio::H => "H",
            Prio::M => "M",
            Prio::L => "L",
        }
    }
}

/// One task, projected from the shared snapshot.
///
/// There is exactly one row type; every list panel holds `Vec<Task>` and differs
/// only in how it selects and orders. The display strings are private with no
/// public constructor, which is `pick::Row`'s rule and its reason: a public
/// struct literal would let a caller build a row whose title still carries the
/// control bytes an imported or agent-authored task can contain. Eight panels
/// multiply that hole by eight.
#[derive(Clone, Debug)]
pub struct Task {
    pub short_id: i64,
    /// The UUID — the only key that joins to `event.entity_id`.
    pub id: String,
    title: String,
    project: Option<String>,
    pub priority: Option<Prio>,
    pub urgency: f64,
    pub status: Status,
    pub blocked: bool,
    pub due: Option<Timestamp>,
    pub completed: Option<Timestamp>,
    pub modified: Timestamp,
    /// When the task was created — where the burndown gets existence from, so a
    /// window that clipped the `add` event off costs nothing.
    pub created: Timestamp,
    /// `Some` exactly when the timer is running.
    pub active_since: Option<Timestamp>,
    pub estimate_secs: Option<i64>,
    pub tracked_secs: i64,
    /// What the TASKS row draws (D312): the due words, the state the right
    /// edge carries and the running clock, read at the snapshot's `now` so a
    /// renderer never reads the clock itself and disagrees with the row above
    /// it across a redraw. The clock is THIS run's, from `active_since`; the
    /// tracked total above is a different number (D166).
    ///
    /// Its tags are sanitised there like every other display string, and
    /// spelled `+tag` at draw time — the one spelling `list`'s filter grammar
    /// accepts (#228.16), so a tag read off this screen can be pasted into a
    /// query.
    pub row: crate::tui::task_row::Facts,
}

impl Task {
    /// Sanitised title. The only way to read it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sanitised project name, `None` for the project-less bucket.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Open and past its deadline at `now`, by core's one definition of overdue
    /// (D131, `tasqx_core::filter::overdue_at`).
    /// A proposal waiting in triage (D238).
    pub fn is_triage(&self) -> bool {
        self.status.as_str() == tasqx_core::types::Status::Triage.as_str()
    }

    /// A proposal in triage is never overdue: nobody has agreed to its date
    /// yet (D238).
    pub fn is_overdue(&self, now: Timestamp) -> bool {
        self.status.is_open()
            && !self.is_triage()
            && self
                .due
                .is_some_and(|d| tasqx_core::filter::overdue_at(d, now))
    }

    pub(super) fn from_json(v: &Value, now: Timestamp) -> Option<Self> {
        let id = v.get("id")?.as_str()?.to_string();
        let modified = v.get("modified").and_then(Value::as_str)?.parse().ok()?;
        Some(Task {
            short_id: v.get("short_id").and_then(Value::as_i64).unwrap_or(0),
            id,
            // Every display string goes through the shared sanitiser at
            // construction (D19), not at draw time — a ratatui cell is written
            // to the terminal verbatim.
            title: render::san(v.get("title").and_then(Value::as_str).unwrap_or("")),
            project: v.get("project").and_then(Value::as_str).map(render::san),
            priority: v
                .get("priority")
                .and_then(Value::as_str)
                .and_then(Prio::parse),
            urgency: v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0),
            status: Status::parse(v.get("status").and_then(Value::as_str).unwrap_or("")),
            row: crate::tui::task_row::Facts::from_json(v, now),
            blocked: v.get("blocked").and_then(Value::as_bool).unwrap_or(false),
            due: v
                .get("due")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            completed: v
                .get("completed")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            modified,
            created: v
                .get("created")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap_or(modified),
            active_since: v
                .get("active_since")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            // The one checked duration reader (D17/D14). A hand-rolled parse
            // here would be the fourth copy, and the third one was a bug.
            estimate_secs: v
                .get("estimate")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs),
            tracked_secs: v
                .get("tracked")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs)
                .unwrap_or(0),
        })
    }
}
