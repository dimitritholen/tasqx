//! The rows a task detail names: one walk for both layouts.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::detail::status::{status_cell, status_is_unrecognized};
use crate::render::detail::values::{duration_value, instant_value};
use crate::render::{s, san, san_multiline, token_figures};
use crate::theme::Ctx;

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
    pub(super) label: &'static str,
    pub(super) field: DetailField,
    pub(super) value: String,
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
pub(super) fn annotation_base(result: &Value) -> usize {
    let n = |k: &str| result.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let on_page = result
        .get("annotations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    n("annotations_total").saturating_sub(n("annotations_offset") + on_page)
}

pub(crate) fn detail_rows(ctx: &Ctx, result: &Value, now: Timestamp) -> Vec<DetailRow> {
    // `detail.time_format` (D49's "on the one retreat", now reaching `show` —
    // see `Ctx::with_time_format`), read through the same pure formatters
    // `tasqx_get_task` uses, so `PT4H` becomes `4h` and an ISO instant becomes
    // `Thu 10 Sep` / `in 2 days` identically on both surfaces. Only the
    // *values* converge here; the layout stays each renderer's own (D78's rail
    // card is untouched by this).
    // D132: every clock on this screen is UTC, and the first one that shows a
    // clock says so — once, after the clock, not on every cell. `iso` prints
    // the stored `…Z`, which already says it, and a card with no clock on it
    // has nothing to mark.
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

    // D122: a running task says so in its status, not on a `running` row of
    // its own beside `status active`, which said the same thing twice. Since
    // D166 `tracked` includes the open interval, and the moment it started
    // rides on the status: that is what tells "running" from "done running".
    let mut status = status_cell(ctx, result);
    if !s(result, "active_since").is_empty() && !status_is_unrecognized(result) {
        status = format!("{status} · since {}", fmt_i(&s(result, "active_since")));
    }
    row("status", DetailField::Status, status);
    // D236: a live claim names its holder and when the lease runs out. The core
    // answers null for an expired one, so a row here is always a live claim.
    if !s(result, "claimed_by").is_empty() {
        let mut claimed = san(&s(result, "claimed_by"));
        if !s(result, "claim_expires").is_empty() {
            claimed = format!("{claimed} · until {}", fmt_i(&s(result, "claim_expires")));
        }
        row("claimed", DetailField::Plain, claimed);
    }
    // D122: blocked is a line only when it is true, and it names what blocks
    // the task. It used to be `blocked true` beside `depends_on #51`, two rows
    // for one fact, and `blocked false` on every other task, which is noise.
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
            // An older core, or a caller that trimmed the field: the edge is
            // still in `depends_on`.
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
    // D122 (rule 5): priority sits in the urgency cell it modifies, as in
    // `list`, rather than on a row of its own describing a number two rows
    // away.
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
        // D170: a spawn names the occurrence it came from.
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
    // Conditional for the reason `tracked` is: only a closed task HAS a
    // completion moment, and an empty `completed` row on every pending task is
    // noise. It was stored, returned by `task.get` and rendered by `done` — the
    // one surface that scrolls away — so the detail view, whose whole job is
    // showing a task's fields, was the only place the moment could be looked up
    // later and the only place it did not appear.
    if !s(result, "completed").is_empty() {
        row(
            "completed",
            DetailField::Plain,
            fmt_i(&s(result, "completed")),
        );
    }
    // Conditional, unlike `blocked`: every task has a blocked answer worth
    // reading, but "tracked PT0S" on the many tasks that were never timed is
    // noise on the detail of every one of them. Shown from the first tracked
    // second onward, which is when the number starts meaning something.
    let tracked = s(result, "tracked");
    if !tracked.is_empty() && tracked != "PT0S" {
        // D166: the net of the `adjust` corrections inside the total, signed.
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
            // `+tag`, matching `list`'s table and its own filter grammar — see
            // the `tags:` field comment on `TaskRow` (#228.16).
            let names: Vec<String> = tags
                .iter()
                .filter_map(Value::as_str)
                .map(|t| format!("+{}", san(t)))
                .collect();
            row("tags", DetailField::Tags, names.join(" "));
        }
    }
    // Only while the task is not blocked: a blocked task's `blocked` line
    // already names what it waits on, and the edges to finished tasks no
    // longer stop anything.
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
    // The reverse edge (tasqx audit #159): `depends_on` names what blocks
    // this task, `blocks` names what THIS task blocks. Conditional like its
    // sibling above — a leaf that blocks nothing is the common case and an
    // empty row on every one of them would be noise.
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
    // D139: the gauge, and only when a threshold was set — `fresh_tokens`
    // alone is a number with nothing to read it against, and the TOKENS row
    // below already says what was spent. Sits above `created` for the reason
    // `tracked` sits where it does: it is a fact about the work, not about the
    // row's bookkeeping.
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
    // Always rendered, unconditionally — the same rule D49 states for
    // `tasqx_get_task`: `status`, `priority`, `project`, `created`, `modified`
    // and `_rev` are never the noisy zero a reader would want hidden, and
    // `_rev` in particular is the value `--expected-rev` needs, which used to
    // force a `--json` round trip just to read it back (audit #188).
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
    // D39: AI token spend renders here or it is data nobody reported.
    // Conditional like `tracked`: most tasks never get a measurement, and four
    // zeroes on every one of them is noise. Totals, not per-measurement rows —
    // the detail view answers "what did this task cost", and `--json` carries
    // the individual measurements for anyone who needs them.
    if let Some(tokens) = result.get("tokens").and_then(Value::as_array) {
        if !tokens.is_empty() {
            let sum = |key: &str| -> u64 {
                tokens
                    .iter()
                    .filter_map(|m| m.get(key).and_then(Value::as_u64))
                    .fold(0u64, u64::saturating_add)
            };
            // #217: the sum above blends every measurement's counts together
            // with no way back to which row contributed what, so the WORST
            // confidence across them is appended — the one fact a reader
            // needs to know before budgeting against this total. Silent when
            // every measurement is `high`: a marker on the common case would
            // train the reader to stop noticing it.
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
    // D239: where the work went — the branch, the PR, the merge commit.
    for line in tasqx_core::markdown::git_ref_lines(result) {
        row("git", DetailField::Git, san(&line));
    }
    // D138: the criteria, above the annotations and below the facts — each on
    // its own line with the state as a marker, and its evidence indented under
    // it, because a citation is only meaningful beside the claim it supports.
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
            // #76.2: `san` neutralises a stray `\n` into a space because most
            // fields it guards (title, source, a search snippet) are meant to
            // be ONE line, and a newline in them is itself part of the hazard
            // (see `san`'s doc). An annotation body is not one of those — it
            // round-trips `\n` through storage and `task.get` intact, and
            // holds markdown a human wrote on purpose (headers, lists,
            // tables) — so it wants `san_multiline`, exactly the swap #195
            // already made for `memory show`.
            row(
                "·",
                DetailField::Annotation,
                san_multiline(a.get("body").and_then(Value::as_str).unwrap_or("")),
            );
        }
    }
    rows
}
