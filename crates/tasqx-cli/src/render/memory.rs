//! `tasqx memory list`/`memory search` (task #727 split of `render.rs`).

use super::*;

use jiff::Timestamp;
use serde_json::Value;

use crate::columns::{self, Column};
use crate::theme::Ctx;

/// One line that says what a memory doc is about, out of the start of its body.
///
/// The frontmatter's `description`, when the doc has one: imported agent
/// memories open with a `---` block, and printing it verbatim is how
/// `name: vh-mcp-standaard description: "…` came to be every preview's first
/// words. Otherwise the first line of prose, without its markdown markers.
///
/// The fence itself is found by `tasqx_core::frontmatter::split` (task
/// #12/D135) — the same parser `tui::memory::doc_lines` and
/// `verbs::memory_docs_from_path`'s import cut both call — rather than a
/// second hand-rolled `---` scan reading the same bytes its own way.
pub(crate) fn doc_summary(body: &str) -> String {
    let (pairs, rest) = tasqx_core::frontmatter::split(body);
    if let Some(d) = pairs
        .iter()
        .find_map(|(k, v)| (*k == Some("description")).then_some(*v))
        .filter(|d| !d.is_empty())
    {
        return san(d);
    }
    rest.lines()
        .map(|l| {
            l.trim()
                .trim_start_matches(['#', '-', '*', '>', ' '])
                .trim()
        })
        .find(|l| !l.is_empty() && !l.starts_with("```") && *l != "---")
        .map(|l| san(&l.replace("**", "").replace('`', "")))
        .unwrap_or_default()
}

/// The floor of `memory list`'s title beside the id, which never goes
/// (D125(b)): as much of what the title asks for as the terminal can give it
/// beside the id, so the other columns go before the title gives way (rule 1,
/// D120(c)), and never below [`MIN_TITLE_CELLS`], where a title stops telling
/// one doc from another. Past that the row overflows, as every table's does
/// (D120). The first version had no lower bound and printed `...` for every
/// title at 40 columns. `memory search` does not need it: each of its records
/// fits its own head line ([`memory_hits`]).
pub(crate) fn lead_floor(asked: usize, cols: usize, fixed: usize) -> usize {
    asked.min(
        cols.saturating_sub(fixed + columns::GAP)
            .max(MIN_TITLE_CELLS),
    )
}

/// Twelve cells: `android-t...`, still a name. The floor `memory list` shipped
/// with (D121), kept as the lower bound of [`lead_floor`].
pub(crate) const MIN_TITLE_CELLS: usize = 12;

/// `tasqx memory list` off a terminal: one line per doc under a header (D121).
///
/// It used to print three lines per doc, the title with its source in
/// parentheses, a snippet with frontmatter leaking into it, and a whole line
/// for the id, and closed on `N doc(s) of M`. Every row weighed the same and
/// a grep for a title found a line without the id `memory show` needs. Now
/// the title carries the row, the id sits on it (dim, last, never dropped:
/// it is the handle), and the summary says what the reader cannot count.
pub fn memory_table(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let empty = Vec::new();
    let docs = result
        .get("docs")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let total = result.get("total").and_then(Value::as_u64).unwrap_or(0);
    if docs.is_empty() {
        return if total == 0 {
            "No memory docs yet. `tasqx memory add <title> <body>` stores one.\n".to_string()
        } else {
            format!("No docs on this page; the store holds {total}.\n")
        };
    }
    struct Row {
        title: String,
        project: String,
        updated: String,
        id: String,
    }
    let rows: Vec<Row> = docs
        .iter()
        .map(|d| Row {
            title: s(d, "title"),
            project: s(d, "project"),
            updated: field_ts(d, "modified").map_or_else(String::new, |t| day_ago(t, now)),
            id: s(d, "id"),
        })
        .collect();
    let widest = |f: fn(&Row) -> &str, label: &str| {
        let content = rows.iter().map(|r| width(f(r))).max().unwrap_or(0);
        if content == 0 {
            0
        } else {
            content.max(width(label))
        }
    };
    let (title_w, id_w) = (widest(|r| &r.title, "TITLE"), widest(|r| &r.id, "ID"));
    let w = columns::fit(
        &[
            Column::shrinks(title_w, lead_floor(title_w, ctx.cols, id_w)),
            Column::drops(widest(|r| &r.project, "PROJECT"), 8),
            Column::drops(widest(|r| &r.updated, "UPDATED"), 7),
            Column::fixed(id_w),
        ],
        ctx.cols,
    );
    let line = |cells: [(Option<&str>, &str); 4]| row_cells(ctx, &w, &cells);

    let shown = docs.len() as u64;
    let mut parts = vec![(
        "card.strong",
        format!("{total} {}", if total == 1 { "doc" } else { "docs" }),
    )];
    if shown < total {
        parts.push(("muted", format!("{shown} shown")));
    }
    let mut out = format!("{}\n\n", summary_line(ctx, None, parts));
    out.push_str(&ctx.paint(
        "table.label",
        &line([
            (None, "TITLE"),
            (None, "PROJECT"),
            (None, "UPDATED"),
            (None, "ID"),
        ]),
    ));
    out.push('\n');
    for r in &rows {
        out.push_str(&line([
            (None, &r.title),
            (Some("project"), &r.project),
            (Some("muted"), &r.updated),
            (Some("muted"), &r.id),
        ]));
        out.push('\n');
    }
    out
}

/// Below this similarity a page of meaning-only hits is called weak (#1124). The
/// engine's own floor is 0.30 (`MEMORY_MIN_SIMILARITY`); this sits above it.
const WEAK_SIMILARITY: f64 = 0.45;

/// `tasqx memory search`: one record per hit (D125(a)).
///
/// The head line is the title, where it came from, and the handle that opens
/// it, fitted like a table row: the source goes first, the title gives way
/// last ([`lead_floor`]), and the handle never goes. Under it are the words
/// that matched, cut to the terminal, because they are the reason the hit is
/// on the screen. The handle is a doc's id, which `memory show` takes, or
/// `annotation on #N` for an annotation, whose own id `memory show` refuses
/// and whose task `tasqx show N` opens.
///
/// It printed three lines per hit (the title with `(doc · source)`, the
/// snippet, and `id <uuid>` on a line of its own), every one at the same
/// weight, and closed on `N hit(s)`. #346's first cut made it a table, and at
/// 60 and 80 columns the 36-cell id left room for the title alone.
///
/// `scope` is the `--scope` the search ran under (`None` is the default,
/// `all`): the engine's result does not echo it, and a miss has to say what
/// it looked through.
pub fn memory_hits(
    ctx: &Ctx,
    result: &Value,
    query: &str,
    raw: bool,
    scope: Option<&str>,
) -> String {
    let empty = Vec::new();
    let hits = result
        .get("hits")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let count = hits.len() as u64;
    let total = result
        .get("total")
        .and_then(Value::as_u64)
        .unwrap_or(count)
        .max(count);

    let mut parts = vec![(
        "card.strong",
        format!("{total} {}", if total == 1 { "hit" } else { "hits" }),
    )];
    if count < total {
        parts.push(("muted", format!("{count} shown")));
    }
    let asked = result.get("matched").and_then(Value::as_str).map_or_else(
        || san(query),
        |m| {
            if raw {
                format!("\"{}\"", san(m))
            } else {
                san(m)
            }
        },
    );
    let mut out = summary_line(ctx, Some(&asked), parts);
    out.push('\n');

    let is_partial = |h: &Value| h.get("partial").and_then(Value::as_bool) == Some(true);
    let all_partial = !hits.is_empty() && hits.iter().all(is_partial);
    let mixed = hits.iter().any(is_partial) && !all_partial;

    if !hits.is_empty() {
        struct Hit {
            title: String,
            source: String,
            handle: String,
            /// #790/D180: a doc hit whose file moved on since it was
            /// imported. Its own cell, so it outlives the source column
            /// (#1121). False for an annotation and for a doc `memory.add`
            /// wrote: neither has an origin to be behind.
            stale: bool,
            snippet: String,
            /// D196: the similarity of a hit found by meaning alone, whose
            /// snippet is its closest passage rather than the words that
            /// matched. `None` for a hit the words found.
            meaning: Option<f64>,
            /// #838: the hit holds only some of the words, on a page where
            /// others hold them all.
            some_words: bool,
            /// D235: cited files and symbols gone from this checkout.
            gone: Vec<String>,
        }
        let rows: Vec<Hit> = hits
            .iter()
            .map(|h| {
                let source = s(h, "source");
                let task = source
                    .strip_prefix("task:#")
                    .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
                let (source, handle) = match (s(h, "kind").as_str(), task) {
                    ("annotation", Some(n)) => (String::new(), format!("annotation on #{n}")),
                    _ => (source, s(h, "id")),
                };
                Hit {
                    title: s(h, "title"),
                    source,
                    handle,
                    stale: h.get("stale").and_then(Value::as_bool).unwrap_or(false),
                    snippet: s(h, "snippet")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    meaning: (h.get("via").and_then(Value::as_str) == Some("semantic"))
                        .then(|| h.get("similarity").and_then(Value::as_f64))
                        .flatten(),
                    some_words: mixed && is_partial(h),
                    gone: stale_refs(h),
                }
            })
            .collect();
        out.push('\n');
        for r in &rows {
            let (title_w, handle_w) = (width(&r.title), width(&r.handle));
            if title_w + columns::GAP + handle_w <= ctx.cols {
                let source_w = width(&r.source);
                let stale = if r.stale { STALE } else { "" };
                let w = columns::fit(
                    &[
                        Column::fixed(title_w),
                        Column::drops(source_w, source_w),
                        Column::fixed(width(stale)),
                        Column::fixed(handle_w),
                    ],
                    ctx.cols,
                );
                out.push_str(&row_cells(
                    ctx,
                    &w,
                    &[
                        (None, r.title.as_str()),
                        (Some("muted"), r.source.as_str()),
                        (Some("muted"), stale),
                        (Some("muted"), r.handle.as_str()),
                    ],
                ));
                out.push('\n');
            } else {
                out.push_str(&truncate(&r.title, ctx.cols, ctx.caps.unicode));
                out.push('\n');
                let stale = if r.stale {
                    format!("  {STALE}")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "  {}{}\n",
                    ctx.paint("muted", &r.handle),
                    ctx.paint("muted", &stale)
                ));
            }
            if !r.snippet.is_empty() {
                let line = match r.meaning {
                    Some(sim) => format!("{} {sim:.2}  {}", meaning_mark(ctx), r.snippet),
                    None if r.some_words => format!("{SOME_WORDS}  {}", r.snippet),
                    None => r.snippet.clone(),
                };
                out.push_str(&format!(
                    "    {}\n",
                    ctx.paint(
                        "muted",
                        &truncate(&line, ctx.cols.saturating_sub(4), ctx.caps.unicode)
                    )
                ));
            }
            if let Some(line) = stale_refs_line(&r.gone) {
                out.push_str(&format!(
                    "    {}\n",
                    ctx.paint(
                        "muted",
                        &truncate(&line, ctx.cols.saturating_sub(4), ctx.caps.unicode)
                    )
                ));
            }
        }
    }

    let mut notes: Vec<(Option<&str>, String)> = Vec::new();
    let relaxed = result
        .get("relaxed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if relaxed && count > 0 {
        notes.push((
            None,
            if all_partial || !hits.iter().any(|h| h.get("partial").is_some()) {
                "no hit had every word — these match any word".to_string()
            } else {
                "no entry has every word".to_string()
            },
        ));
    }
    if mixed {
        notes.push((
            None,
            format!("{SOME_WORDS} marks a hit that has only some of the words"),
        ));
    }
    let by_meaning = hits.iter().any(|h| {
        h.get("via").and_then(Value::as_str) == Some("semantic")
            && h.get("similarity").is_some_and(Value::is_number)
    });
    if by_meaning {
        notes.push((
            None,
            format!(
                "{} marks a hit found by meaning alone, not by its words, with its similarity",
                meaning_mark(ctx)
            ),
        ));
    }
    let meaning_sims: Vec<f64> = hits
        .iter()
        .filter(|h| h.get("via").and_then(Value::as_str) == Some("semantic"))
        .filter_map(|h| h.get("similarity").and_then(Value::as_f64))
        .collect();
    if !hits.is_empty()
        && meaning_sims.len() == hits.len()
        && meaning_sims.iter().all(|&v| v < WEAK_SIMILARITY)
    {
        let best = meaning_sims.iter().copied().fold(0.0_f64, f64::max);
        notes.push((
            None,
            format!(
                "matches are weak: the closest is {best:.2} in meaning and none shares your \
                 words, so read them as hints"
            ),
        ));
    }
    let semantic_floor = result
        .get("semantic")
        .and_then(|s| s.get("min_similarity"))
        .and_then(Value::as_f64);
    if count < total {
        notes.push((None, format!("--limit {total} shows every hit")));
    }
    if count == 0 && result.get("matched").is_some_and(Value::is_null) {
        let asked = san(query);
        notes.push((
            None,
            match semantic_floor {
                Some(floor) => format!(
                    "nothing is close in meaning to {asked} at {floor:.2} — --min-similarity \
                     lower widens it, --mode hybrid adds its words"
                ),
                None => match result
                    .pointer("/semantic_skipped/code")
                    .and_then(Value::as_str)
                {
                    Some("unknown_words") => format!(
                        "the model knows too few of the words in {asked} to match by meaning \
                         — --mode lexical finds them by their characters"
                    ),
                    Some("unavailable") => "the meaning index could not be read this time — \
                         try again, or --mode lexical"
                        .to_string(),
                    Some("no_vectors") => format!(
                        "nothing indexed to compare by meaning with {asked} here — --mode \
                         lexical searches the words"
                    ),
                    _ => format!(
                        "{asked} has no word to match by meaning — --mode lexical finds it by \
                         its characters"
                    ),
                },
            },
        ));
    }
    if count == 0 {
        if let Some(matched) = result.get("matched").and_then(Value::as_str) {
            let expr = match result.get("matched_any").and_then(Value::as_str) {
                Some(any) if relaxed => san(any),
                _ => san(matched),
            };
            notes.push((
                None,
                if raw {
                    format!("nothing matched \"{expr}\" — OR widens it")
                } else if relaxed {
                    let place = match scope {
                        Some("docs") => "no doc",
                        Some("annotations") => "no annotation",
                        _ => "nothing in docs or annotations",
                    };
                    let meaning = if semantic_floor.is_some() {
                        " is close in meaning or"
                    } else {
                        ""
                    };
                    format!("{place}{meaning} has any of these words: {expr}")
                } else {
                    format!("nothing matched {expr} — try other words, or --raw with word* for a prefix")
                },
            ));
        }
    }
    if !notes.is_empty() {
        out.push('\n');
        for (role, note) in notes {
            out.push_str(&prose(ctx, role, &note, ""));
        }
    }
    out
}

/// #838's tag for a hit that holds only some of the query's words, on a
/// page where others hold them all.
/// #790/D180: the word on a doc hit whose origin file has changed since import.
const STALE: &str = "stale";

/// D235: a doc's `stale_refs`, the cited files and symbols gone from the
/// caller's checkout — empty when null, absent or none.
pub(crate) fn stale_refs(doc: &Value) -> Vec<String> {
    doc.get("stale_refs")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(san).collect())
        .unwrap_or_default()
}

/// D235: the line naming them, `None` when nothing is gone.
pub(crate) fn stale_refs_line(gone: &[String]) -> Option<String> {
    (!gone.is_empty()).then(|| format!("stale: {}", gone.join(", ")))
}
const SOME_WORDS: &str = "some words";

/// D196's mark for a hit found by meaning alone: `≈`, or `~` where the
/// terminal draws no Unicode.
fn meaning_mark(ctx: &Ctx) -> &'static str {
    if ctx.caps.unicode {
        "≈"
    } else {
        "~"
    }
}

#[cfg(test)]
mod tests;
