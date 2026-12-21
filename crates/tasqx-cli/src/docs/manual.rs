//! `tasqx manual` — the complete guide, in the terminal, themed and navigable.
//!
//! Renders from [`crate::docs::cmddoc::COMMAND_REF`] (per-command reference) plus
//! twelve concept topics, each read out of the `docs/wiki` pages the HTML
//! guide renders too ([`topic_source`]). Navigation is the table of contents plus
//! `tasqx manual <name>`; there is no pager (kept dependency-free and portable).
//! For the exhaustive browser guide, `tasqx docs`.
//!
//! The page follows `docs/maintainers/terminal-style.md`, plus six conventions of its
//! own, because it is the one screen that is mostly prose:
//!
//! - Prose keeps a measure (`MEASURE`) rather than running to the edge.
//! - Two levels of heading: the page's title in `header`, a section in
//!   `table.label` and capitals, and no row painted like either. The two
//!   levels differ in rendered bytes in every built-in theme.
//! - A topic's table stacks each definition under its term when the
//!   terminal is too narrow for two readable columns.
//! - What a reader copies (an example, a code line, inline code in
//!   backticks) is never wrapped or cut: it overflows instead.
//! - An example's notes sit beside their commands, or under them, decided
//!   once per block.
//! - A name that is a topic and a command opens both pages, set apart by two
//!   blank lines.

mod command_page;
mod prose;
mod shapes;
#[cfg(test)]
mod tests;
mod toc;
mod topic_page;
mod topic_source;

use crate::docs::cmddoc::{self, Topic};
use crate::theme::Ctx;
use command_page::{command_section, command_section_after};
use toc::toc;
use topic_page::{topic_section, topic_verbs};

/// Where the text under a heading starts.
const INDENT: usize = 2;
/// The widest a line of prose is drawn, indent included. On a 140-column
/// terminal a paragraph run to the edge is a line the eye loses on its way
/// back; the source was typed at about this width for the same reason.
/// Tables of contents and code are not prose and do not take it.
const MEASURE: usize = 72;
/// Below this a TOC description or a definition stops saying anything.
const TEXT_FLOOR: usize = 12;
/// How far a wrapped usage line, or an example's note that had to move under
/// its command, sits in from the line it continues.
const HANG: usize = 4;
/// A definition column narrower than this stacks a topic's table: each
/// definition goes under its term. Narrower, two columns orphan a word ("edit
/// the startup" over "file" at 60 columns) or run past their floor at 40.
const STACK_BELOW: usize = 24;

pub fn render(ctx: &Ctx, arg: Option<&str>) -> Result<String, String> {
    let Some(name) = arg else {
        return Ok(toc(ctx));
    };
    // A name can be a topic AND a command (`projects`, `daemon`). Both pages
    // print, topic first. The command used to win outright, so the topic page
    // the table of contents listed under that name could not be opened.
    let topic = Topic::ALL.iter().find(|t| t.slug() == name).copied();
    match (topic, cmddoc::find(name)) {
        (None, None) => Err(unknown(name)),
        (Some(t), None) => Ok(topic_section(ctx, t)),
        (None, Some(d)) => Ok(command_section(ctx, d)),
        // Two pages, set apart by two blank lines where a page's own sections
        // take one. The command's See also leaves out what the topic's
        // Commands line has just offered (house style rule 11).
        (Some(t), Some(d)) => Ok(format!(
            "{}\n\n{}",
            topic_section(ctx, t),
            command_section_after(ctx, d, &topic_verbs(t))
        )),
    }
}

/// A page's title: `header` (house style rule 12), whose bold is what
/// survives `NO_COLOR` and `mono`.
fn title(ctx: &Ctx, text: &str) -> String {
    format!("{}\n", ctx.paint("header", text))
}

/// A section heading: `table.label`, in capitals, flush over what it heads.
/// It is structure, so it recedes (house style rule 12's reason), and the
/// page's title keeps the only emphasis. The two differ in the bytes drawn in
/// every built-in theme and under `NO_COLOR`: bold against `table.label`'s
/// grey, its dim in `mono`, and plain capitals without colour. `accent` was
/// tried first; `mono` draws it as plain bold, the very bytes of the title.
fn heading(ctx: &Ctx, text: &str) -> String {
    format!("{}\n", ctx.paint("table.label", text))
}

fn unknown(name: &str) -> String {
    let mut valid: Vec<String> = Topic::ALL.iter().map(|t| t.slug().to_string()).collect();
    valid.extend(cmddoc::COMMAND_REF.iter().map(|d| d.verb.to_string()));
    format!(
        "no manual page for {name:?}. Try one of: {}",
        valid.join(", ")
    )
}
