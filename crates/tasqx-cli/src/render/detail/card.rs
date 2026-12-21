//! The `show` card.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::filter::overdue_at;

use crate::render::detail::rows::{annotation_base, detail_rows, DetailField};
use crate::render::detail::status::{rail_role, status_is_unrecognized};
use crate::render::detail::values::CheckNumbers;
use crate::render::detail::wrap::wrap_words;
use crate::render::{field_ts, s, status_is_open, urgency_meter, urgency_scale, width};
use crate::theme::Ctx;

// ============================================================================
// The task card (D76)
// ============================================================================
//
// The interactive body of `show` (the write echoes, `add`'s among them, are
// built in `echo`, D126). Gated on
// `caps.unicode` — true exactly when stdout is a VT-capable terminal — so
// every piped, dumb-terminal and legacy-console caller keeps the byte-stable
// plain rendering above, and a script diffing two runs sees what it always
// saw. Output-only formatting, so stdout alone decides; the dashboard demands
// stdin too because it reads keys, and that stricter gate must not be copied
// here. Tones come from the `card.*` roles — see `theme::builtin` for why
// they are deliberately achromatic in every built-in.

// The `show` card: the status-colored left rail (the C variant that
// superseded the D76 ledger — D78). One loud signal per card — the rail
// down the left edge, keyed by [`rail_role`] — with everything inside it
// quiet.

pub(crate) fn task_detail_card(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    // The label column: "depends_on" (the widest label) plus a two-cell gap.
    const LW: usize = 12;
    // Where the second column of a paired line starts.
    const COL2: usize = 30;
    let rail = ctx.paint(rail_role(result), "▌");
    // Everything renders inside the rail's two-cell gutter.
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

    // Title block: `#N` in gray, the title strong and WRAPPED — the ledger
    // let a long title run past the terminal edge.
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

    // The same row set the plain layout renders — the facts and their
    // conditions live in `detail_rows`, once. The card only re-maps emphasis
    // and geometry: short facts pair two to a line, long values wrap with a
    // hanging indent, annotations become their own block below.
    struct MetaCell {
        label: &'static str,
        value: String,
        role: Option<&'static str>,
        // The one pre-painted value (an unrecognized status arrives from
        // `status_cell` with its warn SGR already applied), whose width
        // cannot be measured — it is emitted alone and never wrapped.
        prepainted: bool,
        // A value painted here whose width is known from its plain form (the
        // urgency cell), so it can still pair with a neighbour.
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
            // #714: a check is a sentence, not a fact — through the pairing
            // below it landed beside `rev`, and short ones filled the left
            // column. Its own block under the facts, like the notes.
            DetailField::Check => {
                checks.push((r.label, r.value));
                continue;
            }
            DetailField::Git => {
                gits.push(r.value);
                continue;
            }
            // D122: the one fact that stops the reader working opens the
            // card, under the title, in the rail's own colour: `⊘ blocked by
            // #51 · <title>`. A row among the others was the same fact at the
            // same weight as `created`.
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
            // D122: `list`'s urgency cell, priority letter and gauge
            // included, so a task reads the same on both screens. Painted
            // here and measured from the plain value, whose width it shares
            // once the gauge's cells are added.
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
            // An open task past its deadline reads in `overdue`, as its row
            // does in `list`: the same fact in the same colour on both.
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
        // Pair two short facts on one line when both fit their columns.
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
            // A value wider than the line wraps under itself — wrapped, not
            // truncated, because the value is the user's own text.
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

    // D239: one ref a line, under the facts, wrapped under itself.
    for g in &gits {
        let vw = avail.saturating_sub(LW).max(10);
        for (j, line) in wrap_words(g, vw).iter().enumerate() {
            let label = if j == 0 { lab("git") } else { " ".repeat(LW) };
            push(&mut out, format!("{label}{line}"));
        }
    }

    // D138: one criterion per line, the marker painted as the plain layout
    // paints it, a long one wrapped under itself and its evidence under it.
    if !checks.is_empty() {
        push(&mut out, String::new());
        let cw = avail.saturating_sub(4 + numbers.0 + 1).max(10);
        let mut at = 0;
        for (mark, body) in &checks {
            let evidence = mark.trim().is_empty();
            let lead = numbers.lead(mark, &mut at);
            // Each source line wraps on its own, as the plain layout keeps
            // them, and an empty one is still a row so its marker shows.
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

    // Annotations: the content-rich block the ledger rendered as one
    // unwrapped line each. A blank rail line above, `·` markers, a two-cell
    // hanging indent, wrapped at the terminal width.
    if !annotations.is_empty() {
        push(&mut out, String::new());
        let base = annotation_base(result);
        // The widest marker sets the hanging indent, so a page that crosses
        // 9 -> 10 keeps its text in one column.
        let mw = format!("[{}]", base + annotations.len()).len();
        let aw = avail.saturating_sub(mw + 1).max(10);
        for (i, body) in annotations.iter().enumerate() {
            let marker = format!("{:<mw$}", format!("[{}]", base + i + 1));
            // #76.2: `wrap_words` reflows on `str::split_whitespace`, which
            // reads a `\n` as just another space — so a markdown annotation
            // (headers, a table, a list) came out as one run-on paragraph,
            // its line breaks gone. Each of the AUTHOR'S OWN lines is now
            // wrapped on its own; only a line too wide for the terminal still
            // gets `wrap_words`'s reflow, and a blank line (a paragraph
            // break) still prints as one.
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
