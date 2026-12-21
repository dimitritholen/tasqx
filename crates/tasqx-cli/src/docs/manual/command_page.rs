//! A command's page: its method, summary, usage, examples, notes and See also.

use super::prose::{follow_on, prose, wrap_prose};
use super::{heading, HANG, INDENT};
use crate::docs::cmddoc::CmdDoc;
use crate::render::{width, wrap_hanging, wrap_pieces};
use crate::theme::Ctx;

pub(super) fn command_section(ctx: &Ctx, d: &CmdDoc) -> String {
    command_section_after(ctx, d, &[])
}

/// A command's page under another page that has already offered `offered`,
/// so that its See also does not offer them a second time.
pub(super) fn command_section_after(ctx: &Ctx, d: &CmdDoc, offered: &[&str]) -> String {
    let mut s = ctx.paint("header", &format!("tasqx {}", d.verb));
    if !d.aliases.is_empty() {
        let aliases = format!("  (aliases: {})", d.aliases.join(", "));
        s.push_str(&ctx.paint("muted", &aliases));
    }
    s.push('\n');
    // `dashboard` answers from four methods, which ran past a narrow terminal.
    // They break between methods, each continuation starting `+ `, rather
    // than being cut: a cut list hides a method the page exists to name.
    let lead = "API method: ";
    let methods: Vec<String> = d
        .method
        .split(" + ")
        .enumerate()
        .map(|(i, m)| {
            if i == 0 {
                m.to_string()
            } else {
                format!("+ {m}")
            }
        })
        .collect();
    let pieces = methods.iter().map(|m| (" ", m.as_str()));
    for (i, line) in wrap_pieces(pieces, ctx.cols.saturating_sub(width(lead)))
        .iter()
        .enumerate()
    {
        let head = if i == 0 {
            lead.to_string()
        } else {
            " ".repeat(width(lead))
        };
        s.push_str(&ctx.paint("muted", &format!("{head}{line}")));
        s.push('\n');
    }
    s.push('\n');
    s.push_str(&prose(ctx, 0, d.summary));

    s.push('\n');
    s.push_str(&heading(ctx, "USAGE"));
    s.push_str(&usage(ctx, d.usage));

    s.push('\n');
    s.push_str(&heading(ctx, "EXAMPLES"));
    let lead = " ".repeat(INDENT);
    let marker = format!("{} ", ctx.mid());
    // The command is copied, so it prints whole whatever the width. The notes
    // go beside their commands when every one of them fits there, and under
    // every command when one does not: decided once for the block, because a
    // block with a note on either side reads as two layouts.
    let beside = d.examples.iter().all(|e| {
        e.note
            .filter(|n| !n.is_empty())
            .is_none_or(|n| INDENT + width(e.cmd) + HANG + width(&marker) + width(n) <= ctx.cols)
    });
    for e in d.examples {
        s.push_str(&format!("{lead}{}", e.cmd));
        let Some(note) = e.note.filter(|n| !n.is_empty()) else {
            s.push('\n');
            continue;
        };
        if beside {
            let gap = " ".repeat(HANG);
            s.push_str(&ctx.paint("muted", &format!("{gap}{marker}{note}")));
            s.push('\n');
            continue;
        }
        // Under the command, with a wrapped note hung under its own text
        // rather than under the marker.
        s.push('\n');
        let under = " ".repeat(INDENT + HANG);
        let width_left = ctx.cols.saturating_sub(INDENT + HANG + width(&marker));
        for (i, line) in wrap_prose(note, width_left).iter().enumerate() {
            let head = if i == 0 {
                marker.clone()
            } else {
                " ".repeat(width(&marker))
            };
            s.push_str(&under);
            s.push_str(&ctx.paint("muted", &format!("{head}{line}")));
            s.push('\n');
        }
    }

    // The notes are the page's prose, so they read at the foreground and
    // under a heading of their own; flush under EXAMPLES they read as more
    // examples. One paragraph each: wrapped, two notes set flush read as one.
    if !d.notes.is_empty() {
        s.push('\n');
        s.push_str(&heading(ctx, "NOTES"));
        for (i, note) in d.notes.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&prose(ctx, INDENT, note));
        }
    }
    let see_also: Vec<&str> = d
        .see_also
        .iter()
        .copied()
        .filter(|name| !offered.contains(name))
        .collect();
    if !see_also.is_empty() {
        s.push('\n');
        s.push_str(&follow_on(ctx, "See also:", &see_also));
    }
    s
}

/// A usage synopsis, whole on one line when it fits, and otherwise broken
/// between arguments with the rest hung under the first line.
fn usage(ctx: &Ctx, synopsis: &str) -> String {
    let lead = " ".repeat(INDENT);
    if INDENT + width(synopsis) <= ctx.cols {
        return format!("{lead}{synopsis}\n");
    }
    let hang = " ".repeat(INDENT + HANG);
    wrap_hanging(
        usage_pieces(synopsis),
        ctx.cols.saturating_sub(INDENT),
        ctx.cols.saturating_sub(INDENT + HANG),
    )
    .iter()
    .enumerate()
    .map(|(i, line)| format!("{}{line}\n", if i == 0 { &lead } else { &hang }))
    .collect()
}

/// Where a usage synopsis may break: at a space, or before a `|`, but never
/// inside an innermost bracket group, so `[--project p]` and `<title…>` stay
/// whole. A group holding other groups (`<add … |search …>`) may break inside,
/// between its alternatives and their arguments, or `memory`'s synopsis would
/// be one unbreakable piece of 260 cells.
///
/// Each piece carries what joins it to the one before, for
/// [`wrap_pieces`]: a space, or nothing before a `|`, which stays on the
/// piece it introduces.
pub(super) fn usage_pieces(synopsis: &str) -> Vec<(&'static str, &str)> {
    let bytes = synopsis.as_bytes();
    // The innermost group each byte sits in, and whether each group holds
    // another. Bytes, because every delimiter here is ASCII; a multi-byte
    // `…` never matches one.
    let mut compound: Vec<bool> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut inside: Vec<Option<usize>> = Vec::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'[' | b'<' => {
                if let Some(&outer) = open.last() {
                    compound[outer] = true;
                }
                inside.push(open.last().copied());
                open.push(compound.len());
                compound.push(false);
            }
            b']' | b'>' => {
                open.pop();
                inside.push(open.last().copied());
            }
            _ => inside.push(open.last().copied()),
        }
    }
    let may_break = |i: usize| inside[i].is_none_or(|g| compound[g]);

    let mut pieces = Vec::new();
    let (mut start, mut joiner) = (0, "");
    for (i, &b) in bytes.iter().enumerate() {
        if b == b' ' && may_break(i) {
            if i > start {
                pieces.push((joiner, &synopsis[start..i]));
            }
            (start, joiner) = (i + 1, " ");
        } else if b == b'|' && may_break(i) && i > start {
            pieces.push((joiner, &synopsis[start..i]));
            (start, joiner) = (i, "");
        }
    }
    if start < synopsis.len() {
        pieces.push((joiner, &synopsis[start..]));
    }
    pieces
}
