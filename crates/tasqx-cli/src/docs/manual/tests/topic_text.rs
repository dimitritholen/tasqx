//! What each topic page says, held to the code it describes, and the markdown it is read from.

use super::plain;
use crate::docs::cmddoc::Topic;
use crate::docs::manual::render;
use crate::docs::manual::shapes::shapes;
use crate::docs::manual::topic_source::topic_body;

/// The manual has a page about the screens you open, and it names each
/// one. `pick`'s keys, its search and its key bar were documented only on
/// the command page, so a reader of the contents could not find the
/// browser at all.
#[test]
fn the_screens_topic_says_which_screens_refuse_a_pipe_and_which_degrade() {
    let page = render(&plain(), Some("screens")).expect("`tasqx manual screens` opens");
    // Verified against the binary: `pick | cat` and `dashboard | cat`
    // refuse with exit 2 (`help.rs` drives both), while `memory list`
    // prints its table (D121: "a one-line-per-doc table everywhere else")
    // and `watch` has a non-tty branch that skips the screen.
    let refusing = page
        .lines()
        .position(|l| l.contains("refuse") || l.contains("refuses"))
        .unwrap_or_else(|| panic!("the page never says which screens refuse a pipe:\n{page}"));
    let refusal_para: String = page
        .lines()
        .skip(refusing.saturating_sub(2))
        .take(6)
        .collect();
    // `config edit` joined the list: verified against the binary, it
    // refuses a piped stdout with exit 2 and names `config list`/`config
    // set` instead. The topic whose job is enumerating screens had left it
    // out entirely.
    for verb in ["pick", "dashboard", "config edit"] {
        assert!(
            refusal_para.contains(verb),
            "{verb} is not named among the screens that refuse a pipe:\n{page}"
        );
    }
    let lower = page.to_lowercase();
    assert!(
        !lower.contains("every one of them says so"),
        "the page still claims every screen refuses a pipe:\n{page}"
    );
    for plain_one in ["memory list", "notes", "watch"] {
        assert!(
            page.contains(plain_one),
            "{plain_one} is not named:\n{page}"
        );
    }
}

#[test]
fn the_screens_topic_names_every_screen_you_can_open() {
    assert!(
        Topic::ALL.iter().any(|t| t.slug() == "screens"),
        "the contents has no screens topic"
    );
    let page = render(&plain(), Some("screens")).expect("`tasqx manual screens` opens");
    let screens = [
        "tasqx pick",
        "tasqx dashboard",
        "tasqx config edit",
        "tasqx memory list",
        "tasqx notes",
        "tasqx watch",
    ];
    for screen in screens {
        assert!(
            page.contains(screen),
            "the screens topic never names {screen}:\n{page}"
        );
    }
    // And the count it opens with is the length of that roster. The page
    // said "Four commands" while listing four and omitting `config edit`,
    // so a reader counting along got a consistent, wrong answer.
    let word = [
        "zero", "one", "two", "three", "four", "five", "six", "seven",
    ][screens.len()];
    let opener = format!("{} commands open a screen", ucfirst(word));
    assert!(
        page.contains(&opener),
        "the screens topic must open with {opener:?} — it names {} screens:\n{page}",
        screens.len()
    );
}

/// `Five` from `five`, for a count word that opens a sentence.
fn ucfirst(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The keys of `pick` are what the topic exists to teach, so each one is
/// a row of the page.
#[test]
fn the_screens_topic_lists_the_keys_of_pick() {
    let body = topic_body(Topic::Screens);
    let pick = body.split_once("TASQX PICK").expect("a part on pick").1;
    for key in ["`j`, `k`", "/", "enter", "s", "?", "q"] {
        assert!(
            pick.lines()
                .filter_map(|l| l.split_once('\t'))
                .any(|(term, _)| term.trim().starts_with(key)),
            "no row for the key {key:?}:\n{pick}"
        );
    }
}

/// D128: the page has to say that closing the browser is an ordinary end
/// to a session, and that a filter matching nothing is not. It stated the
/// opposite rule for as long as `pick` was D55's chooser, and a reader who
/// believes it will not write `tasqx pick && …`.
#[test]
fn the_screens_topic_says_closing_pick_is_not_a_failure() {
    let page = render(&plain(), Some("screens")).expect("`tasqx manual screens` opens");
    // Flattened: the page is wrapped to a measure, so where a line breaks
    // is the renderer's business and an assertion that reads a sentence
    // whole may not depend on it.
    let flat = page.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("Leaving without starting a task exits 0"),
        "the page must say leaving is exit 0:\n{page}"
    );
    assert!(
        !flat.contains("Leaving without starting a task exits 4"),
        "the page still states D55's rule:\n{page}"
    );
    assert!(
        flat.contains("`pick` exits with 4"),
        "the page must keep the refusal non-zero:\n{page}"
    );
}

/// Capturing says what a write prints: the card, and that bold names what
/// the write changed. Eighteen verbs answer this way and no topic said so.
#[test]
fn capturing_says_what_a_pipe_keeps_of_the_card() {
    let page = render(&plain(), Some("capturing")).unwrap();
    // Verified: piped, `tasqx start 1` prints `* started   H 16.7  …` —
    // the rail spells itself in ASCII (rule 4) and only the gauge and the
    // `▌` go.
    assert!(
        page.contains("`*`") || page.contains("spells"),
        "the page must say the rail survives a pipe as ASCII:\n{page}"
    );
    assert!(
        !page.contains("without the glyphs or the fitting"),
        "the page still claims a pipe drops every glyph:\n{page}"
    );
}

#[test]
fn capturing_says_what_a_write_prints() {
    let page = render(&plain(), Some("capturing")).unwrap();
    assert!(
        page.contains("started") && page.contains("#49"),
        "no write echo is shown:\n{page}"
    );
    // The SENTENCE, not the word, and flattened, since it may wrap.
    let flat = page.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("what changed in bold"),
        "the page must say, in its own sentence, what bold means on a \
         write echo:\n{page}"
    );
}

/// The memory page says what opens a hit: a doc's id, or the task an
/// annotation is on.
#[test]
fn the_memory_page_says_what_opens_a_hit() {
    let page = render(&plain(), Some("memory")).unwrap();
    assert!(
        page.contains("memory show"),
        "the page never says a doc id opens with `memory show`:\n{page}"
    );
    assert!(
        page.contains("annotation on #"),
        "the page never names the annotation handle:\n{page}"
    );
}

/// The theme page says what `*` marks, as the projects topic does.
#[test]
fn the_theme_page_says_what_the_star_marks() {
    let page = render(&plain(), Some("theme")).unwrap();
    let marked = page
        .lines()
        .any(|l| l.contains('*') && l.to_lowercase().contains("in effect"));
    assert!(marked, "the page never says what `*` marks:\n{page}");
}

/// The dates topic states the rule the parser follows (D132): a clock
/// time with no offset is UTC, and a day is the computer's own (D377). It said a
/// clock time was read in the machine's own zone, which was true until
/// D132 and would now be a page describing a parser that no longer exists.
#[test]
fn the_dates_topic_states_the_zone_rule_the_parser_follows() {
    let page = render(&plain(), Some("dates")).unwrap();
    let lower = page.to_lowercase();
    for stale in ["own zone", "amsterdam", "over in\nutc", "over in utc"] {
        assert!(
            !lower.contains(stale),
            "the page still says a clock time is local ({stale:?}):\n{page}"
        );
    }
    assert!(
        page.contains("`due:17:00` is 17:00 UTC"),
        "the page must say a clock time is UTC:\n{page}"
    );
    assert!(
        lower.contains("`today` is the day on your computer"),
        "the page must say whose day it is:\n{page}"
    );
}

/// Markdown becomes the four shapes `body` reads: a heading in capitals,
/// a paragraph at the margin with its code kept in backticks, a table row
/// and a list item as `term\tdefinition` rows, a fence as code with its
/// prompt dropped.
#[test]
fn markdown_becomes_the_four_shapes() {
    let src = "## tasqx add\n\nUse `due:` and [links](X.md).\n\n\
               | Command | What |\n|---|---|\n| `tasqx list` | the table |\n\n\
               - one\n- two\n\n```console\n$ tasqx next\nnext #1\n```\n";
    assert_eq!(
        shapes(src),
        "TASQX ADD\n\nUse `due:` and links.\n\n  tasqx list\tthe table\n\n\
         \x20 -\tone\n  -\ttwo\n\n  tasqx next\n  next #1\n\n"
    );
}

/// Every topic is read out of the wiki, and every section it names is
/// there: a renamed heading is a panic here, not an empty page.
#[test]
fn every_topic_reads_its_wiki_sections() {
    for t in Topic::ALL {
        assert!(
            topic_body(t).len() > 200,
            "topic {} read almost nothing out of the wiki",
            t.slug()
        );
    }
}

/// tasqx audit 2026-09 #196: the manual's own worked example for the one
/// asymmetry between reading and writing a `project:` filter claimed the
/// unquoted spelling "files the task" on the write side. Run for real
/// (`tasqx add "paint" project:Home Renovation`), it either `not_found`s
/// or — once a project happens to be named exactly the leading word —
/// silently mis-files the task and welds the remainder onto the title:
/// the D30 defect, reconstructed through the documentation the D30 fix
/// was supposed to teach around. The recommended spelling must be the
/// quoted one, which actually works on both sides.
#[test]
fn filters_topic_does_not_claim_the_unquoted_write_spelling_files_the_task() {
    let s = topic_body(Topic::Filters);
    assert!(
        !s.contains("project:Home Renovation` files the task"),
        "the manual must not claim the unquoted `project:Home Renovation` \
         spelling on `add`/`modify` unconditionally succeeds — run for \
         real, it either not_found's or mis-files the task into a wrong \
         project with a mangled title: {s}"
    );
    assert!(
        s.contains("project:\"Home Renovation\""),
        "the manual must show the quoted spelling that actually works on \
         both `list` and `add`/`modify`: {s}"
    );
}

/// tasqx audit 2026-09 #226.1: `wait:` and `scheduled:`/`sched:` are the
/// two sugar tokens with the largest behavioural consequence — they park
/// a new task in `backlog`, invisible to `@working` — and both parse
/// (verified against the binary), but the terminal manual's `capturing`
/// topic never mentioned either, teaching seven of the nine working sugar
/// tokens and silently dropping the two riskiest ones.
#[test]
fn capturing_topic_documents_wait_and_scheduled_sugar() {
    let s = topic_body(Topic::Capturing);
    for token in ["wait:", "scheduled:", "sched:"] {
        assert!(
            s.contains(token),
            "`tasqx manual capturing` must document `{token}` sugar, \
             which the parser accepts: {s}"
        );
    }
}

/// tasqx audit 2026-09 #223: token accounting is the one feature this
/// tool claims no other task manager has, and the terminal manual never
/// mentioned it anywhere reachable — not the report topic that shows the
/// TOKENS column, not the daemon topic that documents the OTLP receiver,
/// and not the JSON API topic that documents `token.add`. The generated
/// HTML guide already explains the four buckets (`docs.rs`), so the two
/// surfaces disagreed about whether the feature was documented at all.
#[test]
fn reports_daemon_and_json_api_topics_document_token_accounting() {
    let reports = topic_body(Topic::Reports);
    assert!(
        reports.to_lowercase().contains("token"),
        "`tasqx manual reports` must explain the TOKENS column: {reports}"
    );

    let daemon = topic_body(Topic::Daemon);
    assert!(
        daemon.to_uppercase().contains("OTLP"),
        "`tasqx manual daemon` must mention the OTLP receiver it can run: {daemon}"
    );

    let json_api = topic_body(Topic::JsonApi);
    assert!(
        json_api.contains("token.add"),
        "`tasqx manual json-api` must document `token.add`: {json_api}"
    );
}

/// tasqx audit 2026-09 #226.4: `tasqx manual dates` covers the four date
/// fields and recurrence, but omits most of the vocabulary its own parser
/// accepts — every relative day word, every weekday name, and every time
/// form — so the one manual page dedicated to dates never mentions that
/// you can give a time at all, which is exactly where the biggest
/// surprise lives (`17:00` means 17:00 UTC).
#[test]
fn dates_topic_documents_relative_days_weekdays_and_times() {
    let s = topic_body(Topic::Dates);
    for word in [
        "today",
        "tomorrow",
        "yesterday",
        "monday",
        "in 3 days",
        "17:00",
        "UTC",
    ] {
        assert!(
            s.to_lowercase().contains(&word.to_lowercase()),
            "`tasqx manual dates` must mention {word:?}: {s}"
        );
    }
}
