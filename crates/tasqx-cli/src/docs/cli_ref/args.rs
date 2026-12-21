//! A command's arguments, read from clap.

use std::borrow::Cow;

use clap::{Arg, ArgAction, Command};

use super::md;
use crate::docs::params::{param_table, Param};
use crate::docs::parts::p;
use crate::docs::verbs::ADD_INLINE;

/// The rows for `cmd`'s own arguments, or nothing when it takes none.
/// `section` is what the rows' ids start with.
pub(super) fn table(section: &str, cmd: &Command) -> String {
    let rows: Vec<Param> = documented_args(cmd)
        .iter()
        .map(|a| Param {
            name: arg_name(a).into(),
            ty: arg_ty(a).into(),
            required: a.is_required_set(),
            default: arg_default(a).map(Cow::Owned),
            html_desc: md(&a.get_help().map(ToString::to_string).unwrap_or_default()).into(),
            inline: inline_spellings(cmd, a),
        })
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    let short_forms = rows.iter().any(|r| !r.inline.is_empty());
    let above =
        if short_forms {
            p("Many options have a short form you can write inside the title. It is shown next to \
           the option.")
        } else {
            String::new()
        };
    format!("{above}{}", param_table(section, "Option", &rows))
}

/// What to write in a task's title for the same thing: `add` alone reads it.
fn inline_spellings(cmd: &Command, a: &Arg) -> &'static [&'static str] {
    ADD_INLINE
        .iter()
        .find(|(flag, _)| cmd.get_name() == "add" && a.get_long() == Some(*flag))
        .map_or(&[], |(_, spellings)| *spellings)
}

/// The arguments this page documents for one command: everything clap declares
/// except its own `--help`/`--version`, positionals first.
///
/// One function, used by the renderer and by the guard, so "the rows are clap's
/// arguments" is a fact about the code and not a claim about it.
pub(super) fn documented_args(cmd: &Command) -> Vec<&Arg> {
    let mut args: Vec<&Arg> = cmd
        .get_arguments()
        .filter(|a| !matches!(a.get_long(), Some("help") | Some("version")))
        .collect();
    args.sort_by_key(|a| !a.is_positional());
    args
}

/// How the reader types it: `<ref>`, `<tag…>`, `--clear`, `-p, --priority`.
pub(super) fn arg_name(a: &Arg) -> String {
    if a.is_positional() {
        let ellipsis = if matches!(a.get_action(), ArgAction::Append) {
            "…"
        } else {
            ""
        };
        return format!("<{}{ellipsis}>", value_name(a));
    }
    let long = a.get_long().unwrap_or_else(|| a.get_id().as_str());
    match a.get_short() {
        Some(c) => format!("-{c}, --{long}"),
        None => format!("--{long}"),
    }
}

/// What it takes: the closed vocabulary when it is short enough to read, and
/// the value's shape otherwise. Nothing for a switch, and nothing for a
/// positional, whose name is its shape already.
pub(super) fn arg_ty(a: &Arg) -> String {
    if matches!(a.get_action(), ArgAction::SetTrue | ArgAction::SetFalse) {
        return String::new();
    }
    // Hidden spellings are hidden from the shell's completion for a reason
    // (`--priority high` parses, and offering seven candidates for a
    // three-valued field is worse than offering three); the badge lists what
    // `-h` lists.
    let values: Vec<String> = a
        .get_possible_values()
        .iter()
        .filter(|v| !v.is_hide_set())
        .map(|v| v.get_name().to_string())
        .collect();
    if !values.is_empty() && values.len() <= 5 {
        return values.join("|");
    }
    let many = matches!(a.get_action(), ArgAction::Append);
    if a.is_positional() {
        return String::new();
    }
    format!("<{}{}>", value_name(a), if many { "…" } else { "" })
}

/// clap's value name, lowercased: `REF` → `ref`.
fn value_name(a: &Arg) -> String {
    a.get_value_names()
        .and_then(|n| n.first())
        .map(|n| n.as_str().to_lowercase())
        .unwrap_or_else(|| a.get_id().as_str().to_lowercase())
}

/// The value assumed when the argument is omitted, when clap declares one.
fn arg_default(a: &Arg) -> Option<String> {
    let values: Vec<String> = a
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}
