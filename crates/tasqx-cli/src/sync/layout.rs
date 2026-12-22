//! How the setup dialogue lays its parts out for the width it has. Every part
//! ends in a blank line, so the next one needs none above it.

use crate::render::{width, wrap_words};
use crate::theme::Ctx;

/// A key and what it does.
pub(super) struct Row<'a> {
    key: String,
    what: &'a str,
    detail: String,
    /// What stands out behind the detail.
    mark: &'static str,
}

impl<'a> Row<'a> {
    pub(super) fn with(key: impl Into<String>, what: &'a str, detail: impl Into<String>) -> Self {
        Row {
            key: key.into(),
            what,
            detail: detail.into(),
            mark: "",
        }
    }

    pub(super) fn marked(self, mark: &'static str) -> Self {
        Row { mark, ..self }
    }
}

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
    let name = rows.iter().map(|r| width(r.what)).max().unwrap_or(0);
    let detail = |r: &Row| width(&r.detail) + width(r.mark);
    let detail = rows.iter().map(detail).max().unwrap_or(0);
    let beside = KEY + name + 2 + detail <= ctx.cols;
    let mut out = String::new();
    for Row {
        key,
        what,
        detail,
        mark,
    } in rows
    {
        let pad = " ".repeat(KEY.saturating_sub(2 + width(key)));
        out.push_str(&format!("  {}{pad}{what}", ctx.paint("accent", key)));
        if !detail.is_empty() {
            let gap = if beside {
                " ".repeat(name - width(what) + 2)
            } else {
                format!("\n{}", " ".repeat(KEY))
            };
            out.push_str(&gap);
            out.push_str(&ctx.paint("muted", detail));
            out.push_str(&ctx.paint("card.strong", mark));
        }
        out.push('\n');
    }
    out + "\n"
}

/// Settings, each with its label. A value is never cut or wrapped.
pub(super) fn values(ctx: &Ctx, values: &[(&str, String)]) -> String {
    let label = values.iter().map(|v| width(v.0)).max().unwrap_or(0);
    let line = |(name, value): &(&str, String)| {
        let pad = " ".repeat(label - width(name) + 2);
        let value = ctx.paint("card.strong", value);
        format!("  {}{pad}{value}\n", ctx.paint("muted", name))
    };
    values.iter().map(line).collect::<String>() + "\n"
}

/// A row without a detail.
pub(super) fn row<'a>(key: &str, what: &'a str) -> Row<'a> {
    Row::with(key, what, "")
}
