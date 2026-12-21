//! Every verb has a section, every link resolves and Home reaches every page.

use super::support::{pages, wiki_and_guides, wiki_dir};

/// Every CLI verb must have a heading in the wiki or a guide.
///
/// The verb list comes from clap via [`tasqx_cli::subcommand_names`], the same
/// derivation the `--json` contract guard uses (D30), so a verb joins this
/// check on the day it is added. A heading counts when its text is exactly
/// `tasqx <verb>` or opens a subcommand of it (`tasqx memory add` documents
/// `memory`) — the shape every page already uses, and the one a reader scans
/// a page for.
///
/// One-directional on purpose: a heading for a verb clap no longer has is NOT
/// caught here, because the wiki also writes headings that are not verb
/// sections and telling those apart would need the prose itself to be
/// machine-readable. The misleading direction — a verb a visitor cannot look
/// up — is the one that fails.
#[test]
fn every_cli_verb_has_a_wiki_heading() {
    let verbs = tasqx_cli::subcommand_names();
    assert!(
        verbs.len() >= 30,
        "clap reports only {} subcommands — the derivation broke and this \
         guard is checking almost nothing",
        verbs.len()
    );

    let headings: Vec<String> = wiki_and_guides()
        .iter()
        .flat_map(|(_, text)| {
            text.lines()
                .filter(|l| l.starts_with('#'))
                .map(|l| l.trim_start_matches('#').trim().to_string())
                .collect::<Vec<_>>()
        })
        .collect();

    for verb in &verbs {
        let exact = format!("tasqx {verb}");
        let prefixed = format!("tasqx {verb} ");
        assert!(
            headings
                .iter()
                .any(|h| *h == exact || h.starts_with(&prefixed)),
            "no page has a `tasqx {verb}` heading. A visitor told the wiki \
             explains every command looks this verb up and finds nothing — add \
             a section (heading `## tasqx {verb}`) to the page it belongs on, \
             and its row to Home.md."
        );
    }
}

/// Every relative link in the wiki must name a file that exists.
///
/// The wiki lives or dies by its cross-links: Home.md is a table of links, and
/// every page points sideways at its neighbours. A renamed page leaves the
/// index 404-ing, and nothing else reads these paths — the README link guard
/// covers only the links the README itself makes.
///
/// Anchors are stripped, not verified: `Page.md#tasqx-add` is checked as
/// `Page.md`. Verifying anchors would mean modelling GitHub's slugger, and a
/// wrong anchor still lands the reader on the right page.
#[test]
fn wiki_relative_links_point_at_files_that_exist() {
    let dir = wiki_dir();
    let mut checked = 0;
    for (name, text) in pages() {
        let mut rest = text.as_str();
        while let Some(i) = rest.find("](") {
            let tail = &rest[i + 2..];
            let Some(end) = tail.find(')') else { break };
            let target = &tail[..end];
            rest = &tail[end..];
            // Relative paths only; http(s) targets and same-page anchors are
            // not this test's claim.
            if target.starts_with("http") || target.starts_with('#') || target.is_empty() {
                continue;
            }
            let path = target.split('#').next().expect("split yields a first part");
            assert!(
                dir.join(path).exists(),
                "{name} links {target:?}, and {path:?} does not exist relative \
                 to docs/wiki — the repo page 404s right where the wiki points"
            );
            checked += 1;
        }
    }
    // Floor: Home.md alone carries a link per command row. A scan that finds
    // fewer has lost links, not gained tidiness.
    assert!(
        checked >= 30,
        "the link scan checked only {checked} targets"
    );
}

/// Every wiki page must be reachable from Home.md.
///
/// Home.md is the index the README points at. A page no index names still
/// renders, still passes the link guard above, and is still unreachable by
/// anyone who did not already know it existed — which is how a page silently
/// vanishes while staying in the tree.
#[test]
fn home_links_every_wiki_page() {
    let pages = pages();
    let home = &pages
        .iter()
        .find(|(name, _)| name == "Home.md")
        .expect("docs/wiki/Home.md exists")
        .1;
    for (name, _) in &pages {
        if name == "Home.md" {
            continue;
        }
        assert!(
            home.contains(&format!("({name}")),
            "Home.md never links {name} — the page exists but no visitor can \
             find it from the index the README points at"
        );
    }
}
