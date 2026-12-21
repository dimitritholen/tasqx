//! The table of contents: every topic and command, and how to open one.

use super::prose::truncate_prose;
use super::{heading, title, INDENT, TEXT_FLOOR};
use crate::columns::{self, Column, GAP};
use crate::docs::cmddoc::{self, Topic};
use crate::render::{pad, width};
use crate::theme::Ctx;

pub(super) fn toc(ctx: &Ctx) -> String {
    let topics: Vec<(&str, &str)> = Topic::ALL.iter().map(|t| (t.slug(), t.title())).collect();
    let commands: Vec<(&str, &str)> = cmddoc::COMMAND_REF
        .iter()
        .map(|d| (d.verb, d.summary))
        .collect();
    let mut s = title(ctx, "TASQX MANUAL");
    for (group, rows) in [("TOPICS", &topics), ("COMMANDS", &commands)] {
        // Each group is fitted on its own. The name is what `tasqx manual
        // <name>` takes, so it never gives way: cut, it names a different
        // page. The description takes an ellipsis before its row would wrap
        // (D120(c)), and only then (rule 2): fitted across both groups,
        // `getting-started` widened the command column and cut summaries a
        // 60-column terminal had room for. The whole of a description is one
        // `tasqx manual <name>` away.
        //
        // No paint on a row: `mono` draws `accent` as plain bold, so names in
        // `accent` weighed as much as the heading over them.
        let name_w = rows.iter().map(|(n, _)| width(n)).max().unwrap_or(0);
        let text_w = rows.iter().map(|(_, d)| width(d)).max().unwrap_or(0);
        let w = columns::fit(
            &[Column::fixed(name_w), Column::shrinks(text_w, TEXT_FLOOR)],
            ctx.cols.saturating_sub(INDENT),
        );
        s.push('\n');
        s.push_str(&heading(ctx, group));
        for (name, text) in rows.iter() {
            s.push_str(&format!(
                "{}{}{}{}\n",
                " ".repeat(INDENT),
                pad(name, w[0]),
                " ".repeat(GAP),
                truncate_prose(text, w[1], ctx.caps.unicode),
            ));
        }
    }
    // The footer: a label and the command it names. The command is copied, so
    // it stays whole; where both do not fit on one line, each command goes
    // under its label.
    let footer = [
        ("Jump to a topic or command:", "tasqx manual <name>"),
        ("Full browser guide:", "tasqx docs"),
    ];
    let label_w = footer.iter().map(|(l, _)| width(l)).max().unwrap_or(0) + GAP;
    let lead = width(ctx.arrow()) + 1;
    let side_by_side = footer
        .iter()
        .all(|(_, cmd)| lead + label_w + width(cmd) <= ctx.cols);
    s.push('\n');
    for (label, cmd) in footer {
        if side_by_side {
            s.push_str(&format!("{} {}{cmd}\n", ctx.arrow(), pad(label, label_w)));
        } else {
            s.push_str(&format!(
                "{} {label}\n{}{cmd}\n",
                ctx.arrow(),
                " ".repeat(lead)
            ));
        }
    }
    s
}
