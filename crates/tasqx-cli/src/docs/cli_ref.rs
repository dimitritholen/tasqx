//! One page per command, derived rather than typed.
//!
//! A page takes what it says from two places that already exist:
//! [`COMMAND_REF`], whose summary, usage, examples and notes `-h` prints too,
//! and clap, whose arguments are its rows. So a command cannot be missing, an
//! option cannot be missing, and the page and the terminal say one thing.
//!
//! **Output is never typed.** The output under an example is a captured screen,
//! and the command above it is read from the capture manifest
//! ([`screens::screen_cmd`]), so it is the command that printed it (D149).

use clap::Command;

use super::cmddoc::{find, CmdDoc, Example};
use super::pages::{Branch, Leaf};
use super::params::{param_table, split_flag, Param};
use super::parts::{code_link, h2, lead, p};
use super::verbs::{GLOBAL_FLAGS, VERBS};
use super::{grid, term};
use crate::html::esc;

mod args;
mod exits;
mod extra;
mod groups;
pub(super) mod screens;
#[cfg(test)]
mod tests;

pub(super) use exits::exit_codes;
use groups::COMMAND_GROUPS;
pub(super) use screens::screen_cmd;
use screens::EXAMPLE_SCREENS;

/// Every command's page, grouped by what the reader is trying to do.
pub(super) fn branches() -> Vec<Branch> {
    let cli = crate::command::cli_command();
    COMMAND_GROUPS
        .iter()
        .map(|(title, verbs)| Branch {
            heading: Some((groups::group_id(title), *title)),
            pages: verbs.iter().map(|verb| leaf(&cli, verb)).collect(),
        })
        .collect()
}

fn leaf(cli: &Command, verb: &str) -> Leaf {
    let doc = find(verb).unwrap_or_else(|| panic!("cmddoc does not document `{verb}`"));
    let cmd = cli
        .find_subcommand(verb)
        .unwrap_or_else(|| panic!("cmddoc documents `{verb}`, clap does not"));
    Leaf {
        id: section_id(&[verb]),
        label: verb.to_string(),
        title: format!("tasqx {verb}"),
        body: body(doc, cmd),
    }
}

/// The id of a command's page: `cli-list`. A subcommand's heading is
/// `h-cli-config--list`: `--` between the levels and one `-` before an option,
/// so `cli-config-json` is an option of `config` and `cli-config--list-json`
/// one of `config list`. **Frozen**.
fn section_id(path: &[&str]) -> String {
    format!("cli-{}", path.join("--"))
}

fn body(d: &CmdDoc, cmd: &Command) -> String {
    let id = section_id(&[d.verb]);
    let mut out = lead(&format!("{}{}", md(d.summary), aliases(d.aliases)));
    out.push_str(&format!(
        "<pre class=\"usage\"><code>{}</code></pre>",
        term::unbroken(d.usage)
    ));
    out.push_str(&options(&id, d, cmd));
    out.push_str(&examples(&id, d));
    out.push_str(&notes(&id, d));
    out.push_str(&see_also(d));
    out
}

fn aliases<S: AsRef<str>>(names: &[S]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let names: Vec<String> = names
        .iter()
        .map(|n| format!("<code>{}</code>", esc(n.as_ref())))
        .collect();
    format!(" Also {}.", names.join(", "))
}

/// The command's own options, then a section per subcommand.
fn options(id: &str, d: &CmdDoc, cmd: &Command) -> String {
    let own = args::table(id, cmd);
    let extra = extra::options(d.verb);
    let mut out = String::new();
    if !own.is_empty() || !extra.is_empty() {
        out.push_str(&h2(&format!("{id}-options"), "Options"));
        out.push_str(&own);
        out.push_str(&extra);
    } else if cmd.get_subcommands().next().is_none() {
        let flags = "<a href=\"#h-global-flags\">global flags</a>";
        out.push_str(&p(&format!(
            "It has no options of its own, only the {flags}."
        )));
    }
    subcommands(&mut out, &[d.verb], cmd);
    out
}

fn subcommands(out: &mut String, path: &[&str], cmd: &Command) {
    for sub in cmd.get_subcommands() {
        let mut deeper = path.to_vec();
        deeper.push(sub.get_name());
        let id = section_id(&deeper);
        out.push_str(&h2(
            &format!("h-{id}"),
            &format!("tasqx {}", deeper.join(" ")),
        ));
        let about = sub.get_about().map(ToString::to_string).unwrap_or_default();
        let other: Vec<&str> = sub.get_all_aliases().collect();
        out.push_str(&p(&format!("{}{}", md(&about), aliases(&other))));
        out.push_str(&args::table(&id, sub));
        subcommands(out, &deeper, sub);
    }
}

/// Every example, then the screens this build printed. An example a screen
/// shows already is left to the screen.
fn examples(id: &str, d: &CmdDoc) -> String {
    let screens: Vec<&str> = EXAMPLE_SCREENS
        .iter()
        .filter(|(verb, ..)| *verb == d.verb)
        .map(|(.., fixture)| *fixture)
        .collect();
    let shown: Vec<String> = screens.iter().map(|f| screen_cmd(f)).collect();
    let mut out = h2(&format!("{id}-examples"), "Examples");
    for fixture in screens {
        out.push_str(&term::term_screen(&screen_cmd(fixture), fixture));
    }
    for e in d
        .examples
        .iter()
        .filter(|e| !shown.iter().any(|c| c == e.cmd))
    {
        out.push_str(&example(e));
    }
    out.push_str(&extra::output(d.verb));
    out
}

fn example(e: &Example) -> String {
    let above = e.note.map_or(String::new(), |n| p(&md(&sentence(n))));
    format!("{above}{}", term::snippet(e.cmd, ""))
}

/// A remark written for the margin of a terminal, as a sentence of its own.
fn sentence(remark: &str) -> String {
    let mut chars = remark.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    let end = if remark.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{}{}{end}", first.unwrap_or_default(), chars.as_str())
}

fn notes(id: &str, d: &CmdDoc) -> String {
    if d.notes.is_empty() {
        return String::new();
    }
    let items: String = d
        .notes
        .iter()
        .map(|n| format!("<li>{}</li>", md(n)))
        .collect();
    format!(
        "{}<ul>{items}</ul>",
        h2(&format!("{id}-notes"), "Good to know")
    )
}

/// The commands beside this one, and the same call over JSON.
fn see_also(d: &CmdDoc) -> String {
    let links: Vec<String> = d
        .see_also
        .iter()
        .map(|name| {
            // `see_also` may name an alias; the page is the command's own.
            let verb = find(name).map_or(*name, |x| x.verb);
            code_link(&section_id(&[verb]), name)
        })
        .collect();
    let mut out = String::new();
    if !links.is_empty() {
        out.push_str(&format!("See also {}. ", links.join(", ")));
    }
    if d.method.contains('.') {
        out.push_str(&format!("Over the JSON API: {}.", method_cell(d.method)));
    }
    p(out.trim_end())
}

/// A `method` cell: every real method linked to its page, everything else, such
/// as `(any)` and `— (no store)`, left as the words it is.
fn method_cell(method: &str) -> String {
    if method.starts_with(['—', '(']) {
        return esc(method);
    }
    let parts: Vec<String> = method
        .split(" + ")
        .map(|m| {
            if tasqx_core::PARAMS.iter().any(|(name, ..)| *name == m) {
                code_link(&format!("api-{m}"), m)
            } else {
                format!("<code>{}</code>", esc(m))
            }
        })
        .collect();
    parts.join(" + ")
}

/// Plain text with backtick spans, as `cmddoc` and clap write it, as markup. A
/// bare web address becomes a code span too, since the text is also printed in
/// a terminal, where backticks around it would be noise.
fn md(text: &str) -> String {
    super::parts::describe(text)
        .split(' ')
        .map(|word| match word.starts_with("https://") {
            true => format!("<code>{word}</code>"),
            false => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The Commands page: every command under its group.
pub(super) fn index() -> String {
    COMMAND_GROUPS
        .iter()
        .map(|(title, verbs)| {
            let rows: Vec<Vec<String>> = verbs
                .iter()
                .map(|v| {
                    vec![
                        code_link(&section_id(&[v]), v),
                        md(super::verbs::verb_summary(v)),
                    ]
                })
                .collect();
            let table = grid::table(&["Command", "What it does"], &rows);
            format!("{}{table}", h2(&groups::group_id(title), title))
        })
        .collect()
}

/// Every command, its short names and the method it calls.
pub(super) fn verb_table() -> String {
    let rows: Vec<Vec<String>> = VERBS
        .iter()
        .map(|&(verb, aliases, method)| {
            let link = code_link(&section_id(&[verb]), verb);
            vec![link, aliases.to_string(), method_cell(method)]
        })
        .collect();
    grid::table(&["Command", "Also", "Method"], &rows)
}

pub(super) fn global_flags() -> String {
    let rows: Vec<Param> = GLOBAL_FLAGS
        .iter()
        .map(|(flag, effect)| {
            let (name, ty) = split_flag(flag);
            Param {
                name: name.into(),
                ty: ty.into(),
                html_desc: (*effect).into(),
                ..Param::default()
            }
        })
        .collect();
    param_table("global-flags", "Flag", &rows)
}
