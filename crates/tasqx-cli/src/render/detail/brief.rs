//! `brief`: what the prerequisites concluded, and what memory holds.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::detail::plain::task_detail;
use crate::render::detail::wrap::{prose, wrap_words};
use crate::render::{s, san};
use crate::theme::Ctx;

/// `tasqx brief` (D136): `show`'s card, then what the prerequisites concluded,
/// then what the store already knows about this subject.
///
/// The task half is [`task_detail`] unchanged, for D49's reason one surface
/// over: one task reads the same however it was asked for, and a second layout
/// for the same object is how two screens start disagreeing about one row.
/// Each section is omitted when empty rather than printed with "none" under it
/// — house style rule 12, and a brief is read before work starts, so a heading
/// that says nothing costs attention at the worst moment.
pub fn task_brief(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let mut out = task_detail(ctx, result.get("task").unwrap_or(result), now);

    let list = |key: &str| -> Vec<Value> {
        result
            .get("neighbourhood")
            .and_then(|v| v.get(key))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let heading = |out: &mut String, text: &str| {
        out.push('\n');
        out.push_str(&ctx.paint("table.label", text));
        out.push('\n');
    };
    let ref_line = |v: &Value| {
        let sid = v.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        format!(
            "  {}  {}  {}",
            ctx.paint("accent", &format!("#{sid}")),
            san(&s(v, "title")),
            ctx.paint("muted", &san(&s(v, "status")))
        )
    };

    // D170: what the previous occurrence of a recurring task delivered.
    if let Some(last) = result.get("last_time").filter(|v| !v.is_null()) {
        heading(&mut out, "LAST TIME");
        let sid = last.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        out.push_str(&format!(
            "  {}  {}\n",
            ctx.paint("accent", &format!("#{sid}")),
            san(&s(last, "title"))
        ));
        for line in wrap_words(
            &san(&s(last, "delivered")),
            ctx.cols.saturating_sub(6).max(20),
        ) {
            out.push_str(&format!("    {}\n", ctx.paint("muted", &line)));
        }
    }

    let depends_on = list("depends_on");
    if !depends_on.is_empty() {
        heading(&mut out, "DEPENDS ON");
        for d in &depends_on {
            out.push_str(&ref_line(d));
            out.push('\n');
            // The prerequisite's last word, wrapped to the terminal under it.
            // This is the row the section exists for: what the upstream task
            // concluded is what a reader needs before starting, and reading it
            // used to cost a second `tasqx show`.
            if let Some(a) = d.get("annotation").filter(|a| !a.is_null()) {
                for line in wrap_words(&san(&s(a, "body")), ctx.cols.saturating_sub(6).max(20)) {
                    out.push_str(&format!("    {}\n", ctx.paint("muted", &line)));
                }
            }
        }
    }

    let blocks = list("blocks");
    if !blocks.is_empty() {
        heading(&mut out, "BLOCKS");
        for b in &blocks {
            out.push_str(&ref_line(b));
            out.push('\n');
        }
    }

    let hits = result
        .get("memory")
        .and_then(|m| m.get("hits"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !hits.is_empty() {
        heading(&mut out, "FROM MEMORY");
        // D147 (#616): the markdown tail's grouping, on the terminal. Docs
        // first, then annotations, each labelled shown-of-matched; a hit that
        // names neither kind (a response recorded before D147) still prints,
        // unlabelled, because dropping what we do not recognise is the failure
        // the labels exist to prevent.
        let total_of = |key: &str| {
            result
                .get("memory")
                .and_then(|m| m.get(key))
                .and_then(Value::as_i64)
        };
        let kind_of = |h: &Value| h.get("kind").and_then(Value::as_str).map(str::to_owned);
        let groups: [(&str, Vec<&Value>, Option<i64>); 3] = [
            (
                "Docs",
                hits.iter()
                    .filter(|h| kind_of(h).as_deref() == Some("doc"))
                    .collect(),
                total_of("docs_total"),
            ),
            (
                "Annotations",
                hits.iter()
                    .filter(|h| kind_of(h).as_deref() == Some("annotation"))
                    .collect(),
                total_of("annotations_total"),
            ),
            (
                "",
                hits.iter()
                    .filter(|h| !matches!(kind_of(h).as_deref(), Some("doc" | "annotation")))
                    .collect(),
                None,
            ),
        ];
        let mut written = false;
        for (label, group, group_total) in groups {
            if group.is_empty() {
                continue;
            }
            if written {
                out.push('\n');
            }
            written = true;
            // Hits sit two columns under their label; an unlabelled group
            // has no label to sit under.
            let pad = if label.is_empty() { "  " } else { "    " };
            if !label.is_empty() {
                // No denominator when an older response carries none: the
                // count shown is true, a number invented from the page is not.
                let text = match group_total {
                    Some(m) => format!("{label} — {} of {m}", group.len()),
                    None => format!("{label} — {}", group.len()),
                };
                out.push_str(&format!("  {}\n", ctx.paint("muted", &text)));
            }
            for h in group {
                let source = s(h, "source");
                // #657: which project this hit is scoped to — empty (global, or
                // an older recorded response with no `project` key) prints
                // nothing, since a bracket that never says anything is noise.
                let project = s(h, "project");
                // #790/D180: nothing when false or null — an annotation and a
                // doc `memory.add` wrote both have no origin to be behind.
                let stale = h.get("stale").and_then(Value::as_bool).unwrap_or(false);
                // D196 (#838): a hit found by meaning alone says so, with its
                // similarity. The brief's words side is its derived OR, which
                // never claims every word, so no hit here is partial.
                let why = if h.get("via").and_then(Value::as_str) == Some("semantic") {
                    h.get("similarity")
                        .and_then(Value::as_f64)
                        .map(|sim| {
                            let mark = if ctx.caps.unicode { "≈" } else { "~" };
                            format!("  {}", ctx.paint("muted", &format!("{mark} {sim:.2}")))
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{pad}{}{}{}{}{why}\n",
                    san(&s(h, "title")),
                    if source.is_empty() {
                        String::new()
                    } else {
                        format!("  {}", ctx.paint("muted", &san(&source)))
                    },
                    if project.is_empty() {
                        String::new()
                    } else {
                        format!("  {}", ctx.paint("muted", &format!("[{}]", san(&project))))
                    },
                    if stale {
                        format!("  {}", ctx.paint("muted", "stale"))
                    } else {
                        String::new()
                    }
                ));
                let snippet = san(&s(h, "snippet"));
                if !snippet.is_empty() {
                    for line in wrap_words(&snippet, ctx.cols.saturating_sub(pad.len() + 4).max(20))
                    {
                        out.push_str(&format!("{pad}  {}\n", ctx.paint("muted", &line)));
                    }
                }
            }
        }
        // D70's rule one surface over: a bounded page that does not say it is
        // bounded is read as the whole answer.
        let total = result
            .get("memory")
            .and_then(|m| m.get("total"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if total > hits.len() as i64 {
            out.push('\n');
            out.push_str(&prose(
                ctx,
                Some("muted"),
                &format!(
                    "{} of {total} matches shown — tasqx memory search reaches the rest.",
                    hits.len()
                ),
                "",
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests;
