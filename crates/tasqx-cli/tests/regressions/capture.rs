//! What `add`, `tag` and `untag` make of the words and sugar they are given.

use super::support::{bin, fresh_config_dir};

/// C6: `tasqx add "urgent thing" '!urgent'` exited 0 with priority `null` and a
/// title that did not contain the word either — the token evaporated.
///
/// `normalize_prio` returned `None` for anything outside h/m/l while the `!`
/// branch consumed the token unconditionally, so a typo'd priority was neither
/// applied, nor reported, nor even left in the title to notice later. The same
/// value spelled `--priority urgent` was already a `bad_request` (the core
/// validates it per D28), so one field had two answers depending on how it was
/// typed — the D13 rule that a token means one thing, broken across spellings.
///
/// Through the real binary because the exit code and stderr are the contract; a
/// unit test can only pin the parser, not what reaches the terminal.
#[test]
fn an_invalid_priority_sugar_token_is_refused_not_dropped() {
    let dir = fresh_config_dir("bad-prio");
    let run = |args: &[&str]| -> std::process::Output {
        bin("bad-prio", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["add", "urgent thing", "!urgent"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "an invalid priority must be bad_request, like --priority"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("urgent"),
        "the error must name the offending value: {err}"
    );
    assert!(
        err.contains("!high") && err.contains("!low"),
        "and list the way out: {err}"
    );

    // Refused at the door means nothing was written — not a task named after
    // the typo, and not one silently missing the priority that was asked for.
    // A fresh config dir has never held a task, so `list` answers with the
    // onboarding hint (#233) rather than the bare "No tasks." a filter that
    // matched nothing would get — either way, the assertion is that nothing
    // from the refused `add` shows up.
    let s = String::from_utf8_lossy(&run(&["list"]).stdout).to_string();
    assert!(
        s.contains("No tasks") && !s.contains("urgent thing"),
        "a refused add must store nothing: {s}"
    );

    // `modify` shares the parser, so it must share the answer (D13).
    assert!(run(&["add", "real task"]).status.success());
    let out = run(&["modify", "1", "!urgent"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "modify must refuse the same token"
    );

    // The valid spellings, both short and long, still work on both verbs.
    assert!(run(&["add", "high one", "!h"]).status.success());
    assert!(run(&["modify", "1", "!medium"]).status.success());
    let s = String::from_utf8_lossy(&run(&["list", "--json"]).stdout).to_string();
    assert!(
        s.contains("\"priority\": \"H\""),
        "!h must still set H: {s}"
    );
    assert!(
        s.contains("\"priority\": \"M\""),
        "!medium must still set M: {s}"
    );
}

/// #52 — `tag`/`untag` end to end, through the real binary.
///
/// The binary and not a unit test, for three reasons that all live above the
/// engine: the exit code a script branches on (4 for a tag the task does not
/// have), the tag *vocabulary* — argv is where `+api` and `api` have to become
/// one name — and the fact that a verb reaches its handler at all. DESIGN listed
/// `tag`/`untag` as shipped MVP while `tasqx tag --help` failed, which is
/// exactly the shape a test below the argv layer cannot see.
#[test]
fn tag_and_untag_agree_with_sugar_and_refuse_a_tag_the_task_lacks() {
    let dir = fresh_config_dir("tagverb");
    let run = |args: &[&str]| bin("tagverb", &dir).args(args).output().expect("run tasqx");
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
    ok(&["add", "paint the hall"]);

    // The two spellings must name ONE tag. `+api` sent verbatim would create a
    // tag literally called `+api`: invisible beside the `api` the `modify +tag`
    // sugar writes, and unreachable by the `+api` filter token that reads it.
    ok(&["tag", "1", "+api", "api", "release"]);
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""api""#) && !shown.contains(r#""+api""#),
        "`+api` and `api` must be one tag, stored without the sigil: {shown}"
    );
    assert_eq!(
        shown.matches(r#""api""#).count(),
        1,
        "the duplicate must collapse rather than being stored twice: {shown}"
    );

    // The human line names what changed AND what remains: "tags: +release" on
    // its own is the line a removal that did nothing would also print.
    let removed = ok(&["untag", "1", "api"]);
    assert!(
        removed.contains("untagged") && removed.contains("+api"),
        "the removal line must name the tag it took: {removed}"
    );
    assert!(
        removed.contains("+release"),
        "and the set that remains: {removed}"
    );

    // D52: a tag the task does not have is exit 4, and nothing is removed.
    let miss = run(&["untag", "1", "release", "blockign"]);
    assert_eq!(
        miss.status.code(),
        Some(4),
        "a tag the task lacks must not answer ok; stdout was {}",
        String::from_utf8_lossy(&miss.stdout)
    );
    let stderr = String::from_utf8_lossy(&miss.stderr);
    assert!(
        stderr.contains("blockign") && stderr.contains("release"),
        "the refusal must name the missing tag and the real ones: {stderr}"
    );
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""release""#),
        "the removable half of an all-or-nothing call must survive it: {shown}"
    );

    // A bare `+` names no tag. In `add` it falls through to the title (C6);
    // here there is no title, so the choice is a refusal or a silent deletion.
    let bare = run(&["tag", "1", "+"]);
    assert_eq!(
        bare.status.code(),
        Some(2),
        "a bare `+` must be refused, not silently dropped"
    );
}

/// #228.15: `import -` reads canonical JSON from stdin, so `tasqx add -` reads
/// like the same convention — but `add` never looked at stdin, and silently
/// filed a task literally titled "-", swallowing whatever had been piped in.
#[test]
fn add_dash_refuses_rather_than_filing_a_task_named_dash() {
    let dir = fresh_config_dir("add-dash");
    let out = bin("add-dash", &dir)
        .arg("add")
        .arg("-")
        .output()
        .expect("run tasqx add -");
    assert!(
        !out.status.success(),
        "`add -` must not succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("import"),
        "the refusal must point at `import -`, which already owns stdin: {stderr}"
    );

    let list = bin("add-dash", &dir)
        .args(["list", "--json"])
        .output()
        .expect("run tasqx list");
    let v: serde_json::Value =
        serde_json::from_slice(&list.stdout).expect("`list --json` must be one JSON document");
    let tasks = v["tasks"].as_array().expect("tasks array");
    assert!(
        tasks.iter().all(|t| t["title"] != "-"),
        "no task titled \"-\" may exist after a refused `add -`: {tasks:?}"
    );
}

/// #229 item 11: a tab or a newline in a task title used to be deleted by
/// `render::san` rather than replaced, welding the text on either side into
/// one different-looking word — `"a\tb"` printed as `"ab"`, `"line1\nline2"`
/// as `"line1line2"` — in both `list` and `show`. ESC is correctly stripped
/// (D19 holds); TAB and newline must now render as a visible separator space
/// instead of vanishing.
#[test]
fn a_tab_or_newline_in_a_title_becomes_a_space_not_a_vanished_separator() {
    let dir = fresh_config_dir("title-tab-newline");
    let add_tab = bin("title-tab-newline", &dir)
        .args(["add", "a\tb"])
        .output()
        .expect("run tasqx add");
    assert!(add_tab.status.success());
    let add_nl = bin("title-tab-newline", &dir)
        .args(["add", "line1\nline2"])
        .output()
        .expect("run tasqx add");
    assert!(add_nl.status.success());

    let list = bin("title-tab-newline", &dir)
        .args(["list"])
        .output()
        .expect("run tasqx list");
    let stdout = String::from_utf8_lossy(&list.stdout);
    assert!(
        !stdout.contains("ab") || stdout.contains("a b"),
        "a tab must not be dropped, welding the title into \"ab\":\n{stdout}"
    );
    assert!(
        !stdout.contains("line1line2"),
        "a newline must not be dropped, welding the title into \"line1line2\":\n{stdout}"
    );
    assert!(
        stdout.contains("a b") && stdout.contains("line1 line2"),
        "tab and newline must render as a visible separator space:\n{stdout}"
    );
}

/// #139/D108: `add test task deadline:friday` used to fold `deadline:friday`
/// into the title silently, exit 0, with nothing telling the caller `deadline`
/// is not a recognized sugar key — reproduced against the real binary before
/// this landed. `add` still exits 0 and still stores the word verbatim (a
/// blanket refusal would break `recur::advance_once`/`note:`/`C:\path`/ratios
/// typed as prose); the only change is a stderr warning naming what looked
/// like sugar.
///
/// Unquoted, separate argv words — `test`, `task`, `deadline:friday` — on
/// purpose: `declined_key_shape` only scrutinises a single suspicious WORD
/// with no internal whitespace of its own (#156's rule, shared by D108), so a
/// user's `tasqx add "test task deadline:friday"` (one shell-quoted title)
/// stays exactly as unscrutinised as it already was — a multi-word sentence
/// containing a colon is unambiguously prose either way.
#[test]
fn add_warns_on_stderr_for_an_unrecognized_sugar_looking_key_but_still_succeeds() {
    let dir = fresh_config_dir("add-declined-key-warns");
    let out = bin("add-declined-key-warns", &dir)
        .args(["add", "test", "task", "deadline:friday"])
        .output()
        .expect("run add");
    assert!(
        out.status.success(),
        "add must still exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("deadline:friday"),
        "the word must still be stored in the title, exactly as before D108"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("deadline") && err.contains("looks like sugar"),
        "stderr must warn about the declined key: {err}"
    );

    // Real prose a blanket refusal would have broken stays silent on stderr,
    // in the same unquoted, separate-argv-word shape.
    let quiet = bin("add-declined-key-warns", &dir)
        .args(["add", "fix", "recur::advance_once"])
        .output()
        .expect("run add");
    assert!(quiet.status.success());
    assert!(
        String::from_utf8_lossy(&quiet.stderr).is_empty(),
        "a Rust path must not trigger the sugar warning: {}",
        String::from_utf8_lossy(&quiet.stderr)
    );
}
