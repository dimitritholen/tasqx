//! The annotations of the table view, a page at a time, and the removed ones.

use serde_json::Value;

use super::cells::{array_of, str_of};
use super::time::{fmt_instant, DetailOpts};

/// Annotations, bodies untouched.
///
/// The header line is BOLD TEXT, not a markdown heading, on purpose: bodies in
/// this project carry their own `##` headings, and a heading here would put the
/// renderer's structure and the author's structure in the same hierarchy,
/// competing. A blockquote was the other option and is worse — it breaks tables
/// and fenced code inside the body.
pub(super) fn annotations(out: &mut String, result: &Value, opts: &DetailOpts) {
    let total = result
        .get("annotations_total")
        .and_then(Value::as_u64)
        .map(|t| t as usize);

    let rows = match result.get("annotations").and_then(Value::as_array) {
        Some(rows) if !rows.is_empty() => rows,
        _ => {
            // The tombstones outlive the page they are missing from, so they
            // are printed on THIS branch as well — a task whose only note was
            // scrubbed has nothing else left to say it ever had one, and an
            // early return is exactly where a second surface loses a field.
            let stones = tombstones(result, opts);
            // `annotations_limit: 0` is the documented way to read a task's
            // fields without its history, and the tool's own contract is that
            // the response "always carries `annotations_total`" — but that
            // promise lived only in the JSON block. A caller who also declined
            // that block (`include_json: false`) got neither, on a task whose
            // annotations are the whole reason to read it: silence read as
            // "no history" rather than "history withheld". `total` is checked
            // here rather than trusted from the caller's request, so a task
            // that genuinely has none still renders nothing.
            if let Some(total) = total {
                if total > 0 {
                    out.push_str(&format!(
                        "\n_Annotations: {total}, none shown (`annotations_limit: 0`, or \
                         none requested) — re-read with a higher `annotations_limit` to see \
                         them._\n"
                    ));
                }
            }
            out.push_str(&stones);
            return;
        }
    };
    // A page of a longer history says so here, in the block D49 puts FIRST,
    // because that is the one a model reads. A notice carried only by the JSON
    // behind it would be invisible to exactly the reader it protects: someone
    // reading twenty annotations of two hundred with nothing to tell them the
    // story continues.
    //
    // BOTH sides are counted, because a page has two of them. The first version
    // assumed every page started at the newest annotation: it printed "newest
    // first" and called everything missing "older", which on the second page of
    // ten was false twice over — the page was not the newest, and four of the
    // six it called older were newer than anything on it. `annotations_offset`
    // is echoed by `task.get` so this can say where the page actually sits.
    let shown = rows.len();
    let total = total.unwrap_or(shown);
    let offset = result
        .get("annotations_offset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let next = result
        .get("annotations_next_offset")
        .and_then(Value::as_u64);
    let newer = offset.min(total);
    let older = total.saturating_sub(offset + shown);

    if newer == 0 && older == 0 {
        out.push_str(&format!("\n### Annotations ({shown})\n\n"));
    } else {
        out.push_str(&format!("\n### Annotations ({shown} of {total})\n\n"));
        // "oldest first" is said out loud: the window is taken from the recent
        // end and then reversed back into reading order, so a heading naming
        // the recent end and a body running the other way is a contradiction a
        // reader would otherwise have to resolve for themselves.
        let mut note = if newer == 0 {
            format!("_Showing the {shown} most recent, oldest first.")
        } else {
            format!("_Showing {shown}, oldest first, after the {newer} most recent.")
        };
        if older > 0 {
            note.push_str(&format!(" {older} older elided"));
            match next {
                Some(n) => note.push_str(&format!(
                    " — re-read this task with `annotations_offset: {n}` for the next page."
                )),
                None => note.push('.'),
            }
        }
        note.push_str("_\n\n");
        out.push_str(&note);
    }
    for (i, a) in rows.iter().enumerate() {
        let when = fmt_instant(a.get("created").and_then(Value::as_str).unwrap_or(""), opts);
        let body = a.get("body").and_then(Value::as_str).unwrap_or("");
        out.push_str(&format!("---\n**{when}**\n\n{body}"));
        if !body.ends_with('\n') {
            out.push('\n');
        }
        // D148's marker, and the reason a cut body is acceptable at all: it
        // names the original size and the EXACT call that returns every byte of
        // it, so nothing was silently altered — what D63/D66 refused was an
        // unmarked cut.
        //
        // The offset is the row's own distance from the newest annotation, not
        // the page's: the page is taken from the recent end and then reversed
        // into reading order, so the row at index `i` of `n` rows sits at
        // `offset + (n - 1 - i)`. Handing back the page's offset would send the
        // reader to whichever note happens to sit at the recent end of it.
        if a.get("body_truncated").and_then(Value::as_bool) == Some(true) {
            let full = a.get("body_bytes").and_then(Value::as_u64).unwrap_or(0);
            let here = offset + (shown - 1 - i);
            out.push_str(&format!(
                "\n_(truncated: {full} bytes, {} shown — read it whole with \
                 `annotations_offset: {here}`, `annotations_limit: 1`, \
                 `max_body_bytes: {full}`)_\n",
                body.len()
            ));
        }
    }
    out.push_str(&tombstones(result, opts));
}

/// D113's tombstones as their own lines: one per annotation whose text
/// `annotation.remove` scrubbed, in `annotations_removed` order.
///
/// Under the history rather than in it, because `annotations` and
/// `annotations_total` exclude removed rows by design — the count every client
/// pages against — so a tombstone folded into the rows would change what "the
/// third annotation" means on every task that ever had one removed. A count
/// that merely went down is not an audit trail: it is the silent drop this
/// view's paging notices already exist against.
///
/// Absent or empty prints nothing at all, not an empty section.
fn tombstones(result: &Value, opts: &DetailOpts) -> String {
    let rows = array_of(result, "annotations_removed");
    if rows.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n");
    for r in rows {
        let id = str_of(r, "id");
        let when = fmt_instant(&str_of(r, "removed"), opts);
        out.push_str(&format!("_(annotation {id} removed {when})_\n"));
    }
    out
}
