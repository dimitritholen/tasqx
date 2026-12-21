//! Task ids, tags and project names offered out of the store.

use super::support::{
    bin_on, candidates, complete_bash, complete_bash_in, seeded, seeded_values, temp_db, BUDGET,
    GENEROUS, SEEDED_PROJECT, SEEDED_SPACED_PROJECT, SEEDED_TITLE, VAR,
};
use crate::common;
use std::process::Command;

/// The slice's whole point, driven through the REAL callback protocol: `tasqx
/// done <TAB>` against a seeded store must offer the seeded id AND its title.
///
/// **zsh rather than bash**, and that is the load-bearing choice. bash's
/// registration writes candidate VALUES only
/// (`clap_complete-4.6.7/src/env/shells.rs`), so a bash-driven test can prove
/// the id arrives and is structurally incapable of proving the title does —
/// which is the half that turns a column of integers into something a user can
/// choose from. zsh writes `value:help` separated by `$_CLAP_IFS`, so both
/// halves are observable. The protocol is otherwise identical: `$TASQX_COMPLETE`
/// names the shell, `_CLAP_COMPLETE_INDEX` carries the cursor word, and the
/// words follow a `--`.
///
/// A unit test that installs its own fixture provider proves nothing about this:
/// it would demonstrate that a completer this test wrote returns what this test
/// seeded. That mistake was already made on this branch — a fixture on
/// `List::filter` masked the shipped completer for three rebuilds — so the
/// candidates here come out of the binary that ships.
#[test]
fn a_seeded_store_completes_its_task_ids_with_their_titles() {
    let (db, socket) = seeded("task-ids");

    let out = Command::new(common::tasqx_exe())
        .env(VAR, "zsh")
        .env(BUDGET, GENEROUS)
        .env("TASQX_DB", &db)
        .env("TASQX_SOCK", &socket)
        .env("_CLAP_COMPLETE_INDEX", "2")
        .env("_CLAP_IFS", "\n")
        .args(["--", "tasqx", "done", ""])
        .output()
        .expect("run the zsh callback against a seeded store");

    assert_eq!(out.status.code(), Some(0), "the callback must exit 0");
    assert!(
        out.stderr.is_empty(),
        "the callback must never write to stderr, got {:?}",
        String::from_utf8_lossy(&out.stderr)
    );

    let rows: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .filter(|l| !l.trim().is_empty())
        .collect();
    // Two tasks were seeded, so the ids are 1 and 2 in a fresh store.
    assert!(
        rows.iter().any(|r| r == &format!("1:{SEEDED_TITLE}")),
        "`tasqx done <TAB>` must offer the seeded id carrying its title, got {rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.starts_with("2:")),
        "every seeded task must be offered, got {rows:?}"
    );

    // The provider is attached to the id positional and not to the command, so
    // the id must NOT be offered where a task reference is not expected.
    let elsewhere = candidates(&complete_bash(1, &["tasqx", ""]));
    assert!(
        !elsewhere.iter().any(|c| c == "1"),
        "task ids leaked into the subcommand position, got {elsewhere:?}"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// A tag that exists and uniquely matches what was typed is offered, however
/// late it sorts — on BOTH tag surfaces.
///
/// # Why this needs its own store and two hundred and fifty tags
///
/// The candidate cap is a menu bound, and it is only ever correct applied AFTER
/// the user's prefix. Applied before, it silently deletes every name past the
/// two-hundredth in sort order, which reads as "that tag does not exist" while
/// the tag sits on a task. That shipped twice on this branch, in two different
/// shapes, and neither was visible to a three-tag fixture:
///
///  * `+api<TAB>` answered nothing, because `tags_from` truncated the sorted
///    vocabulary before `prefixed` filtered it;
///  * `--tag zeb<TAB>` answered nothing while `+zeb<TAB>` answered `+zebra`,
///    because `--tag` was first attached as an `ArgValueCandidates`, which the
///    engine filters only after the provider has already capped.
///
/// Two tags do the work: one deep inside the alphabetical run and one past its
/// end. Both are asserted through the real binary, because the second failure
/// was a property of which clap seam the argument carries and no in-process test
/// of the provider could have seen it.
#[test]
fn a_tag_past_the_candidate_cap_is_still_offered_for_its_own_prefix() {
    let db = temp_db("cap-order");
    let socket = format!("tasqx-completion-cap-order-{}", std::process::id());

    // One task carrying a vocabulary larger than the cap. The filler sorts
    // first, so anything that caps before filtering loses both probes.
    let filler: Vec<String> = (0..250).map(|i| format!("a{i:03}")).collect();
    let mut args: Vec<&str> = vec!["add", "a task with many tags"];
    for tag in &filler {
        args.push("--tag");
        args.push(tag);
    }
    for probe in [LATE_TAG, LAST_TAG] {
        args.push("--tag");
        args.push(probe);
    }
    let out = bin_on(&db)
        .args(&args)
        .output()
        .expect("seed a task with more tags than the cap");
    assert!(
        out.status.success(),
        "seeding failed: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );

    for (surface, cursor, words) in [
        ("+ sugar", 2, &["tasqx", "add", "+zeb"][..]),
        ("--tag", 4, &["tasqx", "add", "x", "--tag", "zeb"][..]),
        ("-t", 4, &["tasqx", "add", "x", "-t", "zeb"][..]),
    ] {
        let got = complete_bash_in(&db, &socket, cursor, words);
        assert_eq!(
            got.len(),
            1,
            "`{surface}` lost {LAST_TAG:?}, which exists and uniquely matches \
             `zeb`; the cap was applied before the typed word. got {got:?}"
        );
        assert!(got[0].ends_with(LAST_TAG), "got {got:?}");
    }

    // The one inside the run, which the alphabetical cut would also have eaten.
    let got = complete_bash_in(&db, &socket, 2, &["tasqx", "add", "+api"]);
    assert_eq!(got, ["+api"], "`+api<TAB>` lost a tag that is on a task");

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// Sorts after the whole `a000..a249` filler but before [`LAST_TAG`], and is the
/// spelling `tag_names`'s own doc uses for the failure it warns about.
const LATE_TAG: &str = "api";
/// Sorts last, so it is the first thing any cap-before-filter loses.
const LAST_TAG: &str = "zebra";

/// Project names reach every surface whose value IS a project name, driven
/// through the real binary and the real protocol.
///
/// `use` is in here because it is the surface a list written from memory
/// forgets: it is the only project-valued POSITIONAL, and the value it takes is
/// spelled `name` rather than `project` in the derive tree.
/// `candidates::tests::every_project_valued_arg_offers_project_names` is what
/// keeps the set complete; this is what proves the wire works at all.
#[test]
fn a_seeded_store_completes_project_names() {
    let (db, socket) = seeded_values("projects");

    for (cursor, words) in [
        (4, &["tasqx", "add", "x", "--project", ""][..]),
        (5, &["tasqx", "modify", "1", "x", "--project", "wo"][..]),
        (2, &["tasqx", "use", "wo"][..]),
        (4, &["tasqx", "chart", "burndown", "--project", ""][..]),
    ] {
        let got = complete_bash_in(&db, &socket, cursor, words);
        assert!(
            got.iter().any(|c| c == SEEDED_PROJECT),
            "`{words:?}` must offer the seeded project, got {got:?}"
        );
    }

    // `chart burndown` (#663/D173) ALSO takes the filter positional, kept
    // alongside `--project` (review finding: dropping the flag was a
    // breaking change the ruling never asked for) — its `project:`
    // candidates are the COMPOSED form `filter_words()`'s other attachments
    // offer.
    let got = complete_bash_in(&db, &socket, 3, &["tasqx", "chart", "burndown", "project:"]);
    assert!(
        got.iter()
            .any(|c| c == &format!("project:{SEEDED_PROJECT}")),
        "`chart burndown project:<TAB>` must offer the seeded project, got {got:?}"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The capture-sugar dispatcher, prefix by prefix, in `add`'s title position and
/// `modify`'s rest.
///
/// Every prefix is asserted in one test on purpose. The failure this whole seam
/// is built against is a dispatcher that serves some prefixes and not others —
/// four of five working "looks finished" — so the prefixes are checked together
/// and a partial answer is one red test rather than four green ones and a gap.
#[test]
fn the_capture_sugar_dispatcher_answers_by_prefix() {
    let (db, socket) = seeded_values("sugar");

    for (cursor, words) in [
        (2, &["tasqx", "add", "+"][..]),
        // `modify`'s tail is the same parser, so it must be the same menu.
        (3, &["tasqx", "modify", "1", "+"][..]),
    ] {
        let got = complete_bash_in(&db, &socket, cursor, words);
        assert_eq!(
            got,
            ["+api", "+docs"],
            "`{words:?}` must offer the seeded tags, got {got:?}"
        );
    }

    // Both spellings of the project key, each answering in the spelling it was
    // typed with — the candidate replaces the whole word, so rewriting `proj:`
    // to `project:` would change what the user chose to type.
    assert_eq!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "add", "project:"]),
        ["project:work"]
    );
    assert_eq!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "add", "proj:wo"]),
        ["proj:work"]
    );

    // `!` needs no store at all: the vocabulary is `Priority::SPELLINGS`.
    //
    // Three candidates, not seven, matching what `--priority` shows: the long
    // spellings are hidden by the same rule `priority_parser` hides them with.
    assert_eq!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "add", "!"]),
        ["!H", "!M", "!L"]
    );

    // Hidden is not deleted, and that had to be measured rather than reasoned
    // about: clap's engine drops hidden candidates whenever a visible one
    // survives, and an earlier comment argued from that rule that hiding these
    // would make them unreachable. It does not — `complete_option` contributes
    // nothing for a non-empty word that does not start with `-`, so there is no
    // visible flag to trigger the drop. This assertion is what keeps that fact
    // pinned to the binary rather than to a comment.
    assert_eq!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "add", "!hi"]),
        ["!high"]
    );
    assert_eq!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "add", "!me"]),
        ["!medium", "!med"]
    );

    // And the half that keeps the menu out of the way: a bare title word is not
    // completable and must stay that way. Empty rather than "no sugar
    // candidates" because clap offers no flags for a non-empty word that does
    // not start with a dash — measured, and asserted as measured.
    for prose in ["zzq", "Ship", "project::config"] {
        let got = complete_bash_in(&db, &socket, 2, &["tasqx", "add", prose]);
        assert!(
            got.is_empty(),
            "`add {prose}<TAB>` is title text and must offer nothing, got {got:?}"
        );
    }

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// A project a shell would split into two words is NOT offered — on any surface
/// — and that is a decision, not a lost row.
///
/// The last assertion is what makes this test honest: the project is read back
/// out of the store first, so a seeding failure cannot masquerade as the
/// withholding under test. Read `candidates::deliverable_as_one_word` for why
/// the alternatives are worse; the short version is that the candidate would
/// arrive at the command line as `--project home renovation`, which clap reads
/// as the project `home` plus two title words, at exit 0.
#[test]
fn a_project_name_a_shell_would_split_is_never_offered() {
    let (db, socket) = seeded_values("unquotable");

    let listed = bin_on(&db)
        .arg("projects")
        .output()
        .expect("list the projects back");
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains(SEEDED_SPACED_PROJECT),
        "precondition: the store really holds {SEEDED_SPACED_PROJECT:?}"
    );

    for (cursor, words) in [
        (4, &["tasqx", "add", "x", "--project", ""][..]),
        (4, &["tasqx", "add", "x", "--project", "home"][..]),
        (2, &["tasqx", "use", ""][..]),
        (2, &["tasqx", "add", "project:"][..]),
        (2, &["tasqx", "add", "project:home"][..]),
    ] {
        let got = complete_bash_in(&db, &socket, cursor, words);
        assert!(
            got.iter().all(|c| !c.contains("home")),
            "`{words:?}` offered a project a shell would split into two words, \
             which completes to a command that files the task somewhere else. \
             got {got:?}"
        );
    }

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The property that makes the whole slice worth having: **every candidate the
/// dispatcher offers, typed as the shell would insert it, produces the command
/// the user was reaching for.**
///
/// This is the quoting rule, checked rather than asserted in prose. `sugar.rs`
/// documents ONE quoting rule shared with the read-side grammar, and its
/// consequence for completion is blunt: a candidate is inserted verbatim, so a
/// candidate containing a space arrives as two words and means something else.
/// The other half of that rule — that a candidate with no space arrives whole —
/// is what this proves, by taking the strings the callback really returned and
/// handing them to the real `add` as single argv elements, which is exactly the
/// shape a shell produces for an unquoted word.
///
/// A weaker version of this test would seed a project, offer it and assert the
/// candidate string looks right. That checks the menu against itself. The
/// assertion here is on the STORE, one command later.
#[test]
fn every_offered_candidate_produces_the_command_it_promises() {
    let (db, socket) = seeded_values("round-trip");

    let add = |sugar: &str| -> serde_json::Value {
        let out = bin_on(&db)
            .args(["--json", "add", "a round trip"])
            // SPLIT, deliberately, and this is the whole fidelity of the test.
            // A shell inserts a candidate verbatim and then word-splits the line,
            // so an unquoted candidate reaches argv as one element per run of
            // non-space characters. Passing the candidate as a single element
            // would silently repair the exact failure that
            // `deliverable_as_one_word` exists to prevent, and this test would
            // then pass for a provider that offered `project:home renovation`.
            .args(sugar.split_whitespace())
            .output()
            .expect("add a task using the completed word");
        assert!(
            out.status.success(),
            "`add {sugar:?}` was refused: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        let added: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("add prints one JSON object");
        let id = added["short_id"].to_string();
        let shown = bin_on(&db)
            .args(["--json", "show", &id])
            .output()
            .expect("read the task back");
        serde_json::from_slice(&shown.stdout).expect("show prints one JSON object")
    };

    for candidate in complete_bash_in(&db, &socket, 2, &["tasqx", "add", "project:"]) {
        let task = add(&candidate);
        assert_eq!(
            task["project"], SEEDED_PROJECT,
            "the candidate {candidate:?} did not file the task under its project"
        );
        // The title must survive intact: a candidate the shell split would leave
        // its remainder in the title, which is the quiet half of that failure.
        assert_eq!(task["title"], "a round trip");
    }

    for candidate in complete_bash_in(&db, &socket, 2, &["tasqx", "add", "+"]) {
        let task = add(&candidate);
        let want = candidate.trim_start_matches('+');
        assert!(
            task["tags"]
                .as_array()
                .is_some_and(|t| t.iter().any(|v| v == want)),
            "the candidate {candidate:?} did not apply the tag {want:?}, got {:?}",
            task["tags"]
        );
        assert_eq!(task["title"], "a round trip");
    }

    for candidate in complete_bash_in(&db, &socket, 2, &["tasqx", "add", "!"]) {
        let task = add(&candidate);
        assert!(
            task["priority"].is_string(),
            "the candidate {candidate:?} set no priority"
        );
        assert_eq!(task["title"], "a round trip");
    }

    // And the flag surface, where the candidate is the whole value.
    for candidate in complete_bash_in(&db, &socket, 4, &["tasqx", "add", "x", "--project", ""]) {
        let out = bin_on(&db)
            .args(["--json", "add", "flagged", "--project"])
            // Split for the same reason as above: this is what the shell hands
            // clap when the candidate is inserted unquoted.
            .args(candidate.split_whitespace())
            .output()
            .expect("add a task using the completed project");
        assert!(
            out.status.success(),
            "`--project {candidate:?}` was refused"
        );
        let added: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("add prints one JSON object");
        assert_eq!(added["project"], candidate);
    }

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}
