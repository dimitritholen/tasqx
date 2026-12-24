//! The search section, and the compact index it reads.

use std::collections::HashMap;

use jiff::civil::Date;
use serde_json::{json, Value};
use tasqx_core::datetime::local_day::deadline_date;
use tasqx_core::engine::turns_text;
use tasqx_core::markdown::dur_compact;

use crate::html::page::Page;
use crate::html::period::{day_of, days_between};
use crate::html::values::parse_ts;
use crate::html::words::long_date;
use crate::html::{ANNOTATIONS_PER_TASK, ANNOTATION_CHARS};

impl<'a> Page<'a> {
    /// The compact index the search and the overlay read: one array per task,
    /// as text inside a hidden element (the guard's one-script rule, and no
    /// title is ever parsed as markup or code). Days count from the store's
    /// start, `-1` being "none", and durations come spelled by `dur_compact`,
    /// `—` being "none".
    fn index(&self) -> String {
        let m = self.m;
        let projects: Vec<&str> = m.projects.iter().map(|(p, _)| *p).collect();
        let pidx: HashMap<&str, usize> =
            projects.iter().enumerate().map(|(i, p)| (*p, i)).collect();
        let d0 = m.store_start;
        let day = |d: Option<Date>| d.map_or(json!(-1), |d| json!(days_between(d0, d)));
        let shown = |i: usize| self.opts.all || !m.is(i, "cancelled");
        let today = day_of(m.now);
        let mut rows = Vec::new();
        let mut notes = serde_json::Map::new();
        for (i, t) in m.tasks.iter().enumerate() {
            if !shown(i) {
                continue;
            }
            let deps: Vec<i64> = t
                .deps
                .iter()
                .filter(|&&j| shown(j))
                .map(|&j| m.tasks[j].short)
                .collect();
            let blocks: Vec<i64> = t
                .blocks
                .iter()
                .filter(|&&j| shown(j))
                .map(|&j| m.tasks[j].short)
                .collect();
            let status = if t.blocked_now { "blocked" } else { t.status };
            let anns =
                t.v.get("annotations")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
            rows.push(json!([
                t.short,
                clean(t.title),
                pidx.get(t.project).copied().unwrap_or(0),
                status,
                t.priority,
                day(Some(day_of(t.created))),
                day(t.completed.map(day_of)),
                day(t.due.map(|d| deadline_date(d, m.now))),
                t.est.map_or_else(|| "—".to_string(), dur_compact),
                if t.tracked > 0 {
                    dur_compact(t.tracked)
                } else {
                    "—".to_string()
                },
                day(t.started.map(day_of)),
                day(t.reopened.map(day_of)),
                deps,
                usize::from(t.blocked_outside),
                blocks,
                t.checks.0,
                t.checks.1,
                anns.len(),
                u8::from(m.overdue_on(i, today)),
            ]));
            if self.opts.with_notes && !anns.is_empty() {
                let mut newest: Vec<&Value> = anns.iter().collect();
                newest.sort_by_key(|a| std::cmp::Reverse(a.get("created").and_then(Value::as_str)));
                let kept: Vec<Value> = newest
                    .into_iter()
                    .take(ANNOTATIONS_PER_TASK)
                    .map(|a| {
                        let body = clean(a.get("body").and_then(Value::as_str).unwrap_or(""));
                        let cut: String = body.chars().take(ANNOTATION_CHARS).collect();
                        let more = body.chars().count().saturating_sub(ANNOTATION_CHARS);
                        json!([
                            a.get("created")
                                .and_then(Value::as_str)
                                .and_then(parse_ts)
                                .map(|c| long_date(day_of(c))),
                            if more > 0 {
                                format!("{cut}… ({more} more characters)")
                            } else {
                                cut
                            }
                        ])
                    })
                    .collect();
                notes.insert(t.short.to_string(), Value::Array(kept));
            }
        }
        let doc = json!({
            "p": projects.iter().map(|p| clean(p)).collect::<Vec<_>>(),
            "d0": [d0.year(), d0.month(), d0.day()],
            "notes": self.opts.with_notes,
            "t": rows,
            "n": notes,
        });
        // Text-node escaping only: a quote needs none there, and `&quot;` on
        // every JSON string cost a fifth of the index.
        doc.to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    pub(super) fn search(&self) -> String {
        format!(
            "<section id=\"search\" class=\"needs-js\" aria-labelledby=\"h-se\"><h2 id=\"h-se\">Find a task</h2>\
             <p class=\"sub\">Every task in scope{}, by title, project, status or #id.</p>\
             <div class=\"sbar\" role=\"search\"><label class=\"vh\" for=\"q\">Search tasks</label>\
             <input type=\"search\" id=\"q\" placeholder=\"Search title, project, status, #id\" autocomplete=\"off\">\
             <label class=\"vh\" for=\"sf\">Status</label><select id=\"sf\"><option value=\"\">any status</option>\
             <option>pending</option><option>active</option><option>blocked</option><option>backlog</option><option>triage</option><option>done</option>{}</select></div>\
             <p class=\"empty\" id=\"hitcount\" aria-live=\"polite\"></p><ol class=\"hits\" id=\"hits\"></ol></section>\
             <div id=\"ix\" hidden>{}</div>",
            if self.opts.all { ", cancelled included" } else { "" },
            if self.opts.all { "<option>cancelled</option>" } else { "" },
            self.index(),
        )
    }
}

/// Control bytes and the marks that turn text out of text bound for the JSON index — `esc`'s rule, for a
/// string that is serialized rather than escaped.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || turns_text(c)))
        .collect()
}
