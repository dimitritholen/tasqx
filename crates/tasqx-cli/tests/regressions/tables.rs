//! Tables stay aligned, fit the terminal and hedge a cut word only when they
//! should.

use super::support::{bin, fresh_config_dir};

/// The truncation hedge fired when truncation was IMPOSSIBLE.
///
/// `tasqx add task project:Zzz` has nothing after the `project:` token, so the
/// tokenizer cut nothing off — `Zzz` is exactly what the user typed. Answering
/// it with "that is only the part before the first space, so a name with spaces
/// must be quoted" describes a cut that did not happen, and sends the user
/// hunting for a longer project name that never existed. The hedge is right
/// only when a following word could have been swallowed.
///
/// Driven through the real binary and in BOTH argument orders, because the
/// distinguishing fact is a token's POSITION in argv, which is precisely what a
/// hand-built Vec in a unit test would encode rather than test.
#[test]
fn the_truncation_hedge_only_fires_when_a_word_could_have_been_cut() {
    let dir = fresh_config_dir("cut-hedge");
    let hedge = "must be quoted";

    // Nothing follows the token: no cut was possible, so no hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "task", "project:Zzz"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains("no project named"),
        "expected the not-found error, got: {err}"
    );
    assert!(
        !err.contains(hedge),
        "nothing followed `project:Zzz`, so nothing could have been cut: {err}"
    );
    assert!(
        err.contains("tasqx init"),
        "the create-it advice is the whole point of the message: {err}"
    );

    // A word DOES follow: the tokenizer may well have eaten it, so hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:Zzz", "more"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(hedge),
        "`more` could have been the rest of the name, so the hedge must stay: {err}"
    );

    // Same shape, other order: the trailing word is the title, not a fragment
    // candidate only when it precedes. `project:` first must still hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:Zzz", "big", "job"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(hedge),
        "two following words, still a possible cut: {err}"
    );

    // Quoted whole: no hedge regardless of what follows.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:\"Zzz\"", "more"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        !err.contains(hedge),
        "a quoted name is whole by construction: {err}"
    );
}

/// P3a: the terminal table padded and truncated by CHAR COUNT, so a CJK or
/// emoji title shifted every column to its right and `tasqx list` stopped being
/// a table.
///
/// This drives the REAL BINARY rather than the renderer, because the finding is
/// about bytes reaching a terminal: the titles travel through argv, through the
/// store, through JSON and back out through the render path, and a unit test
/// that hands the renderer a `Value` skips every one of those. Width is measured
/// with `unicode_width` directly rather than through the CLI's own helper, so a
/// wrong width function cannot make its own output look right.
#[test]
fn the_task_table_stays_aligned_when_a_title_is_not_ascii() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("wide-table");
    let run = |args: &[&str]| {
        bin("wide-table", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);

    // One entry per way a char count and a cell count can disagree: two-cell
    // ideographs, a zero-cell combining mark, a five-char/two-cell emoji ZWJ
    // sequence, and a two-char/two-cell skin-tone cluster. Plus a CJK title long
    // enough that it MUST be truncated, which is where a char-counting truncate
    // overflowed the column by 33 cells.
    let titles = [
        "plain ascii",
        "\u{6f22}\u{5b57}\u{30c6}\u{30b9}\u{30c8}",
        "e\u{301}accent",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466} family",
        "\u{1f44d}\u{1f3fd} thumb",
        &"\u{4e2d}\u{6587}".repeat(30),
    ];
    for t in titles {
        let out = run(&["add", t]);
        assert!(
            out.status.success(),
            "add {t:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out = run(&["list"]);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    // Summary, blank, header — the three lines `render::task_table` draws
    // before its first row.
    const CHROME: usize = 3;
    let rows: Vec<&str> = stdout.lines().skip(CHROME).take(titles.len()).collect();
    assert_eq!(
        rows.len(),
        titles.len(),
        "expected one row per task:\n{stdout}"
    );

    // Every task carries the same project, due and tags, so the rows differ
    // ONLY in the title — equal display width is exactly "the title column held
    // its 36 cells". The header is included: a table whose rows agree with each
    // other but not with their own column labels is still misaligned.
    let want = rows[0].width();
    for (row, title) in rows.iter().zip(titles) {
        assert_eq!(
            row.width(),
            want,
            "row for {title:?} is {} cells, not {want}:\n{stdout}",
            row.width()
        );
    }
    let header = stdout.lines().nth(CHROME - 1).expect("header");
    let project_col = header.find("PROJECT").expect("PROJECT header");
    let project_col = header[..project_col].width();
    for (row, title) in rows.iter().zip(titles) {
        let at = row
            .find("work")
            .unwrap_or_else(|| panic!("no project cell for {title:?}"));
        assert_eq!(
            row[..at].width(),
            project_col,
            "the PROJECT column moved for {title:?}:\n{stdout}"
        );
    }
}

/// P3b: `tasqx why` printed `age  -0.00`. The age term is
/// `(age_days * 0.01).min(1.0)` over `age_days = (-age).max(0.0)`, and a task
/// created inside the second the clock is read has `age == 0.0` — so the
/// negation hands `max` two zeros that compare equal and it is free to return
/// the `-0.0`, which the multiply carries and `{:.2}` faithfully prints,
/// telling the reader a term subtracted urgency when it contributed none.
///
/// The unit test in `render` is the one that can SCHEDULE the value; this is the
/// end-to-end backstop over the whole path, on the input that produced it in the
/// original report — a task created a moment ago.
#[test]
fn why_prints_no_negative_zero_component() {
    let dir = fresh_config_dir("why-negzero");
    let run = |args: &[&str]| {
        bin("why-negzero", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);
    run(&["add", "fresh"]);

    let out = run(&["why", "1"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("age"),
        "no age component to check:\n{stdout}"
    );
    assert!(
        !stdout.contains("-0"),
        "a component rendered as negative zero:\n{stdout}"
    );
}

/// #352: every table `tasqx` prints fits the terminal it is printed on.
///
/// `projects` laid itself out with `format!("{:<7}  {:<24}  {:<9}  {}")` and an
/// unbounded DESCRIPTION, `config list` sized to its content and never to the
/// terminal, `report` read the width but kept every numeric column at a fixed
/// 10 or 12 cells and so still overflowed at 60, and the memory records
/// printed a fixed-length snippet whatever the width. A terminal wraps an
/// over-long row, and a wrapped row destroys the alignment of every column at
/// once, the failure `TaskCols::fit` exists to prevent in `list`.
///
/// Every violation is collected before failing, so one red run names all the
/// surfaces rather than the first.
#[test]
fn every_table_fits_a_sixty_column_terminal() {
    use unicode_width::UnicodeWidthStr;

    // The tag is this long on purpose. `theme list` names the directory it read
    // user themes from, and a path is one unbreakable word, so whether the line
    // fit sixty columns was decided by the length of the machine's temp dir:
    // the guard held on Linux (`/tmp/…`) and failed on the Windows and macOS
    // runners (`C:\Users\RUNNER~1\AppData\Local\Temp\…`, `/var/folders/…`).
    // That is the fixture measuring the tmp dir rather than the renderer. A tag
    // wider than the terminal on its own puts the path past sixty cells
    // everywhere, so the guard now bites on every platform or on none.
    let tag = "narrow-tables-in-a-config-dir-whose-path-no-sixty-column-terminal-can-hold";
    let dir = fresh_config_dir(tag);
    let run = |args: &[&str]| {
        bin(tag, &dir)
            .env("COLUMNS", "60")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let long = "a description long enough that no sixty-column terminal \
                could hold it on one line beside the rest of its row";
    for args in [
        &["init", "reporting-redesign-for-width", "--desc", long][..],
        &["init", "second"],
        &["add", "estimate me", "est:4h"],
        &[
            "memory",
            "add",
            "A memory title long enough to overflow a narrow terminal by itself",
            long,
            "--source",
            "docs/some/deeply/nested/path/to/a/source-file.md",
        ],
        // The task `next` hands out: overdue and H, with a title, a project
        // and tags that cannot all share one sixty-column line.
        &[
            "add",
            "A task title long enough that next has to cut it on a narrow terminal",
            "--project",
            "reporting-redesign-for-width",
            "due:yesterday",
            "!high",
            "+alpha",
            "+beta",
        ],
    ] {
        let out = run(args);
        assert!(
            out.status.success(),
            "seeding `{}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // A user theme, so `theme list` draws FROM and names the directory it read
    // them from, which is the line that can run past the terminal.
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("ocean.toml"),
        "name = \"ocean\"\nextends = \"nord\"\n",
    )
    .unwrap();

    let mut over = Vec::new();
    for args in [
        &["projects"][..],
        &["config", "list"],
        &["report"],
        &["memory", "list"],
        &["memory", "search", "memory"],
        &["theme", "list"],
        &["theme", "show"],
        // Not tables, but the prose under them ran past 60 (#346): the
        // agenda's undated note is the one this store produces.
        &["agenda"],
        &["next"],
    ] {
        let out = run(args);
        assert!(out.status.success(), "`tasqx {}` failed", args.join(" "));
        let text = String::from_utf8(out.stdout).expect("UTF-8");
        for line in text.lines().filter(|l| l.width() > 60) {
            over.push(format!(
                "tasqx {} ({}): {line}",
                args.join(" "),
                line.width()
            ));
        }
    }
    assert!(
        over.is_empty(),
        "lines wider than a 60-column terminal:\n{}",
        over.join("\n")
    );
}

/// What `tasqx list --fields <fields>` prints for three tasks in `COLUMNS=<cols>`:
/// the lines under the summary, each as its words.
fn projected(tag: &str, cols: &str, fields: &str) -> Vec<String> {
    let dir = fresh_config_dir(tag);
    let run = |args: &[&str]| {
        let out = bin(tag, &dir)
            .env("TASQX_NOW", "2026-12-28T12:00:00Z")
            .env("COLUMNS", cols)
            .args(args)
            .output()
            .expect("run tasqx");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    run(&["init", "work"]);
    run(&["add", "Homepage", "!H", "due:2026-12-18", "+seo"]);
    run(&["add", "Gallery", "due:2026-12-20"]);
    run(&["add", "Menu"]);
    run(&["done", "2"]);
    let shown = run(&[
        "list",
        "status:any",
        "--sort",
        "short_id",
        "--fields",
        fields,
    ]);
    assert!(
        shown.lines().next().is_some_and(|l| l.ends_with("3 tasks")),
        "the summary counts rows and says nothing of fields nobody asked for: {shown}"
    );
    let words = |l: &str| l.split_whitespace().collect::<Vec<_>>().join(" ");
    shown.lines().skip(2).map(words).collect()
}

/// Task #741: a field that was not asked for is not in the answer, and the
/// table drew it all the same: urgency `0.0`, no priority, a done task overdue
/// and a title "blank in the store". One it had no column for was left out.
#[test]
fn a_projected_list_draws_the_fields_asked_for_and_no_other() {
    assert_eq!(
        projected("fields-a", "100", "short_id,title,priority,due"),
        [
            "ID TASK PRIORITY DUE",
            "1 Homepage H 10d ago",
            "2 Gallery - 8d ago",
            "3 Menu - -",
        ]
    );
    assert_eq!(
        projected("fields-b", "100", "completed,short_id,status,blocked,tags"),
        [
            "COMPLETED ID STATUS BLOCKED TAGS",
            "- 1 pending no +seo",
            "today 12:00 2 done no -",
            "- 3 pending no -",
        ]
    );
}

/// A column the terminal has no room for is named, not left out in silence.
#[test]
fn a_projected_list_names_the_field_it_has_no_room_for() {
    let shown = projected("fields-narrow", "40", "short_id,title,id");
    assert_eq!(shown[0], "ID TASK");
    let note = shown[4..].join(" ");
    assert!(
        note.contains("No room for `id`") && note.contains("--json"),
        "{shown:?}"
    );
}

/// The one field asked for has no room: the reader gets a sentence, not a
/// table that is wider than the terminal.
#[test]
fn a_projected_list_with_no_room_for_its_only_field_says_so() {
    let long = "x".repeat(60);
    let dir = fresh_config_dir("fields-only");
    let run = |args: &[&str]| {
        let mut cmd = bin("fields-only", &dir);
        let out = cmd.env("COLUMNS", "40").args(args).output().expect("run");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    run(&["init", "work"]);
    run(&["add", "one"]);
    run(&["claim", "1", "--holder", &long]);
    let shown = run(&["list", "--fields", "claimed_by"]);
    assert!(shown.contains("No room for `claimed_by`"), "{shown}");
    assert!(
        !shown.contains("CLAIMED BY") && !shown.contains(&long),
        "{shown}"
    );
    // It does not take the fields that do fit with it.
    let shown = run(&["list", "--fields", "claimed_by,status"]);
    assert!(shown.contains("No room for `claimed_by` in"), "{shown}");
    assert!(
        shown.contains("STATUS") && shown.contains("pending"),
        "{shown}"
    );
}

/// The next page has the columns of this one.
#[test]
fn a_cut_projected_list_names_its_fields_in_the_next_page() {
    let dir = fresh_config_dir("fields-page");
    let run = |args: &[&str]| {
        let out = bin("fields-page", &dir).args(args).output().expect("run");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    run(&["init", "work"]);
    run(&["add", "one"]);
    run(&["add", "two"]);
    let shown = run(&["list", "--limit", "1", "--fields", "short_id,title"]);
    let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        words.contains("tasqx list @working --fields short_id,title --offset 1"),
        "{shown}"
    );
}
