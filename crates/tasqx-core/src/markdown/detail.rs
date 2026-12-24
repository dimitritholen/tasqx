//! The table view of one task.

use serde_json::Value;

use super::annotations::annotations;
use super::card_text::sanitize;
use super::cells::{array_of, opt_row, priority_cell, row, status_cell, str_of};
use super::time::{fmt_duration, fmt_instant, fmt_stamp, DetailOpts};

/// Render one `task.get` result as markdown.
///
/// Never panics and never returns an empty string: a `get_task` that broke on
/// presentation would be strictly worse than the plain JSON it replaces. Every
/// field is read tolerantly — a missing or mistyped one costs its row, nothing
/// more.
pub fn task_detail(result: &Value, opts: &DetailOpts) -> String {
    let mut out = String::new();
    let sid = result.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let title = str_of(result, "title");
    out.push_str(&format!("## #{sid} · {title}\n\n"));

    out.push_str("| | |\n|---|---|\n");
    row(&mut out, "status", &status_cell(result));
    row(&mut out, "priority", &priority_cell(result));
    row(&mut out, "project", &str_of(result, "project"));

    if let Some(tags) = result.get("tags").and_then(Value::as_array) {
        let names: Vec<&str> = tags.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            row(&mut out, "tags", &names.join(", "));
        }
    }
    opt_row(&mut out, result, "estimate", "estimate", opts, fmt_duration);
    if let Some(v) = result
        .get("tracked")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        let mut cell = fmt_duration(v, opts);
        if let Some(adj) = adjustment(result, |v| fmt_duration(v, opts)) {
            cell.push_str(&format!(" (adjusted {adj})"));
        }
        row(&mut out, "tracked", &cell);
    }
    for (key, label) in [
        ("due", "due"),
        ("scheduled", "scheduled"),
        ("wait", "wait"),
        ("remind", "remind"),
    ] {
        opt_row(&mut out, result, key, label, opts, fmt_instant);
    }
    if let Some(r) = result.get("recurrence").and_then(Value::as_str) {
        if !r.is_empty() {
            // D170: a spawn names the occurrence it came from.
            match result.get("spawned_from").and_then(Value::as_i64) {
                Some(from) => row(&mut out, "recurrence", &format!("{r} from #{from}")),
                None => row(&mut out, "recurrence", r),
            }
        }
    }
    for (key, label) in [("active_since", "active since"), ("completed", "completed")] {
        opt_row(&mut out, result, key, label, opts, fmt_stamp);
    }
    // D236: who holds the live claim, and until when. Both null otherwise.
    if let Some(by) = result.get("claimed_by").and_then(Value::as_str) {
        row(&mut out, "claimed by", by);
        opt_row(
            &mut out,
            result,
            "claim_expires",
            "claim expires",
            opts,
            fmt_stamp,
        );
    }
    // Only when true: "not blocked" is the norm, and a `no` on every task is
    // noise that pushes the rows a reader wants further down.
    if result.get("blocked").and_then(Value::as_bool) == Some(true) {
        row(&mut out, "blocked", "yes");
    }
    if let Some(deps) = result.get("depends_on").and_then(Value::as_array) {
        let refs: Vec<String> = deps
            .iter()
            .filter_map(Value::as_i64)
            .map(|n| format!("#{n}"))
            .collect();
        if !refs.is_empty() {
            row(&mut out, "depends on", &refs.join(", "));
        }
    }
    // The reverse edge (tasqx audit #159): what THIS task blocks, mirroring
    // `depends_on` above. Same "only when non-empty" rule — a leaf naming
    // nothing here is the common case.
    if let Some(blocks) = result.get("blocks").and_then(Value::as_array) {
        let refs: Vec<String> = blocks
            .iter()
            .filter_map(Value::as_i64)
            .map(|n| format!("#{n}"))
            .collect();
        if !refs.is_empty() {
            row(&mut out, "blocks", &refs.join(", "));
        }
    }

    row(
        &mut out,
        "created",
        &fmt_stamp(&str_of(result, "created"), opts),
    );
    row(
        &mut out,
        "modified",
        &fmt_stamp(&str_of(result, "modified"), opts),
    );
    // D139: the gauge, and only when a threshold was set. `fresh_tokens` on
    // its own is a number with nothing to read it against, and the four
    // buckets below already say what was spent — so an unbudgeted task gets no
    // row rather than a row saying nothing.
    if let Some(budget) = result.get("budget_tokens").and_then(Value::as_i64) {
        let fresh = result
            .get("fresh_tokens")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let over = result.get("over").and_then(Value::as_bool).unwrap_or(false);
        row(
            &mut out,
            "budget",
            &format!(
                "{fresh} / {budget} fresh tokens{}",
                if over { " — over" } else { "" }
            ),
        );
    }
    let rev = result.get("_rev").and_then(Value::as_i64).unwrap_or(0);
    row(&mut out, "rev", &rev.to_string());

    checks(&mut out, result);
    git_refs(&mut out, result);
    tokens(&mut out, result);
    annotations(&mut out, result, opts);

    out
}

/// D239: the branch, PR and merge commit `git.event` recorded, one per line.
/// Only rendered when there is at least one, the rule [`checks`] follows.
fn git_refs(out: &mut String, result: &Value) {
    let lines = git_ref_lines(result);
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!("\n### Git ({})\n\n", lines.len()));
    for line in lines {
        out.push_str(&format!("- {line}\n"));
    }
}

/// `branch task/7-x · open`, `pr <url> · merged`, `commit abc1234`: a commit
/// only exists once merged, so its state says nothing.
pub fn git_ref_lines(task: &Value) -> Vec<String> {
    array_of(task, "git_refs")
        .iter()
        .map(|g| {
            let (kind, r) = (str_of(g, "kind"), sanitize(&str_of(g, "ref")));
            match kind.as_str() {
                "commit" => format!("commit {r}"),
                _ => format!("{kind} {r} · {}", str_of(g, "state")),
            }
        })
        .collect()
}

/// D138's acceptance criteria, as a checklist. Only rendered when there is at
/// least one — an "Acceptance (0)" heading on every task without criteria is a
/// heading that teaches nothing, the same rule [`tokens`] below follows.
///
/// The marker carries the state and the evidence sits under its criterion,
/// because the citation is only meaningful beside the claim it supports.
fn checks(out: &mut String, result: &Value) {
    let Some(rows) = result.get("checks").and_then(Value::as_array) else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    out.push_str(&format!("\n### Acceptance ({})\n\n", rows.len()));
    for c in rows {
        let mark = match str_of(c, "state").as_str() {
            "passed" => "x",
            "failed" => "!",
            _ => " ",
        };
        out.push_str(&format!("- [{mark}] {}\n", str_of(c, "body")));
        let evidence = str_of(c, "evidence");
        if !evidence.is_empty() {
            for line in evidence.lines() {
                out.push_str(&format!("  > {line}\n"));
            }
        }
    }
}

/// Measurements as a table. Only rendered when there is at least one: a
/// "Tokens (0)" heading on every unmeasured task is a heading that teaches
/// nothing.
///
/// The four buckets are NEVER summed into one number here. They are priced
/// differently and a single total silently misprices the mix — the design's
/// first rule, and the reason the table has four columns rather than one.
fn tokens(out: &mut String, result: &Value) {
    let Some(rows) = result.get("tokens").and_then(Value::as_array) else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    // D167: the unsplit column only when some row carries one, so a task
    // measured the ordinary way reads exactly as it did.
    let unsplit = |m: &Value| m.get("total_tokens").and_then(Value::as_i64).unwrap_or(0);
    let any_unsplit = rows.iter().any(|m| unsplit(m) != 0);
    out.push_str(&format!("\n### Tokens ({})\n\n", rows.len()));
    if any_unsplit {
        out.push_str(
            "| tool | in | out | cache read | cache write | total (unsplit) | source | confidence |\n",
        );
        out.push_str("|---|---:|---:|---:|---:|---:|---|---|\n");
    } else {
        out.push_str("| tool | in | out | cache read | cache write | source | confidence |\n");
        out.push_str("|---|---:|---:|---:|---:|---|---|\n");
    }
    for m in rows {
        let n = |k: &str| m.get(k).and_then(Value::as_i64).unwrap_or(0);
        let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let total_cell = if any_unsplit {
            format!(" {} |", unsplit(m))
        } else {
            String::new()
        };
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |{total_cell} {} | {} |\n",
            s("tool"),
            n("input_tokens"),
            n("output_tokens"),
            n("cache_read_tokens"),
            n("cache_creation_tokens"),
            s("source"),
            s("confidence"),
        ));
    }
}

/// The net `task.adjust_tracked` correction, signed and spelled by `fmt`
/// (`-2h`, `+PT30M`), or `None` when the task carries none (D166).
pub(super) fn adjustment(result: &Value, fmt: impl Fn(&str) -> String) -> Option<String> {
    let raw = result
        .get("tracked_adjustment")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty() && crate::datetime::duration_secs(a) != Some(0))?;
    Some(match raw.strip_prefix('-') {
        Some(magnitude) => format!("-{}", fmt(magnitude)),
        None => format!("+{}", fmt(raw)),
    })
}
