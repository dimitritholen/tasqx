use std::collections::{BTreeMap, BTreeSet};

use super::args::{arg_name, arg_ty, documented_args};
use super::*;
use crate::docs::cmddoc::COMMAND_REF;
use crate::docs::tests::{attribute, doc, page};

#[test]
fn every_command_is_in_one_group() {
    let mut grouped: Vec<&str> = COMMAND_GROUPS
        .iter()
        .flat_map(|(_, v)| v.iter().copied())
        .collect();
    let mut known: Vec<&str> = COMMAND_REF.iter().map(|d| d.verb).collect();
    grouped.sort_unstable();
    known.sort_unstable();
    assert_eq!(grouped, known);
}

/// A screen under the wrong command is captured, looks captured, and documents
/// something else.
#[test]
fn example_screens_name_real_fixtures_and_real_examples() {
    for (verb, cmd, fixture) in EXAMPLE_SCREENS {
        assert!(
            crate::docs::fixtures::names().contains(fixture),
            "no capture `{fixture}`"
        );
        let d = find(verb).unwrap_or_else(|| panic!("no such verb: {verb}"));
        assert!(
            d.examples.iter().any(|e| e.cmd == *cmd),
            "`{verb}` has no example {cmd:?}"
        );
        let captured = screen_cmd(fixture);
        let word = captured
            .split_whitespace()
            .skip_while(|w| *w != "tasqx")
            .nth(1);
        let word = word.unwrap_or_default();
        assert!(
            word == *verb || d.aliases.contains(&word),
            "`{fixture}` captured `{captured}`, which is not a run of `{verb}`"
        );
    }
}

/// Clap's tree, flattened: every command and subcommand by its path.
fn commands() -> BTreeMap<Vec<String>, Command> {
    fn walk(path: &[String], cmd: &Command, out: &mut BTreeMap<Vec<String>, Command>) {
        for sub in cmd.get_subcommands() {
            let deeper = [path, &[sub.get_name().to_string()]].concat();
            walk(&deeper, sub, out);
            out.insert(deeper, sub.clone());
        }
    }
    let mut out = BTreeMap::new();
    walk(&[], &crate::command::cli_command(), &mut out);
    out
}

fn id_of(path: &[String]) -> String {
    section_id(&path.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The part of a command's page under the heading of one subcommand.
fn under_heading(path: &[String]) -> &'static str {
    let heading = format!("<h2 id=\"h-{}\"", id_of(path));
    let after = page(&section_id(&[&path[0]])).split_once(&heading);
    let after = after.unwrap_or_else(|| panic!("no heading for {path:?}")).1;
    after.split("<h2 ").next().unwrap_or(after)
}

#[test]
fn every_name_clap_accepts_is_on_the_page() {
    let mut nested = 0;
    for (path, cmd) in commands() {
        let text = match path.len() {
            1 => page(&id_of(&path)),
            _ => under_heading(&path),
        };
        for alias in cmd.get_all_aliases() {
            nested += usize::from(path.len() > 1);
            assert!(
                text.contains(&format!("<code>{alias}</code>")),
                "{path:?} accepts `{alias}`"
            );
        }
    }
    assert!(
        nested > 0,
        "no nested alias found: the guard is checking nothing"
    );
}

/// The rows are clap's arguments, no fewer and no more, for every command and
/// every subcommand: a row the page invents is as wrong as an option it drops.
#[test]
fn the_rows_of_a_command_are_its_clap_arguments() {
    let rows: Vec<(String, &str)> = doc()
        .split("<tr id=\"cli-")
        .skip(1)
        .map(|row| {
            let id = row.split('"').next().unwrap_or_default();
            (format!("cli-{id}"), attribute(row, "data-param=\"")[0])
        })
        .collect();
    let mut checked = 0;
    for (path, cmd) in commands() {
        let prefix = format!("{}-", id_of(&path));
        // `cli-config--list-json` starts with `cli-config-` too. The dash left
        // over tells the row of a subcommand apart.
        let own = |id: &str| {
            id.strip_prefix(&prefix)
                .is_some_and(|r| !r.starts_with('-'))
        };
        let shown: BTreeSet<&str> = rows
            .iter()
            .filter(|(id, _)| own(id))
            .map(|(_, n)| *n)
            .collect();
        let args = documented_args(&cmd);
        let want: Vec<String> = args.iter().map(|a| esc(&arg_name(a))).collect();
        assert_eq!(shown, want.iter().map(String::as_str).collect(), "{path:?}");
        checked += want.len();
    }
    assert!(checked > 100, "only {checked} arguments compared");
}

#[test]
fn a_method_cell_links_the_methods_and_keeps_the_words() {
    assert!(method_cell("task.add").contains("href=\"#api-task.add\""));
    assert_eq!(method_cell("(any)"), "(any)");
    assert!(method_cell("task.list + push").contains("<code>push</code>"));
}

/// The command over a screen is the manifest's, verbatim.
#[test]
fn a_screens_command_is_read_from_the_manifest() {
    assert_eq!(screen_cmd("list"), "tasqx list");
    assert_eq!(screen_cmd("show"), "tasqx show 51");
    let api = screen_cmd("api-task-list");
    assert!(api.starts_with("echo '{\"tasqx\":\"1\""), "{api}");
}

#[test]
fn a_remark_of_the_terminal_is_a_sentence_on_the_page() {
    assert_eq!(sentence("only what is due"), "Only what is due.");
    assert_eq!(sentence("Really?"), "Really?");
    assert_eq!(md("a `b` c"), "a <code>b</code> c");
    assert_eq!(md("<b> & `<i>`"), "&lt;b&gt; &amp; <code>&lt;i&gt;</code>");
    assert_eq!(
        md("see https://x.y now"),
        "see <code>https://x.y</code> now"
    );
}

/// A switch takes nothing, a closed list is the list, a value is its shape.
#[test]
fn an_option_says_what_it_takes() {
    let commands = commands();
    let takes = |verb: &str, name: &str| {
        let args = documented_args(&commands[&vec![verb.to_string()]]);
        let arg = args.into_iter().find(|a| arg_name(a) == name);
        arg_ty(arg.unwrap_or_else(|| panic!("{verb} has no argument {name}")))
    };
    assert_eq!(takes("done", "--force"), "");
    assert_eq!(takes("add", "-p, --priority"), "H|M|L");
    assert_eq!(takes("show", "<ref>"), "");
    assert_eq!(takes("tag", "<tag…>"), "");
    assert_eq!(takes("agenda", "--days"), "<days>");
}

#[test]
fn every_command_shows_its_usage_and_most_show_a_screen() {
    for d in COMMAND_REF {
        let page = page(&section_id(&[d.verb]));
        assert!(
            page.contains(&term::unbroken(d.usage)),
            "`{}` has no usage",
            d.verb
        );
        assert!(
            page.contains("<div class=\"term\">"),
            "`{}` has no example",
            d.verb
        );
    }
    let shown: BTreeSet<&str> = EXAMPLE_SCREENS.iter().map(|(verb, ..)| *verb).collect();
    assert!(
        shown.len() >= 30,
        "only {} commands show output",
        shown.len()
    );
}
