//! The box card (D146): its rows, in order.
//!
//! The box card is a DOCUMENT BLOCK, and the CLI's rail card (D78) is a SCREEN.
//! That is the whole reason both exist. A screen is drawn to the terminal it
//! found: it knows the width, the theme and whether colour survives the pipe, so
//! it may reflow and it may paint. A document block is pasted into a chat reply,
//! a pull request or an issue, where none of those are knowable and the only
//! thing that holds a box together is that every line is the same number of
//! cells. So the geometry here is FIXED rather than fitted, and the renderer
//! stays as pure as the rest of this module: same task, same bytes, in every
//! caller's conversation.

use serde_json::Value;

use super::brief::brief_tail;
use super::card_fields::{
    annotation_page, check_lines, description, notes_line, numbered_lines, unblocks,
};
use super::card_frame::{rule, write_row, Borders, Row, VALUE_TEXT};
use super::card_text::{first_paragraph, prose, sanitize, wrap, wrap_hanging};
use super::cells::{array_of, short_ids, str_of};
use super::detail::{adjustment, git_ref_lines};
use super::time::{card_duration, card_instant, DetailOpts};

/// Everything [`task_card`] needs: how values are written, and what draws the
/// box. `detail` is the same [`DetailOpts`] the markdown views take, so an
/// instant means the same thing in a card as in a detail view — one vocabulary,
/// the reason [`fmt_instant`](super::fmt_instant) is public at all.
pub struct CardOpts {
    /// How instants and durations are written, and the `now` they are relative
    /// to.
    pub detail: DetailOpts,
    /// Which glyphs draw the box.
    pub borders: Borders,
}

/// One task as a box card, 72 cells wide on every line (D146).
///
/// Accepts either a `task.get` result or a `task.brief` one: a brief carries
/// the task under `task`, and when it does, its `neighbourhood` is read too, so
/// **Unblocks** can name what this task releases instead of listing bare
/// numbers. Detecting that here rather than asking the caller to unwrap means
/// one function answers "render this task", whatever read produced it.
///
/// Never panics and never returns an empty string, for [`task_detail`](super::task_detail)'s
/// reason: presentation that can fail is worse than the JSON it replaces. Every
/// field is read tolerantly and a missing one costs its row.
///
/// This is a SUMMARY. Created, modified, `_rev`, urgency, the token table and
/// the evidence under each check are deliberately absent — they are what the
/// detail view is for, and a card that carried them would be a worse detail
/// view rather than a better card.
pub fn task_card(result: &Value, opts: &CardOpts) -> String {
    let task = result.get("task").unwrap_or(result);
    let neighbourhood = result.get("neighbourhood");
    let g = opts.borders.glyphs();

    let sid = task.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let header = Row {
        label: format!("Task #{sid}"),
        lines: wrap(&sanitize(&str_of(task, "title")), VALUE_TEXT),
    };
    let rows = card_rows(task, neighbourhood, opts);

    let mut out = String::new();
    out.push_str(&rule(&g, g.tl, g.tj, g.tr));
    write_row(&mut out, &g, &header);
    // The middle rule separates the header from the body, so a card with no
    // body rows gets none: two rules with nothing between them is a line that
    // marks a boundary that is not there.
    if !rows.is_empty() {
        out.push_str(&rule(&g, g.ml, g.mj, g.mr));
    }
    for row in &rows {
        write_row(&mut out, &g, row);
    }
    out.push_str(&rule(&g, g.bl, g.bj, g.br));
    out
}

/// A `task.brief` result (D136) with the box card as its task half.
///
/// The tail is `brief_tail` — byte for byte what [`task_brief`](super::task_brief) appends —
/// because the choice between a table and a card is a choice about the TASK,
/// not about what its prerequisites decided or what the store remembers.
pub fn task_brief_card(result: &Value, opts: &CardOpts) -> String {
    let mut out = task_card(result, opts);
    brief_tail(&mut out, result);
    out
}

/// The body rows, in reading order: what it is, when it is due, what it says,
/// what holds it up, what it holds up, what would prove it done, what it cost.
///
/// Every row is conditional. A card is read at a glance, and a row that says
/// "none" spends a line to answer a question the reader did not ask — the same
/// rule [`task_brief`] follows for its sections.
fn card_rows(task: &Value, neighbourhood: Option<&Value>, opts: &CardOpts) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let o = &opts.detail;

    let status = status_line(task);
    if !status.is_empty() {
        push_row(&mut rows, "Status", &status);
    }

    if let Some(tags) = task.get("tags").and_then(Value::as_array) {
        let names: Vec<&str> = tags.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            push_row(&mut rows, "Tags", &names.join(", "));
        }
    }
    for (key, label) in [("due", "Due"), ("scheduled", "Scheduled"), ("wait", "Wait")] {
        if let Some(v) = task
            .get(key)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        {
            push_row(&mut rows, label, &card_instant(v, o));
        }
    }
    if let Some(r) = task
        .get("recurrence")
        .and_then(Value::as_str)
        .filter(|r| !r.is_empty())
    {
        // D170: a spawn names the occurrence it came from.
        match task.get("spawned_from").and_then(Value::as_i64) {
            Some(from) => push_row(&mut rows, "Repeats", &format!("{r} from #{from}")),
            None => push_row(&mut rows, "Repeats", r),
        }
    }

    let page = annotation_page(task);
    if let Some(text) = description(task, page) {
        rows.push(Row {
            label: "Description".to_string(),
            lines: text,
        });
    }

    let unmet = array_of(task, "unmet_blockers");
    if !unmet.is_empty() {
        rows.push(Row {
            label: "Blocked by".to_string(),
            lines: numbered_lines(unmet),
        });
    }
    let depends_on = short_ids(task, "depends_on");
    // Only when nothing in it is still open, because then the list is NEWS:
    // every prerequisite is resolved and the reason the task was waiting is
    // gone. With an unmet blocker above, repeating the same ids under a second
    // label would say the opposite twice.
    if !depends_on.is_empty() && unmet.is_empty() {
        let refs: Vec<String> = depends_on.iter().map(|n| format!("#{n}")).collect();
        push_row(
            &mut rows,
            "Depends on",
            &format!("{} — all done", refs.join(", ")),
        );
    }
    if let Some(lines) = unblocks(task, neighbourhood) {
        rows.push(Row {
            label: "Unblocks".to_string(),
            lines,
        });
    }
    if let Some(lines) = check_lines(task) {
        rows.push(Row {
            label: "Checks".to_string(),
            lines,
        });
    }
    // D239: where the work went, one ref a line.
    let git = git_ref_lines(task);
    if !git.is_empty() {
        rows.push(Row {
            label: "Git".to_string(),
            lines: git.iter().flat_map(|l| wrap_hanging(l, 2)).collect(),
        });
    }

    if let Some(budget) = task.get("budget_tokens").and_then(Value::as_i64) {
        let fresh = task
            .get("fresh_tokens")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let over = task.get("over").and_then(Value::as_bool).unwrap_or(false);
        push_row(
            &mut rows,
            "Budget",
            &format!(
                "{fresh} / {budget} fresh tokens{}",
                if over { " — over" } else { "" }
            ),
        );
    }

    // Only on a closed task, where "what came of it" is a question with an
    // answer. On an open one the newest annotation is a progress note, and
    // labelling it "Delivered" would report work that has not happened.
    //
    // D165: `task.get` names the delivery note itself, pinned at completion
    // and read apart from the page; a result without the key (an older
    // server) falls back to the newest note on the page.
    if matches!(str_of(task, "status").as_str(), "done" | "cancelled") {
        let delivered = match task.get("delivered_annotation") {
            Some(v) => v.as_object().map(|_| v),
            None => page.last(),
        };
        if let Some(last) = delivered {
            rows.push(Row {
                label: "Delivered".to_string(),
                lines: prose(&first_paragraph(&str_of(last, "body"))),
            });
        }
    }
    if let Some(notes) = notes_line(task, page, o) {
        push_row(&mut rows, "Notes", &notes);
    }
    rows
}

/// The one line that answers "what is this task": state, weight, size, spend,
/// where it lives. Five facts a reader compares across tasks, and five rows
/// would be four lines of a card spent on labels.
///
/// The unrecognized marker is SHORT here where [`status_cell`] spells the whole
/// accepted set. That table has a column to grow into; this has 54 cells, and
/// the fact worth carrying is that this build does not know the word — the set
/// it does know is one detail view away.
fn status_line(task: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    let status = str_of(task, "status");
    if !status.is_empty() {
        let unknown = task.get("status_unrecognized").and_then(Value::as_bool) == Some(true);
        parts.push(if unknown {
            format!("{status} (unrecognized)")
        } else {
            status
        });
    }
    if let Some(p) = task
        .get("priority")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        parts.push(p.to_string());
    }
    if let Some(e) = task
        .get("estimate")
        .and_then(Value::as_str)
        .filter(|e| !e.is_empty())
    {
        parts.push(format!("est {}", card_duration(e)));
    }
    // `tracked` is ALWAYS present in a task object and reads `PT0S` on a task
    // nobody has timed, so presence cannot be the test: a "tracked 0s" on every
    // untimed task is the noise this row exists to avoid. An unparseable value
    // is kept — that is a fault worth seeing, not a zero.
    if let Some(t) = task
        .get("tracked")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty() && crate::datetime::duration_secs(t) != Some(0))
    {
        // D166: `tracked` includes the interval still running, and says so;
        // a correction says how much of the total it is.
        let running = task
            .get("active_since")
            .and_then(Value::as_str)
            .is_some_and(|a| !a.is_empty());
        let notes: Vec<String> = running
            .then(|| "running".to_string())
            .into_iter()
            .chain(adjustment(task, card_duration).map(|a| format!("adjusted {a}")))
            .collect();
        let mut cell = format!("tracked {}", card_duration(t));
        if !notes.is_empty() {
            cell.push_str(&format!(" ({})", notes.join(", ")));
        }
        parts.push(cell);
    }
    if let Some(p) = task
        .get("project")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        parts.push(format!("project {p}"));
    }
    parts.join(" · ")
}

/// A wrapped row from one already-complete value string.
fn push_row(rows: &mut Vec<Row>, label: &str, value: &str) {
    rows.push(Row {
        label: label.to_string(),
        lines: wrap(&sanitize(value), VALUE_TEXT),
    });
}
