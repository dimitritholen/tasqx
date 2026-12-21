//! Which tasks a filter selects, in every way it can be spelled.

use super::support::{bin, db_path, fresh_config_dir};

/// N1c — THE INVARIANT THE WHOLE CLUSTER WAS MISSING: three spellings of one
/// filter must select the same rows.
///
/// Every regression in this area came from a test that covered one spelling and
/// not its sibling. `from_argv` was fixed against argv given as separate words
/// and broke the single quoted argument; the argv pre-pass was fixed against
/// filter tokens and broke `-h`; the two shell spellings of a spaced value were
/// asserted against each other in a unit test that built the split itself. One
/// example per behaviour is not a guard, so this is a corpus crossed with every
/// spelling, and the crossing is the test:
///
///   (i)   the filter as ONE argv element   — `tasqx list "(+api or +web)"`
///   (ii)  the same as SEVERAL argv words   — `tasqx list ( +api or +web )`
///   (iii) the same string to `task.list`   — the JSON API, no clap in front
///
/// (i) and (iii) send byte-identical filter strings and so pin the CLI plumbing
/// between them: `from_argv`, the dash pre-pass and `unescape`. (ii) pins the
/// join. All three run the REAL BINARY, because every bug here lived in argv
/// handling and a unit test that hand-builds the token list encodes the buggy
/// split as its own input.
///
/// Cases that are expected to FAIL are asserted as failures rather than left
/// out — the shell-stripped `project:Home Renovation` is refused since N1a, and
/// omitting it would let a future re-introduction of the guessing heuristic
/// pass this test.
#[test]
fn one_filter_selects_one_set_of_rows_in_every_spelling() {
    use std::io::Write;
    let dir = fresh_config_dir("spelling-invariant");
    let run = |args: &[&str]| -> std::process::Output {
        bin("spelling-invariant", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    // The store. Titles are the identity this test compares on, so they are
    // distinct words that cannot appear in each other.
    ok(&["init", "Home Renovation"]);
    ok(&["init", "Work"]);
    ok(&["add", "alpha", "--project", "Work", "+api", "due:tomorrow"]);
    ok(&["add", "bravo", "--project", "Work", "+api", "+web"]);
    ok(&["add", "charlie", "--project", "Work", "+web"]);
    ok(&[
        "add",
        "delta",
        "--project",
        "Home Renovation",
        r#"+"needs(paint)""#,
    ]);
    ok(&["add", "echo", "--project", "Work", "+api"]);
    ok(&["done", "5"]);

    // Titles of the rows a `list --json` payload selected, sorted so the
    // comparison is about membership and not about ordering — which is a
    // separate contract with its own tests.
    let titles = |stdout: &[u8]| -> Vec<String> {
        let v: serde_json::Value =
            serde_json::from_slice(stdout).expect("list --json emits one object");
        let mut t: Vec<String> = v["tasks"]
            .as_array()
            .expect("a tasks array")
            .iter()
            .map(|r| r["title"].as_str().expect("a title").to_string())
            .collect();
        t.sort();
        t
    };

    // (iii) the same filter string with no clap in front of it at all.
    let via_api = |filter: &str| -> serde_json::Value {
        let mut child = bin("spelling-invariant", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let env = serde_json::json!({
            "tasqx": "1", "id": "n1c", "method": "task.list",
            "params": {"filter": filter},
        });
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(env.to_string().as_bytes())
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        serde_json::from_slice(&out.stdout).expect("one JSON response")
    };

    // Each case is the MULTI-WORD spelling; the single-argument spelling is its
    // join. A word may itself carry literal quotes — that is the spelling the
    // tool teaches for a value containing a space, and it is the one thing the
    // shell hands through unchanged.
    let corpus: [&[&str]; 9] = [
        &["+api"],                         // a bare tag
        &["+api", "+web"],                 // two tags, implicit AND
        &["(", "+api", "or", "+web", ")"], // grouping with parens and `or`
        &["(+api", "or", "+web)"],         // parens glued to their operands
        &["status:done"],                  // a status predicate
        &["due.before:+1y"],               // a date bound (widest, so the day cannot matter)
        &[r#"project:"Home Renovation""#], // a project name containing a space
        &[r#"+"needs(paint)""#],           // a tag containing a paren (D172: never a space)
        &["-api"],                         // an exclusion, the one-dash grammar
    ];

    for words in corpus {
        let joined = words.join(" ");

        // (ii) several bare argv words.
        let mut argv = vec!["list", "--json"];
        argv.extend_from_slice(words);
        let many = run(&argv);
        assert!(
            many.status.success(),
            "{words:?} as words failed: {}",
            String::from_utf8_lossy(&many.stderr)
        );
        let many = titles(&many.stdout);

        // (i) one argv element.
        let one = run(&["list", "--json", &joined]);
        assert!(
            one.status.success(),
            "{joined:?} as one arg failed: {}",
            String::from_utf8_lossy(&one.stderr)
        );
        let one = titles(&one.stdout);

        // (iii) the JSON API.
        let api = via_api(&joined);
        assert_eq!(
            api["ok"], true,
            "{joined:?} must be accepted by the API too: {api}"
        );
        let mut api: Vec<String> = api["result"]["tasks"]
            .as_array()
            .expect("a tasks array")
            .iter()
            .map(|r| r["title"].as_str().expect("a title").to_string())
            .collect();
        api.sort();

        assert_eq!(
            one, many,
            "{words:?}: one argv element and several must select the same rows"
        );
        assert_eq!(
            one, api,
            "{joined:?}: the CLI and the API must select the same rows"
        );
        // A filter that selects nothing everywhere would satisfy the three
        // equalities while proving nothing, which is how a broken tokenizer
        // could hide here.
        assert!(
            !one.is_empty(),
            "{words:?} must select at least one row, got nothing"
        );
    }

    // The stripped spelling is not guessed back into one value, in any spelling
    // (N1a: the guess was also a valid reading of a whole expression). Since
    // D210 the stray word is a title term, so `project:Home Renovation` is the
    // project `Home` AND a title term, and `Home` is no project: the existing
    // unknown-project refusal (exit 4) is what stops it, on every door.
    for words in [&["project:Home", "Renovation"][..]] {
        let joined = words.join(" ");
        let mut argv = vec!["list"];
        argv.extend_from_slice(words);
        for out in [run(&argv), run(&["list", &joined])] {
            assert_eq!(
                out.status.code(),
                Some(4),
                "{joined:?} must be refused, not answered"
            );
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                err.contains("no project named Home"),
                "{joined:?} must name the project it could not find: {err}"
            );
        }
        let api = via_api(&joined);
        assert_eq!(
            api["ok"], false,
            "{joined:?} must be refused on the API too: {api}"
        );
    }
    // The stripped TAG form no longer errors (D210: `paint` is a title term),
    // but it must still not select the spaced-tag row, in either argv spelling,
    // and it says so on stderr.
    for out in [
        run(&["list", "+needs", "paint"]),
        run(&["list", "+needs paint"]),
    ] {
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("painted"),
            "the stripped tag form must not select the spaced tag: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(r#"+"needs paint""#),
            "and it must hint the quoted spelling: {out:?}"
        );
    }

    // No output on any of those paths may carry the pre-pass sentinel, which is
    // the failure mode the dash escape has already leaked three times.
    let out = run(&["list", "--json", "-api"]);
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains('\u{1}'),
        "sentinel leaked to stdout"
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains('\u{1}'),
        "sentinel leaked to stderr"
    );
}

/// #149 — `tasqx list "$FILTER"` is the shape of every wrapper script and
/// every agent-generated command, and an unset or empty `$FILTER` hands `list`
/// a single empty-string argument rather than none at all. Bare `tasqx list`
/// (an EMPTY argv slice) takes the `@working` default; `tasqx list ""` (one
/// element, empty) reached `from_argv` instead, joined to the literal empty
/// string, and D27/D35's "empty filter means no filtering" fired — silently
/// widening "my open work" to the whole store, done and cancelled rows
/// included, with the same header and no status column to tell the two
/// answers apart.
#[test]
fn an_empty_filter_argument_takes_the_same_default_as_no_argument_at_all() {
    let dir = fresh_config_dir("empty-filter");
    let run = |args: &[&str]| {
        bin("empty-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["add", "open task", "--project", "work"]);
    ok(&["add", "closed task", "--project", "work"]);
    // A fresh store mints predictably (D4): the two adds above are #1 and #2.
    ok(&["done", "2"]);

    let bare = ok(&["list"]);
    let quoted_empty = ok(&["list", ""]);
    assert_eq!(
        quoted_empty, bare,
        "`list \"\"` must render exactly what bare `list` does — the working \
         set, not the whole store: bare={bare:?} quoted_empty={quoted_empty:?}"
    );
    assert!(
        !quoted_empty.contains("closed task"),
        "`list \"\"` must not surface a done task the bare default hides: {quoted_empty}"
    );
}

/// #153/D109: `tasqx list project:FIN-9695` (wrong case) or
/// `project:nope-does-not-exist` used to print `No tasks.` at exit 0 — both
/// reproduced against the real binary before this landed, the same silence
/// `status:pendign` answered before D34. `project:` in a filter is now
/// validated against the live projects table, case-sensitive exact match
/// only, exit 4 naming the typo — mirroring D23's write-side guarantee.
#[test]
fn list_refuses_an_unknown_or_wrong_case_project_filter() {
    let dir = fresh_config_dir("list-project-filter-typo");
    let run = |args: &[&str]| {
        bin("list-project-filter-typo", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "FIN-9695"]).status.success());
    assert!(run(&["add", "a task", "project:FIN-9695"]).status.success());

    // Wrong case.
    let wrong_case = run(&["list", "project:fin-9695"]);
    assert_eq!(
        wrong_case.status.code(),
        Some(4),
        "wrong case must be not_found"
    );
    assert!(
        String::from_utf8_lossy(&wrong_case.stderr).contains("fin-9695"),
        "{}",
        String::from_utf8_lossy(&wrong_case.stderr)
    );

    // Genuinely unknown.
    let unknown = run(&["list", "project:nope-does-not-exist"]);
    assert_eq!(
        unknown.status.code(),
        Some(4),
        "unknown name must be not_found"
    );

    // The exact, correctly-cased name still works, unaffected.
    let good = run(&["list", "project:FIN-9695"]);
    assert!(good.status.success());
    assert!(String::from_utf8_lossy(&good.stdout).contains("a task"));

    // `status:` still errors on a genuine typo too — the two vocabularies now
    // agree, which is the whole point.
    let bad_status = run(&["list", "status:nonsense"]);
    assert_eq!(
        bad_status.status.code(),
        Some(2),
        "status: is bad_request, not not_found"
    );
}

/// D210 / #1119: `tasqx list foo bar` was `unknown filter token`; a bare word is
/// now a case-insensitive title substring, several are ANDed, a quoted phrase is
/// one substring, and `status:any` lifts the status restriction.
#[test]
fn list_matches_title_words_and_status_any_sees_closed_tasks() {
    let dir = std::env::temp_dir().join(format!("tasqx-reg-title-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("config dir");
    let tag = "title-terms";
    let _ = std::fs::remove_file(db_path(tag));
    let run = |args: &[&str]| {
        let out = bin(tag, &dir).args(args).output().expect("run tasqx");
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run(&["add", "Weekly planning review"]);
    run(&["add", "Memory explorer polish"]);
    run(&["add", "Review memory"]);
    run(&["add", "Old closed chore"]);
    run(&["done", "4"]);

    let s = run(&["list", "weekly", "REVIEW"]);
    assert!(s.contains("Weekly planning review"), "{s}");
    assert!(!s.contains("Memory explorer"), "{s}");
    let s = run(&["list", "memory explorer"]);
    assert!(s.contains("Memory explorer polish"), "{s}");
    assert!(
        !s.contains("Review memory"),
        "one phrase, not two words: {s}"
    );
    let s = run(&["list", "title:CHORE"]);
    assert!(
        s.contains("Old closed chore"),
        "title: is the explicit key: {s}"
    );
    let s = run(&["list", "chore", "status:any"]);
    assert!(s.contains("Old closed chore"), "status:any sees done: {s}");
    let s = run(&["list", "chore", "status:all"]);
    assert!(s.contains("Old closed chore"), "status:all too: {s}");
}
