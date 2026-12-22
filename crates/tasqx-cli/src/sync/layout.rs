//! How the setup dialogue lays its parts out for the width it has. Every part
//! ends in a blank line, so the next one needs none above it.

use crate::render::{width, wrap_words};
use crate::theme::Ctx;

/// A key, what it does, and a detail.
pub(super) type Row<'a> = (String, &'a str, String);

pub(super) fn heading(ctx: &Ctx, text: &str) -> String {
    painted(ctx, "header", text) + "\n"
}

/// `text` in one style, wrapped, without the blank line.
pub(super) fn painted(ctx: &Ctx, style: &str, text: &str) -> String {
    let lines = wrap_words(text, ctx.cols).into_iter();
    lines
        .map(|line| format!("{}\n", ctx.paint(style, &line)))
        .collect()
}

pub(super) fn prose(ctx: &Ctx, text: &str) -> String {
    let lines = wrap_words(text, room(ctx)).into_iter();
    lines.map(|line| format!("  {line}\n")).collect::<String>() + "\n"
}

/// `text` set apart, as the thing the part is about.
pub(super) fn strong(ctx: &Ctx, text: &str) -> String {
    let lines = wrap_words(text, room(ctx)).into_iter();
    let line = |line: String| format!("  {}\n", ctx.paint("card.strong", &line));
    lines.map(line).collect::<String>() + "\n"
}

fn room(ctx: &Ctx) -> usize {
    ctx.cols.saturating_sub(2)
}

/// The detail goes under its row in all of them when one does not fit beside
/// it: a path is never cut.
pub(super) fn rows(ctx: &Ctx, rows: &[Row]) -> String {
    const KEY: usize = 9;
    let name = rows.iter().map(|r| width(r.1)).max().unwrap_or(0);
    let detail = rows.iter().map(|r| width(&r.2)).max().unwrap_or(0);
    let beside = KEY + name + 2 + detail <= ctx.cols;
    let mut out = String::new();
    for (key, what, more) in rows {
        let pad = " ".repeat(KEY.saturating_sub(2 + width(key)));
        out.push_str(&format!("  {}{pad}{what}", ctx.paint("accent", key)));
        if !more.is_empty() {
            let gap = if beside {
                " ".repeat(name - width(what) + 2)
            } else {
                format!("\n{}", " ".repeat(KEY))
            };
            out.push_str(&gap);
            out.push_str(&ctx.paint("muted", more));
        }
        out.push('\n');
    }
    out + "\n"
}

/// A row without a detail.
pub(super) fn row<'a>(key: &str, what: &'a str) -> Row<'a> {
    (key.to_string(), what, String::new())
}
