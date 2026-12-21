//! Whether `s` would start the selected task, judged on the newest answer the
//! screen has for it: the text read when it opened is newer than the list,
//! and the read `s` makes before it writes is newer still.

use serde_json::Value;

use super::app::App;
use crate::render;

/// Why `task.start`, asked by `me`, would refuse `task`.
enum Refusal<'a> {
    /// Only a pending or running task starts.
    Status(&'a str),
    /// Another holder's live claim (D236).
    Claimed(&'a str),
}

fn refusal<'a>(task: &'a Value, me: &str) -> Option<Refusal<'a>> {
    let status = task.get("status").and_then(Value::as_str);
    let status = status.unwrap_or("pending");
    if !matches!(status, "pending" | "active") {
        return Some(Refusal::Status(status));
    }
    let by = task.get("claimed_by").and_then(Value::as_str)?;
    (by != me).then_some(Refusal::Claimed(by))
}

impl App {
    /// Why `s` would not start the selected task, or `None` when it would.
    pub(super) fn refusal(&self) -> Option<String> {
        let row = self.selected()?;
        self.said(self.fresh.get(&row.id).unwrap_or(&row.task))
    }

    /// The task as `s` read it just before the write: `true` when it can
    /// start. Otherwise the open text shows this answer and the strip says
    /// why nothing started.
    pub fn recheck(&mut self, id: &str, task: &Value) -> bool {
        let why = self.said(task);
        if self.detail.as_ref().is_some_and(|c| c.id == id) {
            self.set_detail(id, Ok(task.clone()));
        }
        self.fresh.insert(id.to_string(), task.clone());
        let starts = why.is_none();
        self.status = why;
        starts
    }

    /// The sentence for a refusal of `task`, by the number it has.
    fn said(&self, task: &Value) -> Option<String> {
        let n = task.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        let dash = if self.caps.unicode { "—" } else { "-" };
        Some(match refusal(task, &self.me)? {
            Refusal::Status(s) => format!(
                "#{n} is {} {dash} only a pending or running task can start",
                render::san(s)
            ),
            Refusal::Claimed(by) => format!("#{n} is claimed by {}", render::san(by)),
        })
    }
}
