//! Full task detail (`task.get`), `brief`'s prerequisite summaries and the
//! interactive `show` card (task #727 split of `render.rs`).

use super::*;

use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::filter::overdue_at;

use crate::theme::Ctx;

/// A note printed under a screen, wrapped at words to the terminal and
/// painted in `role`, each line prefixed with `indent` (#346).
///
/// The prose under `agenda`, `next`, `report` and `memory search` used to be
/// printed at whatever length it was written, and the longest of them, the
/// onboarding hint, ran to 100 cells: a 60-column terminal broke it mid-word.
/// Every such note goes through here, so none of them can come to wrap on its
/// own again.
///
/// A command quoted in backticks is one word to the wrap: split across two
/// lines it is a command nobody can paste, and these notes exist to hand the
/// reader one.
pub(crate) fn prose(ctx: &Ctx, role: Option<&str>, text: &str, indent: &str) -> String {
    /// Stands in for a space inside a quoted span while the line is wrapped. A
    /// private-use character, so `split_whitespace` cannot see it and no note
    /// can contain it.
    const HELD: char = '\u{E000}';
    let mut toggles = text.matches('`').count() / 2 * 2;
    let mut quoted = false;
    let held: String = text
        .chars()
        .map(|c| {
            if c == '`' && toggles > 0 {
                toggles -= 1;
                quoted = !quoted;
            }
            if quoted && c == ' ' {
                HELD
            } else {
                c
            }
        })
        .collect();
    let mut out = String::new();
    for line in wrap_words(&held, ctx.cols.saturating_sub(width(indent))) {
        let line = line.replace(HELD, " ");
        out.push_str(indent);
        match role {
            Some(r) => out.push_str(&ctx.paint(r, &line)),
            None => out.push_str(&line),
        }
        out.push('\n');
    }
    out
}

/// True when the core flagged this task's `status` as text it could not
/// recognize. Reads the explicit boolean rather than re-parsing the string, so
/// one answer comes from the core and the CLI does not grow a second opinion.
pub(crate) fn status_is_unrecognized(t: &Value) -> bool {
    t.get("status_unrecognized")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Full task detail (task.get): fields plus tags, deps, annotations, blocked.
/// The status cell both detail layouts print: the plain string, unless the
/// wire sent a status this build cannot parse — then say so, and say what the
/// real ones are. The list of real ones is derived, never retyped:
/// `Status::ALL` is the canonical list. One helper, because the card layout
/// (D76) renders the same fact and two copies of the unrecognized branch is
/// how they would drift apart.
///
/// `now` is a parameter rather than a `Timestamp::now()` call inside — the same
/// reason [`task_table`] takes one: relative rendering (`detail.time_format`)
/// must be reproducible and testable, not a hidden clock.
pub(crate) fn status_cell(ctx: &Ctx, result: &Value) -> String {
    if status_is_unrecognized(result) {
        ctx.paint(
            "warn",
            &format!(
                "{}  (unrecognized — not one of {})",
                s(result, "status"),
                tasqx_core::types::Status::ALL
                    .map(tasqx_core::types::Status::as_str)
                    .join(", ")
            ),
        )
    } else {
        s(result, "status")
    }
}

/// #1124: a check is named by its 1-based position in `check set <ref> <n>`, so
/// `show` prints that position ahead of the marker (`2 [ ] body`), padded to the
/// widest so the markers line up; its evidence line is indented past the same
/// column.
struct CheckNumbers(usize);

impl CheckNumbers {
    fn new(rows: &[DetailRow]) -> Self {
        let total = rows
            .iter()
            .filter(|r| matches!(r.field, DetailField::Check) && !r.label.trim().is_empty())
            .count();
        CheckNumbers(total.to_string().len())
    }

    /// The text ahead of a check row's marker: its number, or blanks under it
    /// for an evidence line. `at` counts the numbered rows so far.
    fn lead(&self, label: &str, at: &mut usize) -> String {
        if label.trim().is_empty() {
            return " ".repeat(self.0 + 1);
        }
        *at += 1;
        format!("{:>w$} ", at, w = self.0)
    }
}

pub fn task_detail(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    if ctx.caps.unicode {
        return task_detail_card(ctx, result, now);
    }
    let sid = result.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let mut out = String::new();
    out.push_str(&ctx.paint("header", &format!("#{sid}  {}", s(result, "title"))));
    out.push('\n');
    let rows = detail_rows(ctx, result, now);
    let numbers = CheckNumbers::new(&rows);
    let mut at = annotation_base(result);
    let mut check_at = 0;
    for row in rows {
        if matches!(row.field, DetailField::Annotation) {
            at += 1;
            out.push_str(&format!(
                "  {} {}\n",
                ctx.paint("muted", &format!("[{at}]")),
                row.value
            ));
            continue;
        }
        if matches!(row.field, DetailField::Check) {
            let role = match row.label {
                "[x]" => "ok",
                "[!]" => "danger",
                _ => "muted",
            };
            let lead = numbers.lead(row.label, &mut check_at);
            out.push_str(&format!(
                "  {lead}{} {}\n",
                ctx.paint(role, row.label),
                row.value
            ));
            continue;
        }
        let cell = match row.field {
            DetailField::Project => ctx.paint("project", &row.value),
            DetailField::Remind | DetailField::Repeats => ctx.paint("accent", &row.value),
            DetailField::Blocked => ctx.paint("danger", &row.value),
            DetailField::Tags => ctx.paint("tag", &row.value),
            _ => row.value,
        };
        out.push_str(&format!("  {:<11}{cell}\n", row.label));
    }
    out
}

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
            let pad = if label.is_empty() { "  " } else { "    " };
            if !label.is_empty() {
                let text = match group_total {
                    Some(m) => format!("{label} — {} of {m}", group.len()),
                    None => format!("{label} — {}", group.len()),
                };
                out.push_str(&format!("  {}\n", ctx.paint("muted", &text)));
            }
            for h in group {
                let source = s(h, "source");
                let project = s(h, "project");
                let stale = h.get("stale").and_then(Value::as_bool).unwrap_or(false);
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

/// An instant as a detail view spells it (D122): the stored text under
/// `detail.time_format = iso`, and otherwise the calendar day `list` would
/// print (`Wed 16 Sep`, `today 17:00`, `3d ago`), followed by the elapsed
/// words where they add something (`Wed 16 Sep (in 5 days)`).
///
/// It used to be `fmt_instant`'s spelling: the raw instant, nanoseconds
/// included (`2026-09-11T09:36:45.809321632Z (just now)`), under the default
/// `both`. That is rule 3 broken on the one screen that exists to read a
/// task's dates, and the width it cost is what made `show` wrap at 60
/// columns. The MCP text view keeps core's spelling; this is the terminal's.
pub(crate) fn instant_value(ctx: &Ctx, v: &str, now: Timestamp) -> String {
    use tasqx_core::markdown::{fmt_instant, DetailOpts, TimeFormat};
    let Ok(at) = v.parse::<Timestamp>() else {
        return v.to_string();
    };
    if ctx.time_format == TimeFormat::Iso {
        return v.to_string();
    }
    let day = if at >= now {
        due_cell(at, now)
    } else {
        let today = now.to_zoned(TimeZone::UTC).date() == at.to_zoned(TimeZone::UTC).date();
        if today {
            due_cell(at, now)
        } else {
            day_ago(at, now)
        }
    };
    if ctx.time_format == TimeFormat::Relative {
        return day;
    }
    let days = (at.as_second() - now.as_second()).abs() / 86_400;
    if at < now && days < 7 && !day.starts_with("today") {
        return day;
    }
    let rel = fmt_instant(
        v,
        &DetailOpts {
            time: TimeFormat::Relative,
            now,
        },
    );
    format!("{day} ({rel})")
}

/// A duration as a detail view spells it (D122): `PT5H` under `iso`, `5h`
/// otherwise. `both` used to print `PT5H (5h)`, the same duration twice.
pub(crate) fn duration_value(ctx: &Ctx, v: &str, now: Timestamp) -> String {
    use tasqx_core::markdown::{fmt_duration, DetailOpts, TimeFormat};
    let time = if ctx.time_format == TimeFormat::Iso {
        TimeFormat::Iso
    } else {
        TimeFormat::Relative
    };
    fmt_duration(v, &DetailOpts { time, now })
}

/// Which fact a detail row names, so each layout can map the same row set to
/// its own emphasis without restating the row conditions.
pub(crate) enum DetailField {
    Status,
    Project,
    Urgency,
    Due,
    Remind,
    Repeats,
    Blocked,
    Tags,
    Check,
    Annotation,
    /// D239: one branch, PR or merge commit. Its own line on the card, never
    /// paired: a URL beside `rev` reads as one fact.
    Git,
    /// A fact neither layout emphasises.
    Plain,
}

/// One row of a task detail: the label spelling both layouts print, the
/// rendered value, and which fact it is.
pub(crate) struct DetailRow {
    label: &'static str,
    field: DetailField,
    value: String,
}

/// The rows a task detail names, in order, CONDITIONS INCLUDED — one walk for
/// both layouts. The plain and card views used to keep ~18 conditions in sync
/// by hand (`tracked != "PT0S"`, non-empty `completed`, …) with a parity test
/// that checked label presence only against an all-fields fixture, so a
/// condition drifting in one layout passed it. A row that renders in one
/// layout and not the other is unrepresentable now.
/// How many notes lie before the first one `result` carries (D211): the notes
/// are numbered 1-based, oldest first, and `task.get` hands back the newest
/// page, so a paged answer must not renumber its first row as 1. The number
/// is what `annotate --edit`, `unannotate` and `annotate --move` take.
fn annotation_base(result: &Value) -> usize {
    let n = |k: &str| result.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let on_page = result
        .get("annotations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    n("annotations_total").saturating_sub(n("annotations_offset") + on_page)
}

pub(crate) fn detail_rows(ctx: &Ctx, result: &Value, now: Timestamp) -> Vec<DetailRow> {
    let marked = std::cell::Cell::new(false);
    let fmt_i = |v: &str| {
        let out = instant_value(ctx, v, now);
        if marked.get()
            || ctx.time_format == tasqx_core::markdown::TimeFormat::Iso
            || v.parse::<Timestamp>().is_err()
        {
            return out;
        }
        let (day, rest) = out.split_at(out.find(" (").unwrap_or(out.len()));
        if !day.contains(':') {
            return out;
        }
        marked.set(true);
        format!("{day} UTC{rest}")
    };
    let fmt_d = |v: &str| duration_value(ctx, v, now);

    let mut rows = Vec::new();
    let mut row = |label: &'static str, field: DetailField, value: String| {
        rows.push(DetailRow {
            label,
            field,
            value,
        });
    };

    let mut status = status_cell(ctx, result);
    if !s(result, "active_since").is_empty() && !status_is_unrecognized(result) {
        status = format!("{status} · since {}", fmt_i(&s(result, "active_since")));
    }
    row("status", DetailField::Status, status);
    if !s(result, "claimed_by").is_empty() {
        let mut claimed = san(&s(result, "claimed_by"));
        if !s(result, "claim_expires").is_empty() {
            claimed = format!("{claimed} · until {}", fmt_i(&s(result, "claim_expires")));
        }
        row("claimed", DetailField::Plain, claimed);
    }
    let blocked = result
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if blocked {
        let empty = Vec::new();
        let blockers: Vec<String> = result
            .get("unmet_blockers")
            .and_then(Value::as_array)
            .unwrap_or(&empty)
            .iter()
            .map(|b| {
                let sid = b.get("short_id").and_then(Value::as_i64).unwrap_or(0);
                let title = san(b.get("title").and_then(Value::as_str).unwrap_or(""));
                if title.is_empty() {
                    format!("#{sid}")
                } else {
                    format!("#{sid} · {title}")
                }
            })
            .collect();
        let named = if blockers.is_empty() {
            result
                .get("depends_on")
                .and_then(Value::as_array)
                .map(|d| {
                    d.iter()
                        .filter_map(Value::as_i64)
                        .map(|n| format!("#{n}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default()
        } else {
            blockers.join(", ")
        };
        row("blocked", DetailField::Blocked, format!("by {named}"));
    }
    let urg = result.get("urgency").and_then(Value::as_f64).unwrap_or(0.0);
    let prio = result
        .get("priority")
        .and_then(Value::as_str)
        .unwrap_or("-");
    row("urgency", DetailField::Urgency, format!("{prio} {urg:.1}"));
    if !s(result, "project").is_empty() {
        row("project", DetailField::Project, s(result, "project"));
    }
    for (key, field) in [
        ("due", DetailField::Due),
        ("remind", DetailField::Remind),
        ("scheduled", DetailField::Plain),
        ("wait", DetailField::Plain),
    ] {
        if !s(result, key).is_empty() {
            row(key, field, fmt_i(&s(result, key)));
        }
    }
    if !s(result, "recurrence").is_empty() {
        let repeats = match result.get("spawned_from").and_then(Value::as_i64) {
            Some(from) => format!("{} from #{from}", s(result, "recurrence")),
            None => s(result, "recurrence"),
        };
        row("repeats", DetailField::Repeats, repeats);
    }
    if !s(result, "estimate").is_empty() {
        row(
            "estimate",
            DetailField::Plain,
            fmt_d(&s(result, "estimate")),
        );
    }
    if !s(result, "completed").is_empty() {
        row(
            "completed",
            DetailField::Plain,
            fmt_i(&s(result, "completed")),
        );
    }
    let tracked = s(result, "tracked");
    if !tracked.is_empty() && tracked != "PT0S" {
        let adj = s(result, "tracked_adjustment");
        let value = match adj.strip_prefix('-') {
            _ if adj.is_empty() || adj == "PT0S" => fmt_d(&tracked),
            Some(m) => format!("{} (adjusted -{})", fmt_d(&tracked), fmt_d(m)),
            None => format!("{} (adjusted +{})", fmt_d(&tracked), fmt_d(&adj)),
        };
        row("tracked", DetailField::Plain, value);
    }
    if let Some(tags) = result.get("tags").and_then(Value::as_array) {
        if !tags.is_empty() {
            let names: Vec<String> = tags
                .iter()
                .filter_map(Value::as_str)
                .map(|t| format!("+{}", san(t)))
                .collect();
            row("tags", DetailField::Tags, names.join(" "));
        }
    }
    if let Some(deps) = result.get("depends_on").and_then(Value::as_array) {
        if !deps.is_empty() && !blocked {
            let refs: Vec<String> = deps
                .iter()
                .filter_map(Value::as_i64)
                .map(|n| format!("#{n}"))
                .collect();
            row("depends_on", DetailField::Plain, refs.join(" "));
        }
    }
    if let Some(blocks) = result.get("blocks").and_then(Value::as_array) {
        if !blocks.is_empty() {
            let refs: Vec<String> = blocks
                .iter()
                .filter_map(Value::as_i64)
                .map(|n| format!("#{n}"))
                .collect();
            row("blocks", DetailField::Plain, refs.join(" "));
        }
    }
    if let Some(budget) = result.get("budget_tokens").and_then(Value::as_i64) {
        let fresh = result
            .get("fresh_tokens")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let over = result.get("over").and_then(Value::as_bool).unwrap_or(false);
        row(
            "budget",
            DetailField::Plain,
            format!(
                "{} / {} fresh{}",
                crate::tokens::compact(fresh),
                crate::tokens::compact(budget),
                if over { " — over" } else { "" }
            ),
        );
    }
    row("created", DetailField::Plain, fmt_i(&s(result, "created")));
    row(
        "modified",
        DetailField::Plain,
        fmt_i(&s(result, "modified")),
    );
    row(
        "rev",
        DetailField::Plain,
        result
            .get("_rev")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .to_string(),
    );
    if let Some(tokens) = result.get("tokens").and_then(Value::as_array) {
        if !tokens.is_empty() {
            let sum = |key: &str| -> u64 {
                tokens
                    .iter()
                    .filter_map(|m| m.get(key).and_then(Value::as_u64))
                    .fold(0u64, u64::saturating_add)
            };
            let worst_confidence = tasqx_core::tokens::worst_confidence(
                tokens
                    .iter()
                    .filter_map(|m| m.get("confidence").and_then(Value::as_str)),
            );
            let confidence_suffix = match worst_confidence {
                Some(c) if c != tasqx_core::tokens::CONFIDENCE_HIGH => format!(" [{c} confidence]"),
                _ => String::new(),
            };
            row(
                "tokens",
                DetailField::Plain,
                format!("{}{confidence_suffix}", token_figures(sum)),
            );
        }
    }
    for line in tasqx_core::markdown::git_ref_lines(result) {
        row("git", DetailField::Git, san(&line));
    }
    if let Some(checks) = result.get("checks").and_then(Value::as_array) {
        for c in checks {
            let mark = match s(c, "state").as_str() {
                "passed" => "[x]",
                "failed" => "[!]",
                _ => "[ ]",
            };
            row(
                mark,
                DetailField::Check,
                san_multiline(c.get("body").and_then(Value::as_str).unwrap_or("")),
            );
            let evidence = s(c, "evidence");
            if !evidence.is_empty() {
                row("   ", DetailField::Check, san_multiline(&evidence));
            }
        }
    }
    if let Some(anns) = result.get("annotations").and_then(Value::as_array) {
        for a in anns {
            row(
                "·",
                DetailField::Annotation,
                san_multiline(a.get("body").and_then(Value::as_str).unwrap_or("")),
            );
        }
    }
    rows
}

/// Which parts of a line of facts survive the width, by the one rule every
/// such line follows (`docs/maintainers/terminal-style.md` rule 9): the parts are taken
/// in rank order, lowest rank first, and the first that does not fit ends the
/// line, so nothing less important survives a part that was dropped.
/// Dropping says less; truncating mid-word would say something else. The
/// lowest-ranked part is always kept, since a line with nothing on it says
/// less than one that runs over.
///
/// `summary_line` ranks its parts in the order they print, which makes this
/// "drop from the right". `next`'s facts are ranked by what
/// the reader loses without each, which is not where each prints: the first
/// version took facts left to right, and a long project name pushed the
/// deadline off `next`'s line. A second version skipped a fact that did not
/// fit and carried on, so `next` kept the tags after dropping the project
/// (round 2 review of #346). There is one rule now, and it lives here.
pub(crate) fn keep_ranked(widths: &[usize], ranks: &[u8], sep: usize, budget: usize) -> Vec<bool> {
    let mut order: Vec<usize> = (0..widths.len()).collect();
    order.sort_by_key(|&i| ranks[i]);
    let mut keep = vec![false; widths.len()];
    let mut used = 0usize;
    for (n, i) in order.into_iter().enumerate() {
        let need = widths[i] + if n == 0 { 0 } else { sep };
        if n > 0 && used + need > budget {
            break;
        }
        keep[i] = true;
        used += need;
    }
    keep
}

/// The rail's one decision: which role colors the edge. Blocked outranks
/// every status (it is the fact that stops the reader working), an
/// unrecognized status is the warning it is everywhere else, `active` gets
/// the timer's green, `pending` the theme accent, and the parked or closed
/// states recede into muted.
pub(crate) fn rail_role(result: &Value) -> &'static str {
    if result
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return "danger";
    }
    if status_is_unrecognized(result) {
        return "warn";
    }
    match s(result, "status").as_str() {
        "active" => "timer.active",
        "pending" => "accent",
        _ => "muted",
    }
}

/// Greedy word-wrap into lines of at most `max` cells, measured with
/// [`width`]. Wraps, never truncates: this feeds the card's title and
/// annotation blocks, which are the user's own words. A single word wider
/// than `max` gets its own overlong line rather than being cut — the
/// enclosing layout budgets generously enough that only pathological input
/// reaches that arm.
pub(crate) fn wrap_words(text: &str, max: usize) -> Vec<String> {
    wrap_pieces(text.split_whitespace().map(|word| (" ", word)), max)
}

/// The greedy fill behind [`wrap_words`], over pieces that each carry what
/// joins them to the piece before: a space between words, ` · ` between the
/// names in a list, nothing before a usage line's `|alternative`. The joiner
/// is dropped where a piece starts a line. Like `wrap_words` it never cuts: a
/// piece wider than `max` gets an overlong line of its own.
pub(crate) fn wrap_pieces<'a>(
    pieces: impl IntoIterator<Item = (&'a str, &'a str)>,
    max: usize,
) -> Vec<String> {
    wrap_hanging(pieces, max, max)
}

/// [`wrap_pieces`] with a first line of its own width: a synopsis whose
/// continuation lines hang further in than its first.
pub(crate) fn wrap_hanging<'a>(
    pieces: impl IntoIterator<Item = (&'a str, &'a str)>,
    first: usize,
    rest: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for (joiner, piece) in pieces {
        if line.is_empty() {
            line = piece.to_string();
            continue;
        }
        let max = if lines.is_empty() { first } else { rest }.max(1);
        if width(&line) + width(joiner) + width(piece) <= max {
            line.push_str(joiner);
            line.push_str(piece);
        } else {
            lines.push(std::mem::take(&mut line));
            line = piece.to_string();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub(crate) fn task_detail_card(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    const LW: usize = 12;
    const COL2: usize = 30;
    let rail = ctx.paint(rail_role(result), "▌");
    let avail = ctx.cols.saturating_sub(2).max(20);
    let push = |out: &mut String, content: String| {
        out.push_str(&rail);
        if !content.is_empty() {
            out.push(' ');
            out.push_str(&content);
        }
        out.push('\n');
    };
    let lab = |name: &str| {
        format!(
            "{}{}",
            ctx.paint("card.label", name),
            " ".repeat(LW.saturating_sub(width(name)))
        )
    };
    let mut out = String::new();

    let sid = result.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let id = format!("#{sid}");
    let ind = width(&id) + 2;
    let title_w = avail.saturating_sub(ind).max(10);
    for (i, line) in wrap_words(&s(result, "title"), title_w).iter().enumerate() {
        let painted = ctx.paint("card.strong", line);
        if i == 0 {
            push(
                &mut out,
                format!("{}  {painted}", ctx.paint("card.label", &id)),
            );
        } else {
            push(&mut out, format!("{}{painted}", " ".repeat(ind)));
        }
    }
    push(&mut out, String::new());

    struct MetaCell {
        label: &'static str,
        value: String,
        role: Option<&'static str>,
        prepainted: bool,
        width: Option<usize>,
    }
    let unrecognized = status_is_unrecognized(result);
    let mut cells: Vec<MetaCell> = Vec::new();
    let mut annotations: Vec<String> = Vec::new();
    let mut checks: Vec<(&'static str, String)> = Vec::new();
    let mut gits: Vec<String> = Vec::new();
    let all_rows = detail_rows(ctx, result, now);
    let numbers = CheckNumbers::new(&all_rows);
    for r in all_rows {
        let (role, prepainted): (Option<&'static str>, bool) = match r.field {
            DetailField::Annotation => {
                annotations.push(r.value);
                continue;
            }
            DetailField::Check => {
                checks.push((r.label, r.value));
                continue;
            }
            DetailField::Git => {
                gits.push(r.value);
                continue;
            }
            DetailField::Blocked => {
                let glyph = if ctx.caps.unicode { "⊘ " } else { "B " };
                push(
                    &mut out,
                    format!(
                        "{}{}",
                        ctx.paint("danger", &format!("{glyph}{}", r.label)),
                        ctx.paint("danger", &format!(" {}", r.value)),
                    ),
                );
                push(&mut out, String::new());
                continue;
            }
            DetailField::Urgency => {
                let urg = result.get("urgency").and_then(Value::as_f64).unwrap_or(0.0);
                let prio = r.value.split(' ').next().unwrap_or("-").to_string();
                let prio_role = match prio.as_str() {
                    "H" => "priority.H",
                    "M" => "priority.M",
                    "L" => "priority.L",
                    _ => "muted",
                };
                let (bar, track) = urgency_meter(urgency_scale(urg));
                let ramp = ctx.theme.ramp_style(urgency_scale(urg));
                let painted = format!(
                    "{} {}{} {}",
                    ctx.paint(prio_role, &prio),
                    ramp.paint(&bar, &ctx.caps),
                    ctx.paint("muted", &track),
                    ramp.paint(&format!("{urg:.1}"), &ctx.caps),
                );
                let plain_w = width(&format!("{prio} {bar}{track} {urg:.1}"));
                cells.push(MetaCell {
                    label: r.label,
                    value: painted,
                    role: None,
                    prepainted: false,
                    width: Some(plain_w),
                });
                continue;
            }
            DetailField::Status => (None, unrecognized),
            DetailField::Due => (
                Some(
                    if field_ts(result, "due").is_some_and(|d| overdue_at(d, now))
                        && status_is_open(&s(result, "status"))
                    {
                        "overdue"
                    } else {
                        "card.strong"
                    },
                ),
                false,
            ),
            _ => (None, false),
        };
        cells.push(MetaCell {
            label: r.label,
            value: r.value,
            role,
            prepainted,
            width: None,
        });
    }

    let paint_val = |cell: &MetaCell, text: &str| -> String {
        match cell.role {
            Some(role) => ctx.paint(role, text),
            None => text.to_string(),
        }
    };
    let value_w = |c: &MetaCell| c.width.unwrap_or_else(|| width(&c.value));
    let mut i = 0;
    while i < cells.len() {
        let a = &cells[i];
        let aw = LW + value_w(a);
        if !a.prepainted && aw + 3 <= COL2 && i + 1 < cells.len() {
            let b = &cells[i + 1];
            if !b.prepainted && COL2 + LW + value_w(b) <= avail {
                push(
                    &mut out,
                    format!(
                        "{}{}{}{}{}",
                        lab(a.label),
                        paint_val(a, &a.value),
                        " ".repeat(COL2 - aw),
                        lab(b.label),
                        paint_val(b, &b.value)
                    ),
                );
                i += 2;
                continue;
            }
        }
        if a.prepainted || a.width.is_some() || aw <= avail {
            push(
                &mut out,
                format!("{}{}", lab(a.label), paint_val(a, &a.value)),
            );
        } else {
            let vw = avail.saturating_sub(LW).max(10);
            for (j, line) in wrap_words(&a.value, vw).iter().enumerate() {
                if j == 0 {
                    push(&mut out, format!("{}{}", lab(a.label), paint_val(a, line)));
                } else {
                    push(
                        &mut out,
                        format!("{}{}", " ".repeat(LW), paint_val(a, line)),
                    );
                }
            }
        }
        i += 1;
    }

    for g in &gits {
        let vw = avail.saturating_sub(LW).max(10);
        for (j, line) in wrap_words(g, vw).iter().enumerate() {
            let label = if j == 0 { lab("git") } else { " ".repeat(LW) };
            push(&mut out, format!("{label}{line}"));
        }
    }

    if !checks.is_empty() {
        push(&mut out, String::new());
        let cw = avail.saturating_sub(4 + numbers.0 + 1).max(10);
        let mut at = 0;
        for (mark, body) in &checks {
            let evidence = mark.trim().is_empty();
            let lead = numbers.lead(mark, &mut at);
            let lines = body.split('\n').flat_map(|l| {
                let w = wrap_words(l, cw);
                if w.is_empty() {
                    vec![String::new()]
                } else {
                    w
                }
            });
            for (j, line) in lines.enumerate() {
                if j == 0 && !evidence {
                    let role = match *mark {
                        "[x]" => "ok",
                        "[!]" => "danger",
                        _ => "muted",
                    };
                    push(&mut out, format!("{lead}{} {line}", ctx.paint(role, mark)));
                } else {
                    push(&mut out, format!("{}    {line}", " ".repeat(numbers.0 + 1)));
                }
            }
        }
    }

    if !annotations.is_empty() {
        push(&mut out, String::new());
        let base = annotation_base(result);
        let mw = format!("[{}]", base + annotations.len()).len();
        let aw = avail.saturating_sub(mw + 1).max(10);
        for (i, body) in annotations.iter().enumerate() {
            let marker = format!("{:<mw$}", format!("[{}]", base + i + 1));
            let mut first = true;
            for src_line in body.split('\n') {
                if src_line.is_empty() {
                    push(&mut out, String::new());
                    first = false;
                    continue;
                }
                for line in wrap_words(src_line, aw) {
                    if first {
                        push(
                            &mut out,
                            format!("{} {line}", ctx.paint("card.label", &marker)),
                        );
                        first = false;
                    } else {
                        push(&mut out, format!("{} {line}", " ".repeat(mw)));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
