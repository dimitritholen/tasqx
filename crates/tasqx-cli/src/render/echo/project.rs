//! The project verbs, which have no task and so no rail.

use serde_json::Value;

use crate::render::echo::card::{on_terminal, outcome};
use crate::render::echo::fact::{quiet, Fact};
use crate::render::echo::fit::{fit_facts, join, pack, Give, FACT_GAP};
use crate::render::table::shell_word;
use crate::render::{s, san, width, wrap_words};
use crate::theme::Ctx;
use crate::tui::browser::wrap_body;

/// A record that is not a task (D126): its name in the title's role, then
/// what happened to it on the same line (D345), and no rail, because the rail
/// is a task's state. A name too wide to lead a line keeps one of its own.
pub(super) fn record(
    ctx: &Ctx,
    name: Option<&str>,
    fixed: Vec<Fact>,
    droppable: Vec<Fact>,
) -> String {
    let mut out = String::new();
    let budget = ctx.cols.max(20);
    let mut all: Vec<(Fact, Give)> = Vec::new();
    if let Some(n) = name {
        if on_terminal(ctx) && width(n) + FACT_GAP > budget / 2 {
            out.push_str(&ctx.paint("card.strong", n));
            out.push('\n');
        } else {
            all.push((Fact::new(n, ctx.paint("card.strong", n)), Give::Keep));
        }
    }
    all.extend(fixed.into_iter().map(|f| (f, Give::Keep)));
    all.extend(
        droppable
            .into_iter()
            .enumerate()
            .map(|(i, f)| (f, Give::Drop(u8::try_from(i).unwrap_or(u8::MAX)))),
    );
    if !on_terminal(ctx) {
        let facts: Vec<Fact> = all.into_iter().map(|(f, _)| f).collect();
        out.push_str(&join(&facts));
        out.push('\n');
        return out;
    }
    let kept = fit_facts(ctx, &all, budget);
    let indent = width(&kept[0].plain) + FACT_GAP;
    for (i, line) in pack(ctx, &kept, budget, indent).iter().enumerate() {
        let lead = if i == 0 {
            String::new()
        } else {
            " ".repeat(indent)
        };
        out.push_str(&format!("{lead}{}\n", join(line)));
    }
    out
}

/// A note under a record, wrapped at words to the terminal (never cut, and a
/// word wider than the line is broken), and one line off it. A line break in it
/// starts a new line under the first.
pub fn note_line(ctx: &Ctx, text: &str) -> String {
    let label = quiet(ctx, "card.label", "note:");
    let indent = width("note: ");
    if !on_terminal(ctx) {
        let under = format!("\n{}", " ".repeat(indent));
        return format!("{label} {}\n", text.replace('\n', &under));
    }
    let mut out = String::new();
    let room = ctx.cols.saturating_sub(indent).max(12);
    // `wrap_words` gives a word that is too wide a line of its own.
    let lines = text.lines().flat_map(|line| wrap_words(line, room));
    let fitted = lines.flat_map(|line| {
        if width(&line) > room {
            wrap_body(&line, room)
        } else {
            vec![line]
        }
    });
    for (i, l) in fitted.enumerate() {
        if i == 0 {
            out.push_str(&format!("{label} {l}\n"));
        } else {
            out.push_str(&format!("{}{l}\n", " ".repeat(indent)));
        }
    }
    out
}

/// `tasqx init` (D21): whether the new project took the default, and if not,
/// the command that would make it. The name is quoted with `filter::quote`
/// (#229.13) so a padded name survives the round trip through a shell.
pub fn project_created(ctx: &Ctx, result: &Value) -> String {
    let name = s(result, "name");
    let became = result
        .get("default")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut fixed = vec![outcome(ctx, "created")];
    if became {
        fixed.push(clause(Fact::new(
            "now your default project",
            "now your default project",
        )));
    } else {
        let current = result
            .get("current_default")
            .and_then(Value::as_str)
            .map(san);
        fixed.push(clause(match current {
            Some(d) => Fact::new(
                format!("default stays {d}"),
                format!("default stays {}", quiet(ctx, "project", &d)),
            ),
            None => Fact::new("default stays unset", "default stays unset"),
        }));
        // D21's way to steer the default, so it never drops.
        fixed.push(Fact::role(
            ctx,
            "card.label",
            &format!("tasqx use {}", tasqx_core::filter::quote(&name)),
        ));
    }
    record(ctx, Some(&name), fixed, Vec::new())
}

/// The command that lists project `name`. A name that is one plain word stays
/// bare; any other is quoted for the filter language and then for the shell.
fn list_command(name: &str) -> String {
    let bare = format!("project:{name}");
    if shell_word(&bare) == bare {
        return format!("tasqx list {bare}");
    }
    let quoted = format!("project:{}", tasqx_core::filter::quote(name));
    format!("tasqx list {}", shell_word(&quoted))
}

/// A fact that finishes the sentence of the one before it, `created, now
/// your default project`, rather than standing apart from it (D345).
fn clause(fact: Fact) -> Fact {
    Fact { sep: ", ", ..fact }
}

/// `tasqx use` (D21): the new default, and the old one, because a silent
/// switch is the bug D21 closed.
pub fn default_switched(ctx: &Ctx, result: &Value) -> String {
    let name = s(result, "name");
    let mut fixed = vec![outcome(ctx, "now the default")];
    if let Some(p) = result
        .get("previous")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        let p = san(p);
        fixed.push(Fact::new(
            format!("was {p}"),
            format!("was {}", quiet(ctx, "project", &p)),
        ));
    }
    let droppable = vec![Fact::role(ctx, "card.label", "a bare tasqx add lands here")];
    record(ctx, Some(&name), fixed, droppable)
}

/// `tasqx archive` (D22, D89): the open work it leaves behind, and what became
/// of the default. Both outcomes of the default are named, because silence
/// cannot be read as "the default is fine" (D39); `default_cleared` and the
/// open counts are fields core always sends.
pub fn project_archived(ctx: &Ctx, result: &Value) -> String {
    let name = s(result, "name");
    let cleared = result
        .get("default_cleared")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let open = result
        .get("open_tasks")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let overdue = result
        .get("open_overdue")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut fixed = vec![outcome(ctx, "archived")];
    let mut droppable = Vec::new();
    if open > 0 {
        let left = if open == 1 {
            "1 open task left in it".to_string()
        } else {
            format!("{open} open tasks left in it")
        };
        let text = if overdue > 0 {
            format!("{left}, {overdue} overdue")
        } else {
            left
        };
        fixed.push(Fact::role(
            ctx,
            if overdue > 0 { "overdue" } else { "warn" },
            &text,
        ));
    }
    if cleared {
        // D22: a store with no default is valid; one the user cannot leave
        // is not, so the way out is named, and it never drops.
        fixed.push(Fact::changed(ctx, "warn", "it was your default project"));
        fixed.push(Fact::detail(ctx, "tasqx use <project> sets another"));
    } else {
        fixed.push(Fact::role(ctx, "card.label", "default unchanged"));
    }
    if open > 0 {
        droppable.push(Fact::role(ctx, "card.label", &list_command(&name)));
    }
    record(ctx, Some(&name), fixed, droppable)
}

/// `tasqx unarchive` (D215): back in rotation, and how much open work counts
/// again. Not that it is in `next`, which leaves out what is scheduled for
/// later or blocked; the desktop has the same words (#274). It does not re-point the default an archive may
/// have cleared, so the line does not claim anything about it.
pub fn project_unarchived(ctx: &Ctx, result: &Value) -> String {
    let name = s(result, "name");
    let open = result
        .get("open_tasks")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut fixed = vec![outcome(ctx, "unarchived")];
    let mut droppable = Vec::new();
    if open > 0 {
        let text = if open == 1 {
            "its 1 open task counts again in the working list, as its date allows".to_string()
        } else {
            format!("its {open} open tasks count again in the working list, as their dates allow")
        };
        fixed.push(Fact::role(ctx, "card.label", &text));
        droppable.push(Fact::role(ctx, "card.label", &list_command(&name)));
    }
    record(ctx, Some(&name), fixed, droppable)
}

#[cfg(test)]
mod tests;
