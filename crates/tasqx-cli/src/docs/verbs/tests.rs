use super::*;
use crate::docs::methods::documented_methods;
use crate::docs::params::split_flag;
use crate::docs::parts::{describe, row_slug};
use crate::docs::refs;
use crate::docs::tests::page;
use crate::html::esc;
use clap::CommandFactory;

/// THE drift guard. `VERBS` is what the Commands page renders; clap's
/// subcommand table is the truth. Adding a verb without documenting it, or
/// documenting one that does not exist, fails here.
#[test]
fn documented_verbs_match_the_cli_surface() {
    let mut real: Vec<String> = crate::Cli::command()
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    let mut documented: Vec<String> = documented_verbs().iter().map(|s| s.to_string()).collect();
    real.sort();
    documented.sort();

    let undocumented: Vec<&String> = real.iter().filter(|v| !documented.contains(v)).collect();
    assert!(
        undocumented.is_empty(),
        "these CLI verbs exist but `tasqx docs` does not document them: {undocumented:?}"
    );
    let invented: Vec<&String> = documented.iter().filter(|v| !real.contains(v)).collect();
    assert!(
        invented.is_empty(),
        "`tasqx docs` documents these verbs, but the CLI has no such subcommand: {invented:?}"
    );
    assert_eq!(real, documented);
}

/// The HTML verb table and the terminal registry may not disagree on the
/// structural fields: verb/aliases/method are asserted equal here. Prose is
/// no longer comparable because it is no longer duplicated — the page
/// renders `cmddoc`'s summary directly (see [`VERBS`]).
#[test]
fn html_verbs_agree_with_cmddoc() {
    use crate::docs::cmddoc::COMMAND_REF;
    for (verb, aliases_html, method) in VERBS {
        let d = COMMAND_REF
            .iter()
            .find(|d| d.verb == verb)
            .unwrap_or_else(|| panic!("VERBS has `{verb}`, cmddoc does not"));
        assert_eq!(d.method, method, "method drift on `{verb}`");
        let mut html_aliases: Vec<String> = if aliases_html == "—" {
            vec![]
        } else {
            aliases_html
                .split(',')
                .map(|a| a.trim().replace("<code>", "").replace("</code>", ""))
                .collect()
        };
        let mut ours: Vec<String> = d.aliases.iter().map(|s| s.to_string()).collect();
        html_aliases.sort();
        ours.sort();
        assert_eq!(
            html_aliases, ours,
            "alias drift (html vs cmddoc) on `{verb}`"
        );
    }
    // reverse direction: every cmddoc verb (incl. `manual`) must be documented
    // in the HTML guide too.
    for d in COMMAND_REF {
        assert!(
            VERBS.iter().any(|(v, ..)| *v == d.verb),
            "cmddoc verb `{}` missing from the HTML VERBS table",
            d.verb
        );
    }
}

/// Aliases are part of the documented surface too: the table claims specific
/// aliases per verb, and clap knows the real ones.
#[test]
fn documented_aliases_match_the_cli_surface() {
    let cmd = crate::Cli::command();
    for (verb, aliases, _) in VERBS {
        let sub = cmd
            .get_subcommands()
            .find(|c| c.get_name() == verb)
            .unwrap_or_else(|| panic!("no such subcommand: {verb}"));
        let mut real: Vec<String> = sub.get_all_aliases().map(|a| a.to_string()).collect();
        real.sort();

        // "—" is the table's way of saying "no aliases".
        let mut claimed: Vec<String> = if aliases == "—" {
            vec![]
        } else {
            aliases
                .split(',')
                .map(|a| a.trim().replace("<code>", "").replace("</code>", ""))
                .collect()
        };
        claimed.sort();
        assert_eq!(real, claimed, "alias drift on verb `{verb}`");
    }
}

/// The page has no text of its own for a command: it shows what `-h` prints.
#[test]
fn a_command_says_the_same_on_its_page_the_commands_page_and_in_the_terminal() {
    for verb in documented_verbs() {
        let summary = verb_summary(verb);
        assert!(!summary.is_empty(), "`{verb}` has no summary");
        for id in ["commands", &format!("cli-{verb}")] {
            assert!(
                page(id).contains(&refs::strip(&describe(summary))),
                "`{verb}` on `{id}`"
            );
        }
    }
}

/// The verb table's method column must name a method the core actually has —
/// the mapping in that column IS the contract the guide claims.
#[test]
fn verb_table_only_names_real_methods() {
    let methods = documented_methods();
    for (verb, _, method) in VERBS {
        // Verbs that frame their own transport have no single method.
        if method.starts_with('—') || method.starts_with('(') {
            continue;
        }
        let named = method.split(" + ").next().unwrap_or(method);
        assert!(
            methods.contains(&named),
            "verb `{verb}` claims method `{named}`, which core.capabilities does not list"
        );
    }
}

/// D128: closing the browser is no failure, and an empty list still is.
#[test]
fn the_pick_page_says_which_way_out_is_which_exit_code() {
    let page = page("cli-pick");
    assert!(page.contains("Leaving without starting a task exits 0"));
    assert!(page.contains("still exits 4"));
}

/// `modify --clear` takes a closed set; the page prints it. If
/// `crate::CLEARABLE` gains a field, the docs must say so.
#[test]
fn documented_clear_fields_match_the_parser() {
    assert_eq!(
        crate::CLEARABLE.to_vec(),
        DOCUMENTED_CLEAR_FIELDS.to_vec(),
        "`modify --clear` accepts a different set than the docs claim"
    );
    for f in DOCUMENTED_CLEAR_FIELDS {
        assert!(
            page("cli-modify").contains(&format!("<code>{f}</code>")),
            "`{f}`"
        );
    }
}

/// The spellings `tasqx add` reads in a title, as its page lists them, are the
/// parser's own: `recur:` was read for a release before any page named it.
#[test]
fn documented_sugar_keys_match_the_parser() {
    let mut real: Vec<&str> = crate::sugar::value_key_spellings().to_vec();
    real.sort_unstable();
    assert!(real.len() >= 12, "the parser's keys shrank: {real:?}");
    let spellings = ADD_INLINE.iter().flat_map(|(_, spellings)| *spellings);
    let mut listed: Vec<&str> = spellings.copied().filter(|s| s.ends_with(':')).collect();
    listed.sort_unstable();
    assert_eq!(listed, real);
    for key in real {
        assert!(
            page("cli-add").contains(&format!("<code>{key}</code>")),
            "`{key}`"
        );
    }
}

/// The refusal under the example is typed, so the engine is asked for it.
#[test]
fn the_archive_pages_refusal_is_the_one_the_engine_actually_gives() {
    let e = tasqx_core::Engine::open_in_memory().expect("in-memory store");
    let name = serde_json::json!({ "name": "old" });
    let call = |method| tasqx_core::dispatch(&e, method, &name);
    call("project.create").expect("create");
    call("project.archive").expect("first archive");
    let err = call("project.archive").expect_err("a second archive is refused");
    assert!(crate::docs::cmddoc::after_help("archive").contains("already archived"));
    let shown = esc(&err.message.replace("old", "home"));
    assert!(
        page("cli-archive").contains(&shown),
        "the engine says: {shown}"
    );
}

/// `list`, `report` and `agenda` still show an archived project: only a write
/// that names it is refused.
#[test]
fn archive_page_scopes_the_refusal_to_writes() {
    let page = page("cli-archive");
    assert!(!page.contains("no verb may name"));
    assert!(page.contains("list") && page.contains("report"), "{page}");
}

#[test]
fn every_global_flag_is_a_row_with_an_address() {
    let page = page("commands");
    for (flag, _) in GLOBAL_FLAGS {
        let (name, _) = split_flag(flag);
        let row = format!(
            "<tr id=\"global-flags-{}\" data-param=\"{name}\">",
            row_slug(&name)
        );
        assert!(page.contains(&row), "`{name}`");
    }
    assert_eq!(
        page.matches("id=\"global-flags-").count(),
        GLOBAL_FLAGS.len()
    );
}
