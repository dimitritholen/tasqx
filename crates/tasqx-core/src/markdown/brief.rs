//! The brief: a task's detail and what stands around it.

use serde_json::Value;

use super::cells::str_of;
use super::detail::task_detail;
use super::time::DetailOpts;

/// One table row. Central so every row is spaced identically — a golden test
/// over the whole output turns any drift here into a failure, which is only
/// useful if there is one place to fix.
/// Render one `task.brief` result as markdown (D136).
///
/// The task half is [`task_detail`] unchanged — one task reads the same
/// whether it arrived through `task.get` or through a brief, which is D49's
/// whole point and would be undone by a second layout for the same object.
/// What follows it is the part a detail view has never carried: what the
/// prerequisites decided, and what the store already knows about this subject.
///
/// Pure, like everything else here. A section with nothing in it is omitted
/// rather than printed empty: the brief is read before work starts, and a
/// heading over "none" spends the reader's attention to say nothing.
pub fn task_brief(result: &Value, opts: &DetailOpts) -> String {
    let mut out = task_detail(result.get("task").unwrap_or(result), opts);
    brief_tail(&mut out, result);
    out
}

/// Everything a brief adds after its task half: the previous occurrence's
/// delivery (D170), the neighbourhood and the memory hits.
///
/// Split out because D146 gives the task half a second spelling (the box card)
/// and the tail must not fork with it. Two copies would drift one section at a
/// time, and the brief's whole claim is that a task reads the same however it
/// arrived — which a tail that says something different under a card would
/// break exactly where nobody is looking. Takes no `DetailOpts`: nothing below
/// formats an instant or a duration, so the tail is the same bytes under every
/// `TimeFormat`.
pub(super) fn brief_tail(out: &mut String, result: &Value) {
    // D170: what the previous occurrence of a recurring task delivered. First,
    // because it is the closest thing to this very work that was ever done.
    if let Some(last) = result.get("last_time").filter(|v| !v.is_null()) {
        let sid = last.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        out.push_str(&format!(
            "\n### Last time\n\n- **#{sid}** {}\n",
            str_of(last, "title")
        ));
        for line in str_of(last, "delivered").lines() {
            out.push_str(&format!("  > {line}\n"));
        }
    }

    let n = result.get("neighbourhood");
    let list = |key: &str| -> &[Value] {
        n.and_then(|v| v.get(key))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    };

    let depends_on = list("depends_on");
    if !depends_on.is_empty() {
        out.push_str("\n### Depends on\n\n");
        for d in depends_on {
            let sid = d.get("short_id").and_then(Value::as_i64).unwrap_or(0);
            out.push_str(&format!(
                "- **#{sid}** {} · {}\n",
                str_of(d, "title"),
                str_of(d, "status")
            ));
            // The prerequisite's own last word, indented under it. This is the
            // field the section exists for: what the upstream task concluded
            // is what a reader needs before starting, and it used to cost a
            // second `task.get` that nobody made.
            if let Some(a) = d.get("annotation").filter(|a| !a.is_null()) {
                for line in str_of(a, "body").lines() {
                    out.push_str(&format!("  > {line}\n"));
                }
            }
        }
    }

    let blocks = list("blocks");
    if !blocks.is_empty() {
        out.push_str("\n### Blocks\n\n");
        for b in blocks {
            let sid = b.get("short_id").and_then(Value::as_i64).unwrap_or(0);
            out.push_str(&format!(
                "- **#{sid}** {} · {}\n",
                str_of(b, "title"),
                str_of(b, "status")
            ));
        }
    }

    let hits = result
        .get("memory")
        .and_then(|m| m.get("hits"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !hits.is_empty() {
        out.push_str("\n### From memory\n\n");
        // D147: the two kinds are told apart, and the docs are told first. The
        // reservation is worth nothing to a reader who cannot see it happened —
        // a ruling and a sibling's note are the same bullet otherwise — and the
        // label carries how many of that kind were shown out of how many
        // matched, so a page holding every ruling reads differently from one
        // holding the first of forty.
        let total_of = |key: &str| {
            result
                .get("memory")
                .and_then(|m| m.get(key))
                .and_then(Value::as_i64)
        };
        let of_kind = |kind: &str| -> Vec<&Value> {
            hits.iter()
                .filter(|h| h.get("kind").and_then(Value::as_str) == Some(kind))
                .collect()
        };
        let docs = of_kind("doc");
        let annotations = of_kind("annotation");
        // Anything that named neither kind. A response recorded before D147 —
        // or any future kind — still prints, unlabelled and in its own order,
        // because a renderer that silently drops a hit it does not recognise is
        // the failure the labels exist to prevent.
        let rest: Vec<&Value> = hits
            .iter()
            .filter(|h| {
                !matches!(
                    h.get("kind").and_then(Value::as_str),
                    Some("doc") | Some("annotation")
                )
            })
            .collect();
        let groups = [
            ("Docs", docs, total_of("docs_total")),
            ("Annotations", annotations, total_of("annotations_total")),
            ("", rest, None),
        ];
        let mut written = false;
        for (label, group, group_total) in groups {
            if group.is_empty() {
                continue;
            }
            if written {
                out.push('\n');
            }
            if !label.is_empty() {
                match group_total {
                    Some(m) => {
                        out.push_str(&format!("**{label}** — {} of {m}\n\n", group.len()));
                    }
                    // An older response carries no per-kind total. The count
                    // shown is still true; the denominator is simply not known,
                    // and inventing one from the page would be a number that
                    // reads as a fact.
                    None => out.push_str(&format!("**{label}** — {}\n\n", group.len())),
                }
            }
            for h in group {
                let source = h
                    .get("source")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!(" · `{s}`"))
                    .unwrap_or_default();
                // #657: which project this hit is scoped to — absent (an
                // older recorded response) or global prints nothing, so this
                // adds a bracket only where it says something a reader could
                // not already tell from the section it is under.
                let project = h
                    .get("project")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(|p| format!(" [{p}]"))
                    .unwrap_or_default();
                // D196 (#838): a hit found by meaning alone says so, with its
                // similarity. The brief's words side is D136's derived OR,
                // which never claims every word, so no hit here is partial.
                let why = if h.get("via").and_then(Value::as_str) == Some("semantic") {
                    h.get("similarity")
                        .and_then(Value::as_f64)
                        .map(|s| format!(" · by meaning {s:.2}"))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "- **{}**{source}{project}{why}\n",
                    str_of(h, "title")
                ));
                // The engine's snippet keeps the body's line breaks; one hit
                // is one excerpt, so it reads on one line under its bullet.
                let snippet = str_of(h, "snippet")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if !snippet.is_empty() {
                    out.push_str(&format!("  {snippet}\n"));
                }
            }
            written = true;
        }
        // Said in the view, not left to the JSON block a caller may have
        // declined: a reader who cannot tell a bounded page from the whole
        // answer will read the page as the whole answer (D70's rule, one
        // surface over).
        let (count, total) = (
            hits.len() as i64,
            result
                .get("memory")
                .and_then(|m| m.get("total"))
                .and_then(Value::as_i64)
                .unwrap_or(0),
        );
        if total > count {
            out.push_str(&format!(
                "\n{count} of {total} matches shown — `tasqx_search_memory` reaches the rest.\n"
            ));
        }
    }
}

/// A brief's tail alone: everything [`task_brief`] and [`task_brief_card`](super::task_brief_card)
/// append after their task half.
///
/// Public for the one caller that cannot use either of them whole — the MCP
/// transport, which wraps ONLY the card in a `text` fence (D146) and must put
/// the tail outside it, because a fence around the prerequisites' conclusions
/// is a code block around sentences. Composing `task_card` + this is then the
/// same bytes as `task_brief_card`, which `tests/markdown_card.rs` pins so the
/// two ways of building a brief card cannot drift.
///
/// Takes no [`DetailOpts`]: nothing in the tail formats an instant or a
/// duration, so it is the same text under every [`TimeFormat`](super::TimeFormat).
pub fn brief_tail_text(result: &Value) -> String {
    let mut out = String::new();
    brief_tail(&mut out, result);
    out
}
