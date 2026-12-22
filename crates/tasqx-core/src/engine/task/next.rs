//! `task.next`: the task to pick up, and the work to resume.

use super::holder::{claim_holder, clock_named};
use super::list::MAX_TASK_LIST_LIMIT;
use super::note_text::{cut_chars, one_line, opening_summary};
use super::stalled::StalledTasks;
use super::*;
use std::collections::HashSet;

/// A task's oldest live note (`Engine::opening_paragraph`).
pub(super) const OPENING_PARAGRAPH_SQL: &str = "SELECT a.body FROM annotations a \
     JOIN tasks t ON t.id = a.task_id \
     WHERE t.short_id = ?1 AND a.removed IS NULL ORDER BY a.id ASC LIMIT 1";

/// `task.next`'s resume rows: every task still in play with its newest LIVE
/// note (#30: a removed note keeps its row with an empty body, D113). Done,
/// cancelled and triage tasks are not resumed; the set comes from `Status`
/// (D145) so a new status cannot be forgotten here.
pub(super) fn resume_rows_sql() -> String {
    format!(
        "SELECT t.id, t.short_id, t.title, t.status, t.active_since, a.body, a.created \
         FROM tasks t \
         LEFT JOIN annotations a ON a.id = \
             (SELECT MAX(a2.id) FROM annotations a2 \
              WHERE a2.task_id = t.id AND a2.removed IS NULL) \
         WHERE t.status NOT IN ({}) \
         ORDER BY a.id DESC",
        Status::sql_in_list(|s| s.is_terminal() || s == Status::Triage)
    )
}

/// How much of a task's newest note `task.next`'s resume rows carry (D213).
const RESUME_NOTE_CHARS: usize = 200;

/// How many recently annotated open tasks `task.next`'s resume names (D213).
const RESUME_RECENT: usize = 5;

impl Engine {
    /// `task.next` — D213. `tasqx next` as a method: the single most urgent
    /// unblocked task, plus (`resume: true`) where work was left off.
    /// Params: `project?`, `filter?`, `resume?`.
    ///
    /// The pick is `task.list` itself — `@working`, the caller's scope ANDed
    /// on (the CLI's rule, so the two cannot disagree), `-urgency`, one row —
    /// not a second ranking. `summary` is the first paragraph of the task's
    /// OLDEST note, the paragraph the card's Description row shows.
    ///
    /// `resume` adds `active` (every active task in scope with the actor that
    /// holds its clock, D140) and `recent` (the five open tasks whose newest
    /// note is the freshest, each with the first 200
    /// characters of that note and when it was written), so one call answers
    /// "what now" and "where was I".
    ///
    /// `stalled` is there only when an active task in scope has had no progress
    /// for longer than the setting (D359).
    pub fn task_next(&self, p: &Value) -> Result<Value, ApiError> {
        let mut scope: Vec<String> = Vec::new();
        if let Some(project) = opt_str_nonempty(p, "project")? {
            scope.push(format!("project:{}", crate::filter::quote(&project)));
        }
        if let Some(f) = opt_str(p, "filter")?.filter(|f| !f.trim().is_empty()) {
            scope.push(format!("({f})"));
        }
        let scope = scope.join(" and ");
        let working = if scope.is_empty() {
            "@working".to_string()
        } else {
            format!("@working and ({scope})")
        };
        let caller = claim_holder(p)?;
        // D359: looked up once, for the pick, the resume rows and the reminder.
        let stalled = self.stalled_tasks(crate::clock::now())?;
        let pick = json!({
            "filter": working, "sort": ["-urgency"], "limit": 1,
            // D236: `next` chooses work for its caller, so another holder's
            // claim is always left out; no actor is the shell, `user`.
            "actor": caller,
        });
        let listed = self.task_list_knowing(&pick, Some(&stalled))?;
        let task = listed["tasks"].get(0).cloned().unwrap_or(Value::Null);
        let summary = match task["short_id"].as_i64() {
            Some(sid) => self.opening_paragraph(sid)?,
            None => None,
        };
        let mut out = json!({
            "task": task,
            "summary": summary,
            "store_empty": listed["store_empty"],
            "total": listed["total"],
        });
        if opt_bool(p, "resume")?.unwrap_or(false) {
            let (active, recent) = self.resume_rows(&scope, &stalled)?;
            out["active"] = json!(active);
            out["recent"] = json!(recent);
        }
        if let Some(stalled) = self.stalled_for_next(&scope, &caller, &stalled)? {
            out["stalled"] = stalled;
        }
        Ok(out)
    }

    /// The first paragraph of a task's oldest note, whitespace collapsed and
    /// cut at [`NEXT_SUMMARY_CHARS`]; `None` when it has no notes.
    fn opening_paragraph(&self, short_id: i64) -> Result<Option<String>, ApiError> {
        let body: Option<String> = self
            .conn
            .query_row(OPENING_PARAGRAPH_SQL, params![short_id], |r| r.get(0))
            .optional()?;
        Ok(body.as_deref().map(opening_summary))
    }

    /// The short ids of the tasks in `scope`, or `None` for the whole store.
    fn ids_in_scope(
        &self,
        scope: &str,
        stalled: &StalledTasks,
    ) -> Result<Option<HashSet<i64>>, ApiError> {
        // ponytail: scope is resolved through task.list, so it sees at most
        // MAX_TASK_LIST_LIMIT tasks; a SQL-side filter if a store outgrows it.
        if scope.is_empty() {
            return Ok(None);
        }
        let all = json!({
            "filter": scope, "fields": ["short_id"], "limit": MAX_TASK_LIST_LIMIT,
        });
        let listed = self.task_list_knowing(&all, Some(stalled))?;
        let rows = listed["tasks"].as_array().into_iter().flatten();
        Ok(Some(rows.filter_map(|t| t["short_id"].as_i64()).collect()))
    }

    /// `task.next`'s resume half: active tasks, then the open ones with the
    /// freshest newest note, both limited to the caller's scope.
    fn resume_rows(
        &self,
        scope: &str,
        stalled: &StalledTasks,
    ) -> Result<(Vec<Value>, Vec<Value>), ApiError> {
        let in_scope = self.ids_in_scope(scope, stalled)?;
        let mut stmt = self.conn.prepare(&resume_rows_sql())?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        let (mut active, mut recent) = (Vec::new(), Vec::new());
        for row in rows {
            let (id, short_id, title, status, since, body, created) = row?;
            if in_scope.as_ref().is_some_and(|s| !s.contains(&short_id)) {
                continue;
            }
            let note = match (body, created) {
                (Some(b), Some(c)) => json!({
                    "body": cut_chars(&one_line(&b), RESUME_NOTE_CHARS),
                    "created": c,
                }),
                _ => Value::Null,
            };
            let mut item =
                json!({ "short_id": short_id, "title": title, "status": status, "note": note });
            if status == "active" {
                item["active_since"] = json!(since);
                item["held_by"] = json!(clock_named(&self.conn, &id)?);
                active.push(item);
            } else if !item["note"].is_null() && recent.len() < RESUME_RECENT {
                recent.push(item);
            }
        }
        Ok((active, recent))
    }
}
