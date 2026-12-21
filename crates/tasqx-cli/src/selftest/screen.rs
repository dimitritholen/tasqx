//! What `tasqx mcp selftest` prints: one row per client, then per client only
//! what the row cannot say (docs/maintainers/terminal-style.md).

use std::collections::BTreeMap;

use serde_json::Value;

use super::text;
use crate::columns::{self, Column, GAP};
use crate::render::{pad, san, width, wrap_words};
use crate::theme::Ctx;

/// A narrow terminal gives columns up from the right.
const HEADS: [&str; 6] = [
    "CLIENT",
    "RESULT",
    "SCHEMAS",
    "LOOP",
    "INSTRUCTIONS",
    "TESTED",
];

/// How many refused spots one client's block names before it counts the rest.
const SHOWN: usize = 5;

/// A line about one client, with the theme role it is painted in.
type Remark = (&'static str, String);

fn role_of(word: &str) -> &'static str {
    match word {
        "pass" | "accepted" | "expected" => "ok",
        "fail" | "rejected" | "missing" | "cut" => "danger",
        "unknown" | "never" => "warn",
        _ => "muted",
    }
}

pub(super) fn render(ctx: &Ctx, reports: &[Value]) -> String {
    let mut out = format!("{}\n\n{}", summary(ctx, reports), table(ctx, reports));
    for r in reports {
        out.push_str(&format!("\n{}\n", ctx.paint("header", &text(&r["label"]))));
        for (role, remark) in remarks(r) {
            let lines = wrap_words(&san(&remark), ctx.cols.saturating_sub(4));
            for (n, line) in lines.iter().enumerate() {
                let indent = if n == 0 { "  " } else { "    " };
                out.push_str(&format!("{indent}{}\n", ctx.paint(role, line)));
            }
        }
    }
    out.push('\n');
    let limits = "A smoke test: which keywords a schema uses is checked, their values are not.";
    for line in wrap_words(limits, ctx.cols) {
        out.push_str(&format!("{}\n", ctx.paint("muted", &line)));
    }
    // The command stays on one line, so it can be copied at any width.
    let (what, command) = ("Rules, sources and test runs:", "tasqx --json mcp selftest");
    let fits = width(what) + 1 + width(command) <= ctx.cols;
    let sep = if fits { " " } else { "\n  " };
    let (what, command) = (ctx.paint("muted", what), ctx.paint("muted", command));
    out.push_str(&format!("{what}{sep}{command}\n"));
    out
}

fn summary(ctx: &Ctx, reports: &[Value]) -> String {
    let mut facts = Vec::new();
    for (result, said) in [
        ("fail", "failed"),
        ("pass", "passed"),
        ("unknown", "unknown"),
    ] {
        let count = reports.iter().filter(|r| r["result"] == result).count();
        if count > 0 {
            facts.push(ctx.paint(role_of(result), &format!("{count} {said}")));
        }
    }
    facts.join(&format!(" {} ", ctx.paint("muted", ctx.mid())))
}

fn row(r: &Value) -> [String; 6] {
    [
        text(&r["label"]),
        text(&r["result"]),
        text(&r["schema"]["result"]),
        text(&r["loop"]["result"]),
        text(&r["instructions"]["reach"]),
        match &r["tested"] {
            Value::Null => "never".to_string(),
            t => text(&t["date"]),
        },
    ]
}

fn table(ctx: &Ctx, reports: &[Value]) -> String {
    let rows: Vec<[String; 6]> = reports.iter().map(row).collect();
    let column = |i: usize| {
        let widest = rows.iter().map(|r| width(&r[i])).max().unwrap_or(0);
        let w = widest.max(width(HEADS[i]));
        if i < 2 {
            Column::fixed(w)
        } else {
            Column::drops(w, w)
        }
    };
    let cols: Vec<Column> = (0..HEADS.len()).map(column).collect();
    let w = columns::fit(&cols, ctx.cols);
    let kept: Vec<usize> = (0..HEADS.len()).filter(|&i| w[i] > 0).collect();
    let gap = " ".repeat(GAP);
    let heads: Vec<String> = kept.iter().map(|&i| pad(HEADS[i], w[i])).collect();
    let mut out = ctx.paint("table.label", heads.join(&gap).trim_end());
    out.push('\n');
    for row in &rows {
        for &i in &kept {
            if i > 0 {
                out.push_str(&gap);
                out.push_str(&ctx.paint(role_of(&row[i]), &row[i]));
            } else {
                out.push_str(&row[i]);
            }
            // The last cell is not padded: trailing blanks could wrap.
            if Some(&i) != kept.last() {
                out.push_str(&" ".repeat(w[i] - width(&row[i])));
            }
        }
        out.push('\n');
    }
    out
}

/// What the table cannot say about one client, worst first.
fn remarks(r: &Value) -> Vec<Remark> {
    let mut said = rejections(r);
    said.extend(broken_loop(r));
    // Without a tool list the server never got far enough to judge the rest.
    if r["roster"]["tools"] != 0 {
        said.extend(keywords(r));
        let size = &r["roster"];
        let size = format!(
            "Tool list: {} tools, {} bytes, about {} tokens.",
            size["tools"], size["bytes"], size["tokens_estimated"]
        );
        said.push(("muted", size));
    }
    said.extend(instructions(r));
    if let Some(version) = r["tested"]["version"].as_str() {
        said.push(("muted", format!("Tested with version {version}.")));
    }
    said
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn rejections(r: &Value) -> Vec<Remark> {
    let rejected = &r["schema"]["rejected"];
    let place = |f: &Value| format!("{} {}", text(&f["tool"]), text(&f["path"]));
    let mut said: Vec<Remark> = list(rejected)
        .take(SHOWN)
        .map(|f| {
            let (at, keyword, why) = (place(f), text(&f["keyword"]), text(&f["why"]));
            (
                "danger",
                format!("Rejects {} ({keyword}): {why}.", at.trim()),
            )
        })
        .collect();
    let more = list(rejected).count().saturating_sub(SHOWN);
    if more > 0 {
        said.push(("danger", format!("Rejects {more} more, listed in --json.")));
    }
    said
}

fn broken_loop(r: &Value) -> Option<Remark> {
    let failed = list(&r["loop"]["steps"]).find(|s| s["result"] == "fail")?;
    let (step, why) = (text(&failed["step"]), text(&failed["error"]));
    Some(("danger", format!("Loop stopped at {step}: {why}")))
}

fn keywords(r: &Value) -> Vec<Remark> {
    let by_note = |found: &Value| {
        let mut notes: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for f in list(found) {
            let named = notes.entry(text(&f["note"])).or_default();
            named.push(text(&f["keyword"]));
        }
        notes
    };
    let line = |(note, names): (String, Vec<String>)| format!("{}: {note}.", names.join(", "));
    let changed = by_note(&r["schema"]["changed"]).into_iter().map(line);
    let unknown = by_note(&r["schema"]["unknown"]).into_iter().map(line);
    changed
        .map(|said| ("muted", said))
        .chain(unknown.map(|said| ("warn", said)))
        .collect()
}

fn instructions(r: &Value) -> Option<Remark> {
    let i = &r["instructions"];
    let note = text(&i["note"]);
    Some(match i["reach"].as_str()? {
        // A run that never connected has said so already.
        "missing" if r["loop"]["steps"][0]["step"] == "connect" => return None,
        "missing" => (
            "danger",
            "Instructions: the server sent none that name the tools of the loop.".to_string(),
        ),
        "cut" => (
            "danger",
            format!(
                "Instructions: the tools of the loop are named after the {} characters it keeps by default.",
                i["limit_chars"]
            ),
        ),
        "expected" => (
            "muted",
            format!("Instructions: expected to reach the model, {note}."),
        ),
        _ => ("warn", format!("Instructions: {note}.")),
    })
}
