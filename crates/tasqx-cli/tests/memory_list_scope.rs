//! `tasqx memory list --include-unscoped / --unscoped-only` (D250) through the
//! real binary, on a scratch store with `--no-daemon`.

mod common;

use std::path::PathBuf;
use std::process::Output;

use serde_json::Value;

struct Store {
    dir: PathBuf,
    db: PathBuf,
}

impl Store {
    fn new(tag: &str) -> Store {
        let (dir, db) = common::scratch_store(&format!("memlist-{tag}"));
        Store { dir, db }
    }

    fn run(&self, args: &[&str]) -> Output {
        common::bin(&self.dir, &self.db)
            .args(args)
            .output()
            .expect("run tasqx")
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Sorted titles of the docs `memory list --json <flags>` returns.
    fn titles(&self, flags: &[&str]) -> Vec<String> {
        let mut a = vec!["--json", "memory", "list"];
        a.extend_from_slice(flags);
        let v: Value = serde_json::from_str(&self.ok(&a)).expect("--json prints JSON");
        let mut t: Vec<String> = v["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .map(|d| d["title"].as_str().expect("title").to_string())
            .collect();
        t.sort();
        t
    }
}

fn seeded(tag: &str) -> Store {
    let s = Store::new(tag);
    s.ok(&[
        "memory",
        "add",
        "p doc",
        "body",
        "--project",
        "P",
        "--standing",
    ]);
    s.ok(&[
        "memory",
        "add",
        "q doc",
        "body",
        "--project",
        "Q",
        "--standing",
    ]);
    s.ok(&["memory", "add", "free doc", "body", "--standing"]);
    s
}

#[test]
fn include_unscoped_with_a_project_lists_that_project_and_the_unscoped_docs() {
    let s = seeded("include");
    assert_eq!(
        s.titles(&["--project", "P", "--include-unscoped", "--standing"]),
        vec!["free doc", "p doc"]
    );
    assert_eq!(
        s.titles(&["--project", "P"]),
        vec!["p doc"],
        "without the flag the scope stays strict"
    );
}

#[test]
fn unscoped_only_lists_only_the_unscoped_docs() {
    let s = seeded("only");
    assert_eq!(s.titles(&["--unscoped-only"]), vec!["free doc"]);
}

#[test]
fn contradictory_flag_combinations_exit_non_zero() {
    let s = seeded("refuse");
    // The engine refuses these too; the clap wording pins that the CLI
    // attribute (`requires` / `conflicts_with_all`) is what answers first.
    for (flags, wording) in [
        (vec!["--include-unscoped"], "required arguments"),
        (
            vec!["--unscoped-only", "--project", "P"],
            "cannot be used with",
        ),
        (
            vec!["--unscoped-only", "--include-unscoped"],
            "cannot be used with",
        ),
    ] {
        let mut a = vec!["memory", "list"];
        a.extend_from_slice(&flags);
        let out = s.run(&a);
        assert!(!out.status.success(), "{flags:?} must be refused");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(wording), "{flags:?}: {err}");
    }
}

const ADD: &str = "`tasqx memory add <title> <body>";
const MARK: &str = "`tasqx memory update <id> --standing true` makes a stored one standing.";

/// `memory list <flags>` on a store holding one doc of project P, none standing.
fn listed_with_one_doc_of_p(tag: &str, cases: &[(&[&str], String)]) {
    let s = Store::new(tag);
    s.ok(&["memory", "add", "a doc", "body", "--project", "P"]);
    for (flags, want) in cases {
        let mut args = vec!["memory", "list"];
        args.extend_from_slice(flags);
        assert_eq!(&s.ok(&args), want, "{flags:?}");
    }
}

/// Task #217: a filter that keeps nothing is not an empty store. The line names
/// the filter, and says how to get a doc under it.
#[test]
fn a_scope_that_keeps_nothing_names_the_scope() {
    listed_with_one_doc_of_p(
        "empty-scope",
        &[
            (
                &["--project", "Q"],
                format!("No memory docs in project Q. {ADD} --project <name>` stores one.\n"),
            ),
            (
                &["--project", "Q", "--include-unscoped"],
                format!(
                    "No memory docs in project Q or without a project. \
                     {ADD} --project <name>` stores one.\n"
                ),
            ),
            (
                &["--unscoped-only"],
                format!("No memory docs without a project. {ADD}` stores one.\n"),
            ),
        ],
    );
}

/// Task #217: with `--standing`, in every scope, the line says that no doc is
/// standing and how to make one so.
#[test]
fn a_standing_filter_that_keeps_nothing_says_no_doc_is_standing() {
    let standing = |within: &str, project: &str| {
        format!(
            "No memory doc{within} is standing. {ADD}{project} --standing` stores one, \
             and {MARK}\n"
        )
    };
    listed_with_one_doc_of_p(
        "empty-standing",
        &[
            (&["--standing"], standing("", "")),
            (
                &["--standing", "--unscoped-only"],
                standing(" without a project", ""),
            ),
            (
                &["--standing", "--project", "Q", "--include-unscoped"],
                standing(" in project Q or without a project", " --project <name>"),
            ),
            (
                &["--project", "P", "--standing"],
                standing(" in project P", " --project <name>"),
            ),
        ],
    );
}

#[test]
fn an_empty_store_still_says_there_are_no_memory_docs() {
    let s = Store::new("empty-store");
    assert_eq!(
        s.ok(&["memory", "list"]),
        "No memory docs yet. `tasqx memory add <title> <body>` stores one.\n"
    );
}

/// The count on a page past the end is of the docs the filter kept, so only an
/// unfiltered list may call it what the store holds.
#[test]
fn a_page_past_the_end_counts_what_the_filter_kept() {
    let s = seeded("past-end");
    assert_eq!(
        s.ok(&["memory", "list", "--offset", "9"]),
        "No docs on this page; the store holds 3.\n"
    );
    assert_eq!(
        s.ok(&["memory", "list", "--project", "P", "--offset", "9"]),
        "No docs on this page; the filter keeps 1.\n"
    );
}
