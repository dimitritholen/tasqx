use tasqx_core::ApiError;

use crate::sugar::parse_add;
use crate::sugar::parsed::{AddFlags, ParseContext, ParsedAdd};
use crate::sugar::refusals::declined_key_warning;

/// The classic capture form: ONE shell argument carrying the whole title and
/// its sugar, which the parser re-tokenizes itself.
fn parse1(raw: &str, flags: AddFlags) -> ParsedAdd {
    parse_add(&[raw.to_string()], flags, ParseContext::Add).expect("parses")
}

/// The shell-tokenized form: several argv words, quotes already consumed by
/// the shell — what `tasqx modify 4 repeat:"every 3 days"` really delivers.
fn parse_argv(args: &[&str], flags: AddFlags) -> ParsedAdd {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    parse_add(&owned, flags, ParseContext::Add).expect("parses")
}

/// The same argv, kept as an error so the rejection itself can be asserted on.
fn parse_err(args: &[&str], flags: AddFlags) -> ApiError {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    // `.err()` rather than `expect_err`, which would demand Debug on the
    // success type purely to serve a test.
    parse_add(&owned, flags, ParseContext::Add)
        .err()
        .expect("must be refused")
}

/// [`parse_argv`]'s `modify` twin — the context where a declined
/// `key:value`-shaped word is a refusal rather than title text (#156).
fn parse_modify_argv(args: &[&str], flags: AddFlags) -> Result<ParsedAdd, ApiError> {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    parse_add(&owned, flags, ParseContext::Modify)
}

/// C6: the token must not evaporate. The message names the value and every
/// spelling that works, since a bare `!` has no escape into title text.
#[test]
fn an_unusable_priority_token_is_refused_not_dropped() {
    let e = parse_err(&["urgent thing", "!urgent"], AddFlags::default());
    assert!(
        e.message.contains("urgent"),
        "names the value: {}",
        e.message
    );
    assert!(
        e.message.contains("!high"),
        "lists the way out: {}",
        e.message
    );

    // A lone `!` named no priority either, and vanished just as quietly.
    assert!(parse_err(&["!"], AddFlags::default())
        .message
        .contains("invalid priority"));
}

/// Finding #2 (audit-2026-09): `!important thing` cannot be typed at all (`!`
/// opens the priority sugar and `important` is not a valid priority), and the
/// only workaround, `\!important thing`, stored the backslash verbatim
/// instead of yielding the literal title. `\!` and `\+` must escape into
/// literal `!`/`+` text, mirroring the `\"` the manual already documents.
#[test]
fn backslash_escapes_bang_and_plus_into_literal_title_text() {
    let p = parse1("\\!important thing", AddFlags::default());
    assert_eq!(p.title, "!important thing");
    assert_eq!(p.priority, None);

    let p = parse1("\\+notatag thing", AddFlags::default());
    assert_eq!(p.title, "+notatag thing");
    assert!(p.tags.is_empty());
}

/// An explicit flag outranks sugar on *value*, never on *validity* — the
/// alternative excuses a typo whenever a flag happens to be present too.
#[test]
fn a_winning_flag_does_not_excuse_an_invalid_sugar_token() {
    let flags = AddFlags {
        priority: Some("H".into()),
        ..AddFlags::default()
    };
    assert!(parse_err(&["Task", "!urgent"], flags)
        .message
        .contains("invalid priority"));
}

/// Every accepted spelling, pinned so the error's promised way out is real.
#[test]
fn every_documented_priority_spelling_still_parses() {
    for (tok, want) in [
        ("!h", "H"),
        ("!high", "H"),
        ("!m", "M"),
        ("!med", "M"),
        ("!medium", "M"),
        ("!l", "L"),
        ("!low", "L"),
        ("!HIGH", "H"),
    ] {
        let p = parse_argv(&["Task", tok], AddFlags::default());
        assert_eq!(p.priority.as_deref(), Some(want), "{tok} must parse");
        assert_eq!(p.title, "Task", "{tok} must not leak into the title");
    }
}

/// The walk found this by typing what the docs show. `modify 4 repeat:"every
/// 3 days"` arrives as ONE argv element with the quotes already gone; the
/// old join-then-resplit read `every` as the whole rule. Worse,
/// `project:"my big project"` silently set project=`my` and RENAMED the task
/// to `big project` — no error, wrong data.
#[test]
fn a_shell_quoted_value_survives_as_one_token() {
    let p = parse_argv(&["repeat:every 3 days"], AddFlags::default());
    assert_eq!(p.recurrence.as_deref(), Some("every 3 days"));
    assert_eq!(p.title, "", "the rule's words must not leak into the title");

    let p = parse_argv(&["project:my big project"], AddFlags::default());
    assert_eq!(p.project.as_deref(), Some("my big project"));
    assert_eq!(p.title, "", "the project's words must not become a title");

    let p = parse_argv(&["due:in 3 days"], AddFlags::default());
    assert_eq!(p.due.as_deref(), Some("in 3 days"));
    assert_eq!(p.title, "");

    let p = parse_argv(&["est:1h 30m"], AddFlags::default());
    assert_eq!(p.estimate.as_deref(), Some("1h 30m"));

    let p = parse_argv(&["every:3 days"], AddFlags::default());
    assert_eq!(p.recurrence.as_deref(), Some("every 3 days"));

    let p = parse_argv(&["remind:friday 9am"], AddFlags::default());
    assert_eq!(p.remind.as_deref(), Some("friday 9am"));
}

/// The shell-tokenized multi-word form: new title words and sugar, mixed.
#[test]
fn argv_words_mix_title_and_sugar() {
    let p = parse_argv(
        &["Renamed", "task", "due:friday", "+api", "!high", "est:4h"],
        AddFlags::default(),
    );
    assert_eq!(p.title, "Renamed task");
    assert_eq!(p.due.as_deref(), Some("friday"));
    assert_eq!(p.priority.as_deref(), Some("H"));
    assert_eq!(p.estimate.as_deref(), Some("4h"));
    assert_eq!(p.tags, vec!["api".to_string()]);
}

/// A value element that kept its literal quotes still works — the quote-aware
/// tokenizer handles it, and both paths must agree.
#[test]
fn quoted_and_shell_stripped_forms_agree() {
    let literal = parse_argv(&[r#"repeat:"every 3 days""#], AddFlags::default());
    let stripped = parse_argv(&["repeat:every 3 days"], AddFlags::default());
    assert_eq!(literal.recurrence, stripped.recurrence);
    assert_eq!(literal.recurrence.as_deref(), Some("every 3 days"));
}

/// C2: the same argv-boundary promise D13 made for `key:value`, for `+tag`.
/// The whole element is the tag, and nothing leaks into the title.
#[test]
fn a_shell_quoted_tag_survives_as_one_token() {
    let p = parse_argv(&["painting job", "+needs paint"], AddFlags::default());
    assert_eq!(p.tags, vec!["needs paint".to_string()]);
    assert_eq!(
        p.title, "painting job",
        "the tag's words must not become title words"
    );

    // Literal quotes take the tokenizer path and must land in the same place,
    // which is what lets a tag round-trip through C1's filter quoting.
    let literal = parse_argv(&[r#"+"needs paint""#], AddFlags::default());
    assert_eq!(literal.tags, vec!["needs paint".to_string()]);
    assert_eq!(literal.title, "");
}

/// A `+` that names nothing is not a tag, and must not become the tag
/// `" foo"` just because the element happens to contain a space.
///
/// The title now keeps the `+`. It used to read `foo`: the `+` was claimed
/// by the tag branch, failed the non-empty check, and was deleted — which is
/// the same defect as `add "Display + Error"`, just with the space on the
/// other side. Not naming a tag is a reason to leave a token alone, never a
/// reason to consume it.
#[test]
fn a_bare_plus_names_no_tag() {
    let p = parse_argv(&["+ foo"], AddFlags::default());
    assert_eq!(p.tags, Vec::<String>::new());
    assert_eq!(p.title, "+ foo");
}

/// The classic one-argument capture form is untouched: there the user never
/// drew a boundary, so `+needs` is still one tag and `paint` a title word.
#[test]
fn the_single_string_capture_form_still_splits_on_spaces() {
    let p = parse1("painting job +needs paint", AddFlags::default());
    assert_eq!(p.tags, vec!["needs".to_string()]);
    assert_eq!(p.title, "painting job paint");

    // …and quoting inside that one string is how you spell a spaced tag there.
    let q = parse1(r#"painting job +"needs paint""#, AddFlags::default());
    assert_eq!(q.tags, vec!["needs paint".to_string()]);
    assert_eq!(q.title, "painting job");
}

/// A value key with no spaces is untouched by the whole-element rule.
#[test]
fn unspaced_value_elements_are_unaffected() {
    let p = parse_argv(
        &["due:friday", "remind:-30m", "est:4h"],
        AddFlags::default(),
    );
    assert_eq!(p.due.as_deref(), Some("friday"));
    assert_eq!(p.remind.as_deref(), Some("-30m"));
    assert_eq!(p.estimate.as_deref(), Some("4h"));
    assert_eq!(p.title, "");
}

#[test]
fn keeps_existing_tag_project_prio_sugar() {
    let p = parse1("Do the thing +x project:work !high", AddFlags::default());
    assert_eq!(p.title, "Do the thing");
    assert_eq!(p.project.as_deref(), Some("work"));
    assert_eq!(p.priority.as_deref(), Some("H"));
    assert_eq!(p.tags, vec!["x".to_string()]);
}

#[test]
fn parses_due_keyword_and_strips_it_from_title() {
    let p = parse1("Do it due:friday +x project:p", AddFlags::default());
    assert_eq!(p.title, "Do it");
    assert_eq!(p.due.as_deref(), Some("friday"));
    assert_eq!(p.project.as_deref(), Some("p"));
    assert_eq!(p.tags, vec!["x".to_string()]);
}

#[test]
fn parses_quoted_due_value_with_spaces() {
    let p = parse1(r#"Pay taxes due:"in 3 days""#, AddFlags::default());
    assert_eq!(p.title, "Pay taxes");
    assert_eq!(p.due.as_deref(), Some("in 3 days"));
}

#[test]
fn parses_scheduled_wait_and_repeat() {
    let p = parse1(
        r#"Ship it scheduled:"tomorrow 9am" wait:friday repeat:"every 3 days""#,
        AddFlags::default(),
    );
    assert_eq!(p.title, "Ship it");
    assert_eq!(p.scheduled.as_deref(), Some("tomorrow 9am"));
    assert_eq!(p.wait.as_deref(), Some("friday"));
    assert_eq!(p.recurrence.as_deref(), Some("every 3 days"));
}

#[test]
fn every_key_prefixes_the_rule() {
    let p = parse1(r#"Water plants every:"3 days""#, AddFlags::default());
    assert_eq!(p.title, "Water plants");
    assert_eq!(p.recurrence.as_deref(), Some("every 3 days"));
}

#[test]
fn explicit_flags_win_over_sugar() {
    let flags = AddFlags {
        due: Some("2026-01-01".into()),
        repeat: Some("every week".into()),
        remind: Some("-2h".into()),
        ..AddFlags::default()
    };
    let p = parse1("Task due:friday repeat:\"every 3 days\" remind:-1h", flags);
    assert_eq!(p.due.as_deref(), Some("2026-01-01"));
    assert_eq!(p.recurrence.as_deref(), Some("every week"));
    assert_eq!(p.remind.as_deref(), Some("-2h"));
}

#[test]
fn parses_remind_offset_and_strips_it_from_title() {
    // The leading `-` must survive tokenizing — it is what marks the value
    // as a due-anchored offset rather than a date (see core `remind`).
    let p = parse1(
        r#"Standup due:"friday 9am" remind:-15m"#,
        AddFlags::default(),
    );
    assert_eq!(p.title, "Standup");
    assert_eq!(p.due.as_deref(), Some("friday 9am"));
    assert_eq!(p.remind.as_deref(), Some("-15m"));
}

#[test]
fn parses_quoted_absolute_remind_value() {
    let p = parse1(r#"Call mum remind:"friday 9am""#, AddFlags::default());
    assert_eq!(p.title, "Call mum");
    assert_eq!(p.remind.as_deref(), Some("friday 9am"));
}

/// DESIGN §5's own capture example carries `est:4h`; without this key the
/// token landed in the title, so the task was literally named "… est:4h".
#[test]
fn parses_est_key_and_strips_it_from_title() {
    let p = parse1("Ship the API est:4h +api", AddFlags::default());
    assert_eq!(p.title, "Ship the API");
    assert_eq!(p.estimate.as_deref(), Some("4h"));
    assert_eq!(p.tags, vec!["api".to_string()]);

    let long = parse1(r#"Ship it estimate:"1h 30m""#, AddFlags::default());
    assert_eq!(long.title, "Ship it");
    assert_eq!(long.estimate.as_deref(), Some("1h 30m"));
}

#[test]
fn explicit_estimate_flag_wins_over_sugar() {
    let flags = AddFlags {
        estimate: Some("2h".into()),
        ..AddFlags::default()
    };
    let p = parse1("Task est:4h", flags);
    assert_eq!(p.estimate.as_deref(), Some("2h"));
}

#[test]
fn no_remind_key_means_no_reminder() {
    // Quiet by default (§9): nothing infers a reminder from a due date.
    let p = parse1("Do it due:friday", AddFlags::default());
    assert_eq!(p.remind, None);
}

/// C6 again, for `+`: a token that names no tag must reach the title, not be
/// deleted. `add "Implement Display + std::error::Error"` stored the title
/// without its `+` and created no tag — a success, a correct-looking task,
/// and a quietly corrupted title.
#[test]
fn a_bare_plus_is_title_text_not_a_dropped_tag() {
    let p = parse1("Display + Error", AddFlags::default());
    assert_eq!(p.title, "Display + Error", "the + must survive verbatim");
    assert_eq!(p.tags, Vec::<String>::new());

    // …and in the shell-tokenized form, where the `+` is its own argv word.
    let q = parse_argv(&["Display", "+", "Error"], AddFlags::default());
    assert_eq!(q.title, "Display + Error");
    assert_eq!(q.tags, Vec::<String>::new());
}

/// A Rust path is not sugar: the separator is `::`, and every value key is
/// also a plausible first module segment. `recur::advance_once` was read as
/// the recurrence rule `":advance_once"` and the whole command refused.
#[test]
fn a_rust_path_is_not_a_sugar_value() {
    let p = parse1("fix recur::advance_once", AddFlags::default());
    assert_eq!(p.title, "fix recur::advance_once");
    assert_eq!(p.recurrence, None);

    // Worse than a hard error: this one was ACCEPTED, set project=":config"
    // and removed the word from the title.
    let q = parse1("see project::config", AddFlags::default());
    assert_eq!(q.title, "see project::config");
    assert_eq!(q.project, None);

    for tok in [
        "scheduled::at",
        "estimate::of",
        "remind::me",
        "repeat::forever",
        "every::other",
        "sched::at",
        "proj::x",
        "wait::for",
        "due::soon",
        "est::of",
    ] {
        let r = parse_argv(&["Task", tok], AddFlags::default());
        assert_eq!(r.title, format!("Task {tok}"), "{tok} is title text");
    }
}

/// One colon is still sugar — the fix must not cost the common spelling.
#[test]
fn a_single_colon_is_still_sugar() {
    let p = parse_argv(&["due:friday", "ship", "it"], AddFlags::default());
    assert_eq!(p.due.as_deref(), Some("friday"));
    assert_eq!(p.title, "ship it");
}

/// A key with nothing after it names no value, so it is a word. It used to
/// be swallowed by its own branch and dropped — the `+` bug with a colon.
#[test]
fn a_valueless_key_stays_in_the_title() {
    let p = parse1("meeting due: soon", AddFlags::default());
    assert_eq!(p.title, "meeting due: soon");
    assert_eq!(p.due, None);

    let q = parse_argv(&["notes", "est:"], AddFlags::default());
    assert_eq!(q.title, "notes est:");
    assert_eq!(q.estimate, None);
}

/// #140: a literal `"` in ordinary prose is grammar to the ONE shared
/// scanner (D30) — it opens a quoted span there and nothing distinguishes
/// "this delimits a sugar value" from "this is a quote the user typed".
/// `tasqx add 'He said "hello" to me'` used to store `He said hello to
/// me` at exit 0, and the escape the resulting "unterminated quote" error
/// recommended did not even work: `\"` mid-prose opens a NEW quoted span
/// (the backslash is an ordinary character outside one), which then runs
/// off the end of input and refuses the whole command — so following the
/// error's own advice reproduced the error. An element with no `+`, `!`
/// or [`VALUE_KEYS`] spelling anywhere cannot contain sugar regardless of
/// how its quotes scan, so it now never reaches the scanner at all.
#[test]
fn quote_characters_in_a_title_round_trip_verbatim() {
    let p = parse1(r#"He said "hello" to me"#, AddFlags::default());
    assert_eq!(p.title, r#"He said "hello" to me"#);

    // The same title, already split into argv words by the shell (quotes
    // intact, no whitespace inside any one word).
    let q = parse_argv(
        &["He", "said", "\"hello\"", "to", "me"],
        AddFlags::default(),
    );
    assert_eq!(q.title, r#"He said "hello" to me"#);

    // The documented escape, tried exactly as the error message spells
    // it, in a title with nothing else sugar-shaped in it.
    let r = parse1(r#"He said \"hi\" ok"#, AddFlags::default());
    assert_eq!(r.title, r#"He said \"hi\" ok"#);
}

/// #156: `modify` silently overwrote the title with any unrecognised
/// `key:value`-shaped word — `modify 247 status:done` answered `Modified
/// #247 / title <- status:done` at exit 0, destroying the real title with
/// no way back (`undo` refuses `modify`: D54 records only what was SET).
/// `status:`/`priority:` are exactly this sharp because they are real,
/// documented FILTER grammar, so the vocabulary itself teaches the
/// mistake. `add` keeps D45's fall-through — still stored, still exit 0
/// — and only gains a stderr warning (D108, see
/// [`add_warns_on_stderr_for_a_declined_key_but_still_stores_and_exits_0`]).
#[test]
fn modify_refuses_an_unrecognised_key_value_word_instead_of_destroying_the_title() {
    for tok in ["status:done", "priority:high", "prio:H", "p:H", "urgency:5"] {
        let e = parse_modify_argv(&[tok], AddFlags::default())
            .err()
            .unwrap_or_else(|| panic!("{tok} must be refused, not stored as the title"));
        assert!(e.message.contains(tok), "{tok}: {}", e.message);
    }

    // `add` is unaffected on TITLE and EXIT CODE: the same word is still
    // harmless prose there (D108 adds a warning, not a behaviour change —
    // see the dedicated test).
    let p = parse_argv(&["status:done"], AddFlags::default());
    assert_eq!(p.title, "status:done");

    // A real recognised key still wins on `modify`, exactly as before.
    let m = parse_modify_argv(&["due:friday"], AddFlags::default()).expect("recognised key");
    assert_eq!(m.due.as_deref(), Some("friday"));

    // The `::` path spelling (D45) stays prose on `modify` too — it has
    // two colons, not the one-colon shape this guard targets.
    let n = parse_modify_argv(&["fix", "recur::advance_once"], AddFlags::default())
        .expect("a Rust path is not sugar");
    assert_eq!(n.title, "fix recur::advance_once");

    // A multi-word sentence containing a colon is unambiguously prose,
    // not a mistyped key — only a single suspicious WORD earns scrutiny.
    let s = parse_modify_argv(&["note:", "check", "this"], AddFlags::default())
        .expect("a valueless key plus words is still just a sentence");
    assert_eq!(s.title, "note: check this");
}

/// #139/D108: `add "deadline:friday"` used to fold silently into the
/// title, exit 0, with nothing telling the caller that `deadline` is not
/// a recognized sugar key — the same class of silence D34 closed for
/// `status:pendign` and D109 closes for `project:`, on the write side.
/// Dimitri's call: `add` keeps D45's behaviour (still stored, still exit
/// 0 — a blanket refusal would break `recur::advance_once`, `note:`,
/// `C:\path`, ratios) and gains only a stderr warning. This asserts the
/// warning function directly rather than capturing stderr — the same
/// pattern `config_cmd/effective.rs`'s `unknown_theme_warning` uses for its own
/// `eprintln!`-fed message.
#[test]
fn add_warns_on_stderr_for_a_declined_key_but_still_stores_and_exits_0() {
    assert_eq!(
        declined_key_warning("deadline:friday", "deadline"),
        "warning: \"deadline:friday\" looks like sugar but \"deadline\" isn't a recognized \
         field — kept as title text"
    );

    // The behaviour itself is untouched: `parse_add` on `Add` still never
    // errors for this shape, and the word still lands in the title.
    let p = parse_argv(&["deadline:friday"], AddFlags::default());
    assert_eq!(p.title, "deadline:friday");

    // Real prose a blanket refusal would have broken stays unwarned,
    // because `declined_key_shape` already excludes it (double colon, an
    // uppercase drive letter, a valueless key, a digit-led "identifier").
    for tok in ["recur::advance_once", "note:", r"C:\path", "3:2"] {
        let p = parse1(tok, AddFlags::default());
        assert_eq!(p.title, tok, "{tok} must round-trip verbatim");
    }
}
