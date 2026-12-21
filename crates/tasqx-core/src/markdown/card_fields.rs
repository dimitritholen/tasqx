//! The fields of a card that take more than one value: description, notes,
//! checks and dependents.

use serde_json::Value;

use super::card_frame::VALUE_TEXT;
use super::card_text::{first_paragraph, prose, sanitize, width, wrap, wrap_hanging};
use super::cells::{array_of, short_ids, str_of};
use super::time::{card_instant, round_div, DetailOpts};

/// The annotations this result actually carries, oldest first — the order
/// `task.get` returns a page in, and the order [`annotations`] renders it in.
pub(super) fn annotation_page(task: &Value) -> &[Value] {
    array_of(task, "annotations")
}

/// The first paragraph of the OLDEST annotation, which by this project's own
/// convention is where the task's approach and acceptance criteria were
/// written down. Not the title — a title is a handle, and a card that only
/// repeated it would tell a reader nothing they did not have.
///
/// Returns `None` when there are no annotations at all. When the oldest one is
/// not on this page, the row says so instead of quoting the oldest annotation
/// PRESENT and passing it off as the first: a page is taken from the recent
/// end, so "annotations[0]" and "the first note" are the same object only at
/// offset zero with nothing older elided.
pub(super) fn description(task: &Value, page: &[Value]) -> Option<Vec<String>> {
    // D165: `task.get` carries the oldest note apart from the page, so the
    // row no longer depends on which page was asked for. The page arithmetic
    // below is for a result without the key (an older server).
    if let Some(first) = task.get("first_annotation") {
        return first
            .as_object()
            .map(|_| prose(&first_paragraph(&str_of(first, "body"))));
    }
    let total = task
        .get("annotations_total")
        .and_then(Value::as_u64)
        .map(|t| t as usize)
        .unwrap_or(page.len());
    if total == 0 {
        return None;
    }
    let offset = task
        .get("annotations_offset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    if offset + page.len() < total {
        return Some(wrap(
            "(first note not on this page — re-read with annotations_offset)",
            VALUE_TEXT,
        ));
    }
    let first = page.first()?;
    Some(prose(&first_paragraph(&str_of(first, "body"))))
}

/// `3 annotations, newest <instant>`, with `, 2 removed` when D113 scrubbed
/// some — or just the count.
///
/// The instant is only claimed when the page ends at the newest annotation —
/// `offset` counts from the recent end, so on any later page the last row is
/// NOT the newest and naming its timestamp would date the task wrong. The count
/// is the total either way, which is the number the reader is deciding on.
///
/// The removals are a SUFFIX and not their own row (D148): the card is a
/// summary a person reads, `annotations_total` excludes scrubbed rows by
/// design, and a card that said "2 annotations" over a task that has had three
/// tells the truth about the page while hiding the audit trail. One clause on
/// the row that already carries the count is the whole of it, so every card
/// with nothing removed is byte-identical to the one it drew before.
pub(super) fn notes_line(task: &Value, page: &[Value], opts: &DetailOpts) -> Option<String> {
    let total = task
        .get("annotations_total")
        .and_then(Value::as_u64)
        .map(|t| t as usize)
        .unwrap_or(page.len());
    let removed = array_of(task, "annotations_removed").len();
    // A task whose only note was scrubbed has a total of zero and a tombstone,
    // and dropping the row there would be the silent removal again: the row
    // says "0 annotations, 1 removed", which is what happened.
    if total == 0 && removed == 0 {
        return None;
    }
    let offset = task
        .get("annotations_offset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let plural = if total == 1 { "" } else { "s" };
    let mut line = format!("{total} annotation{plural}");
    if offset == 0 {
        if let Some(created) = page
            .last()
            .map(|a| str_of(a, "created"))
            .filter(|c| !c.is_empty())
        {
            line.push_str(&format!(", newest {}", card_instant(&created, opts)));
        }
    }
    if removed > 0 {
        line.push_str(&format!(", {removed} removed"));
    }
    Some(line)
}

/// What this task releases when it is done. Bare `#n` from the task alone; a
/// title too when a brief's `neighbourhood` is beside it, because "unblocks #70"
/// answers a question nobody has and "unblocks #70 conformance test" answers the
/// one they do.
pub(super) fn unblocks(task: &Value, neighbourhood: Option<&Value>) -> Option<Vec<String>> {
    let named = neighbourhood
        .and_then(|n| n.get("blocks"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut ids = short_ids(task, "blocks");
    if ids.is_empty() {
        // A brief whose task half lost its `blocks` array still knows what it
        // blocks: the neighbourhood is the same edge read the other way.
        ids = named
            .iter()
            .filter_map(|b| b.get("short_id").and_then(Value::as_i64))
            .collect();
    }
    if ids.is_empty() {
        return None;
    }
    if named.is_empty() {
        let refs: Vec<String> = ids.iter().map(|n| format!("#{n}")).collect();
        return Some(wrap(&refs.join(", "), VALUE_TEXT));
    }
    let titled: Vec<Value> = ids
        .iter()
        .map(|id| {
            let title = named
                .iter()
                .find(|b| b.get("short_id").and_then(Value::as_i64) == Some(*id))
                .map(|b| str_of(b, "title"))
                .unwrap_or_default();
            serde_json::json!({ "short_id": id, "title": title })
        })
        .collect();
    Some(numbered_lines(&titled))
}

/// The acceptance criteria as a checklist, under a bar when there are enough of
/// them to be worth a proportion.
///
/// Evidence is not shown. It is quoted prose under each criterion in the detail
/// view and would be most of the card here — the fact a card carries is how
/// many are proven, and by whose marker.
pub(super) fn check_lines(task: &Value) -> Option<Vec<String>> {
    let rows = array_of(task, "checks");
    if rows.is_empty() {
        return None;
    }
    let passed = rows
        .iter()
        .filter(|c| str_of(c, "state") == "passed")
        .count();
    let mut lines = Vec::new();
    // Under three, the bar says less than the list under it: a two-cell block
    // for "1/2" is a picture of a fraction the reader can already see.
    if rows.len() >= 3 {
        lines.push(progress_bar(passed, rows.len()));
    }
    for c in rows {
        let mark = match str_of(c, "state").as_str() {
            "passed" => "x",
            "failed" => "!",
            _ => " ",
        };
        let body = sanitize(&str_of(c, "body"));
        // Four cells: exactly `[x] `, so a criterion that wraps reads as one
        // item rather than as a new unmarked line.
        lines.extend(wrap_hanging(&format!("[{mark}] {body}"), 4));
    }
    Some(lines)
}

/// `[####------] 12/30`, ten cells wide whatever the total.
///
/// Rounded, with both ends pinned. A full bar means every criterion passed and
/// an empty one means none did, so 29 of 30 never draws full and 1 of 30 never
/// draws empty — the two readings a glance would get exactly backwards.
fn progress_bar(passed: usize, total: usize) -> String {
    const CELLS: i64 = 10;
    let mut filled = round_div(passed as i64 * CELLS, (total as i64).max(1)).clamp(0, CELLS);
    if passed > 0 && filled == 0 {
        filled = 1;
    }
    if passed < total && filled == CELLS {
        filled = CELLS - 1;
    }
    let filled = filled as usize;
    format!(
        "[{}{}] {passed}/{total}",
        "#".repeat(filled),
        "-".repeat(CELLS as usize - filled)
    )
}

/// `#12 the title`, one entry per line, continuations hanging under the title.
/// Used for both blockers and dependents: the same shape carries both, and the
/// label above says which.
pub(super) fn numbered_lines(entries: &[Value]) -> Vec<String> {
    let mut lines = Vec::new();
    for e in entries {
        let sid = e.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        let prefix = format!("#{sid} ");
        let indent = width(&prefix);
        lines.extend(wrap_hanging(
            &format!("{prefix}{}", sanitize(&str_of(e, "title"))),
            indent,
        ));
    }
    lines
}
