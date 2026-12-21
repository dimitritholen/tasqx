use super::*;
use crate::docs::api_ref;
use crate::docs::methods::documented_methods;
use crate::docs::params::split_flag;
use crate::docs::parts::row_slug;
use crate::docs::{generate, page_commands};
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

/// Every documented verb must actually reach the rendered page.
#[test]
fn every_documented_verb_appears_on_the_commands_page() {
    let doc = generate();
    for verb in documented_verbs() {
        assert!(
            doc.contains(&format!("<code>{verb}</code>")),
            "verb `{verb}` is in the VERBS table but never rendered onto the page"
        );
    }
}

/// The Commands page's description column is rendered from `cmddoc`, not
/// stored in [`VERBS`]. That single-sourcing is the whole point of deleting
/// the old prose column, so it needs a guard of its own.
///
/// The failure: [`verb_summary`] returns `""` for a verb `cmddoc` does not
/// know, deliberately (the generator must not panic over a doc gap). Without
/// this test that fallback is invisible — the page renders with a blank
/// column and every other guard still passes, because they all check verb
/// names and never the prose. This asserts the terminal's exact string
/// reaches the page, which is only possible while there is one copy of it.
#[test]
fn the_commands_page_shows_the_same_summary_as_the_terminal() {
    let doc = generate();
    for verb in documented_verbs() {
        let summary = verb_summary(verb);
        assert!(
            !summary.is_empty(),
            "verb `{verb}` renders an empty description — cmddoc has no summary for it"
        );
        assert!(
            doc.contains(&api_ref::describe(summary)),
            "verb `{verb}`'s -h summary ({summary:?}) never reaches the Commands page"
        );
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

/// D128: the guide's `pick` page carried D55's rule — that leaving exits 4
/// — for the whole life of the browser D124 made of that chooser. Both
/// halves are asserted, because dropping "exit 4" altogether would take
/// the empty-set refusal with it, and that one has not moved.
#[test]
fn the_pick_page_says_closing_the_browser_is_exit_0() {
    // Flattened: the paragraph is one string whose line breaks are the
    // source file's continuations, not the page's.
    let flat = page_commands()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        flat.contains("Leaving without starting a task exits 0"),
        "the guide's pick page must say leaving is exit 0"
    );
    assert!(
        !flat.contains("Leaving without starting a task, or a filter"),
        "the guide's pick page still states D55's rule"
    );
    assert!(
        flat.contains("still exits 4"),
        "the guide's pick page must keep the empty-set refusal non-zero"
    );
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
    let doc = generate();
    for f in DOCUMENTED_CLEAR_FIELDS {
        assert!(doc.contains(f), "clearable field `{f}` is not on the page");
    }
}

/// The sugar column of the `add` table against the parser's own key table —
/// the same binding [`documented_clear_fields_match_the_parser`] gives
/// `--clear`. The rot this stops has already happened once: `recur:`
/// shipped as a `VALUE_KEYS` alias that no documented surface named, so the
/// alias class could grow (or shrink, leaving the page teaching a spelling
/// that silently lands in the title) with every gate green.
///
/// Both directions via set equality, and the keys must reach the rendered
/// page — a table constant nothing renders documents nothing.
#[test]
fn documented_sugar_keys_match_the_parser() {
    let mut real: Vec<String> = crate::sugar::value_key_spellings()
        .iter()
        .map(|k| k.to_string())
        .collect();
    real.sort();
    // Floor: an emptied parser table must not green the equality below by
    // meeting an emptied doc column halfway.
    assert!(
        real.len() >= 12,
        "the parser's sugar key table shrank: {real:?}"
    );

    // The colon keys of the sugar column. `+tag` and `!high` are sugar too,
    // but not VALUE_KEYS sugar — they have no colon and are skipped.
    let mut documented: Vec<String> = Vec::new();
    for (_, sugar, _) in ADD_FIELDS {
        for chunk in sugar.split("<code>").skip(1) {
            let key = chunk.split("</code>").next().unwrap_or_default().trim();
            if key.ends_with(':') {
                documented.push(key.to_string());
            }
        }
    }
    documented.sort();
    documented.dedup();
    assert_eq!(
        documented, real,
        "the add table's sugar column has drifted from sugar::VALUE_KEYS"
    );

    let doc = generate();
    for key in &real {
        assert!(
            doc.contains(&format!("<code>{key}</code>")),
            "sugar key `{key}` never reaches the rendered page"
        );
    }
}

/// Three surfaces claim `archive` refuses an already-archived project — the
/// Commands page, the terminal note behind `tasqx archive --help`, and the
/// worked example's output block — and this asks the engine whether that is
/// true, rather than trusting the prose.
///
/// The review of #53 is why it exists. Both doc surfaces asserted "no write
/// may name it" about an archived project while `project.archive` was itself
/// a write that named one and answered `ok`: a documented protection the
/// code did not have, which is the failure class this repo fails builds
/// over. Deleting the refusal from the engine now reddens the docs too,
/// which is the only arrangement in which the sentence stays true.
///
/// The output block is compared to the engine's real message rather than to
/// a fragment, because the page shows it as literal terminal output — a
/// reader who cannot find that string in their own terminal has been taught
/// something false about the tool.
#[test]
fn the_archive_pages_refusal_is_the_one_the_engine_actually_gives() {
    let e = tasqx_core::Engine::open_in_memory().expect("in-memory store");
    tasqx_core::dispatch(&e, "project.create", &serde_json::json!({ "name": "old" }))
        .expect("create");
    tasqx_core::dispatch(&e, "project.archive", &serde_json::json!({ "name": "old" }))
        .expect("first archive");
    let err = tasqx_core::dispatch(&e, "project.archive", &serde_json::json!({ "name": "old" }))
        .expect_err("a second archive of the same project must be refused");

    // The verb's own note in `cmddoc` names the refusal, so a reader of
    // `--help` learns it without running the command twice.
    let note = crate::docs::cmddoc::after_help("archive");
    assert!(
        note.contains("already archived"),
        "`tasqx archive --help` does not mention the refusal: {note}"
    );

    // And the guide's worked output block is the engine's message verbatim,
    // with only the project name swapped for the one the page uses.
    let doc = generate();
    let shown = err.message.replace("old", "home");
    assert!(
        doc.contains(&esc(&shown)),
        "the Commands page shows an `archive` refusal the engine does not give.\n\
         engine: {shown}"
    );
}

/// tasqx audit 2026-09 #226.3: the archive page claimed "no verb may name
/// [an archived project] any more" — but `list`, `report` and `agenda`
/// still show it and its tasks (verified against the binary); only
/// WRITES are refused. `cmddoc`'s terminal NOTE carried the identical
/// overbroad claim and is guarded the same way in `cmddoc::tests`.
#[test]
fn archive_page_scopes_the_refusal_to_writes() {
    let doc = generate();
    // One verb, one `<section class="ref" id="cli-archive">`, which ends
    // where the next section opens.
    let section = doc
        .split("id=\"cli-archive\"")
        .nth(1)
        .expect("an archive section")
        .split("<section class=\"ref\"")
        .next()
        .expect("the archive section ends before the next one");
    assert!(
        !section.contains("no verb may name"),
        "the archive page must not claim every verb refuses an archived \
         project — list/report/agenda still show it: {section}"
    );
    assert!(
        section.to_lowercase().contains("read")
            || section.contains("list")
            || section.contains("report"),
        "the archive page must say that reads still see an archived \
         project and its tasks: {section}"
    );
}

/// The global flags render as parameter rows, each one addressable by name.
/// This is the one place [`param_table`] is exercised by a real page, so it
/// is the one place a broken id scheme would show.
#[test]
fn the_global_flags_render_as_addressable_parameter_rows() {
    let page = page_commands();
    for (flag, _) in GLOBAL_FLAGS {
        let (name, _) = split_flag(flag);
        assert!(
            page.contains(&format!("id=\"global-flags-{}\"", row_slug(&name))),
            "no addressable row for `{name}`"
        );
        assert!(
            page.contains(&format!("data-param=\"{}\"", esc(&name))),
            "`{name}` is not findable by the sidebar search"
        );
    }
    // Counted over the global-flags rows alone. The page carries a
    // parameter row for every argument of every verb now (the CLI
    // reference, #646), so counting `class="param"` across the whole page
    // would be counting clap's surface, not this table's.
    assert_eq!(
        page.matches("id=\"global-flags-").count(),
        GLOBAL_FLAGS.len(),
        "the parameter list and GLOBAL_FLAGS disagree"
    );
}
