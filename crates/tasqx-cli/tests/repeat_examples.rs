//! Every repeat rule the help and the documentation show is one `add` takes.
//!
//! The help of `modify` gave `repeat:"every monday"` while the parser refused
//! it, and nothing compared the two (D346). This reads what a user reads: the
//! generated documentation site, each command's `--help`, the refusal's own
//! hint, and the Markdown files, including those the site does not carry.
//! It hands every rule it finds to the engine. A sentence that says a rule "is
//! refused, such as" is held to that too.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::bin_isolated as bin;
use serde_json::json;
use tasqx_cli::cmddoc::COMMAND_REF;
use tasqx_core::Engine;

/// What introduces a rule, and what the parser puts before it.
const KEYS: [(&str, &str); 5] = [
    ("repeat:", ""),
    ("recur:", ""),
    ("every:", "every "),
    ("--repeat", ""),
    ("\"recurrence\":", ""),
];

/// The first word of every rule, which makes a quoted string one.
const FIRST_WORDS: [&str; 4] = ["every", "daily", "weekly", "monthly"];

/// Quoted prose that starts like a rule: a title filter and a note's syntax.
const PROSE: [&str; 2] = ["weekly review", "every word is text:"];

/// No rule is this long, so an opening quote with nothing closing it by then
/// is prose.
const LONGEST_RULE: usize = 60;

const REFUSED: &str = "is refused, such as";

struct Example {
    source: String,
    rule: String,
    refused: bool,
}

/// The text between the quote `text` starts with and the next one like it.
fn quoted(text: &str) -> Option<String> {
    let quote = text.chars().next().filter(|c| "\"`".contains(*c))?;
    let (inside, _) = text[1..].split_once(quote)?;
    let rule = inside.split_whitespace().collect::<Vec<_>>().join(" ");
    (!rule.is_empty() && rule.len() <= LONGEST_RULE).then_some(rule)
}

/// An unquoted value: one word. A placeholder (`<REPEAT>`, `[--repeat r]`,
/// `repeat:…`), JSON's `null` and a key named without a value are not values.
fn bare(text: &str) -> Option<String> {
    let word = text.split([' ', '\n', '"', '`', '\'', ')']).next()?;
    let word = word.trim_end_matches(['.', ',']);
    let placeholder =
        ["", "null"].contains(&word) || word.starts_with(['…', '<']) || word.ends_with(']');
    (!placeholder).then(|| word.to_string())
}

fn is_rule(text: &str) -> bool {
    let first = text.split(' ').next().unwrap_or_default();
    FIRST_WORDS.contains(&first) && !PROSE.contains(&text)
}

/// The value after a key. A backtick there closes the code span the key is in.
fn value_of(text: &str) -> Option<String> {
    let text = text.strip_prefix(' ').unwrap_or(text);
    if text.starts_with('"') {
        return quoted(text);
    }
    bare(text)
}

/// Whether the sentence around byte `at` says its examples are refused.
fn says_refused(text: &str, at: usize) -> bool {
    let start = text[..at].rfind(". ").unwrap_or(0);
    text[start..at].contains(REFUSED)
}

/// Every rule `text` shows, with whether the text says it is refused.
fn rules_in(text: &str) -> Vec<(String, bool)> {
    let text = text.replace("\\\"", "\"");
    let mut found = Vec::new();
    for (at, _) in text.match_indices(['"', '`']) {
        if let Some(rule) = quoted(&text[at..]).filter(|r| is_rule(r)) {
            found.push((rule, says_refused(&text, at)));
        }
    }
    for (key, before) in KEYS {
        for (at, _) in text.match_indices(key) {
            if let Some(rule) = value_of(&text[at + key.len()..]) {
                found.push((format!("{before}{rule}"), says_refused(&text, at)));
            }
        }
    }
    found
}

/// The site as text: a `<code>` keeps its edges as backticks, every other tag
/// goes, and the entities are characters again.
fn text_of(html: &str) -> String {
    let html = html.replace("<code>", "`").replace("</code>", "`");
    let mut text = String::new();
    for (i, part) in html.split('<').enumerate() {
        let after_tag = part.split_once('>').map_or("", |(_, rest)| rest);
        text.push_str(if i == 0 { part } else { after_tag });
    }
    text.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn stdout_of(args: &[&str]) -> String {
    let out = bin().args(args).output().expect("run tasqx");
    assert!(out.status.success(), "{args:?} failed: {out:?}");
    String::from_utf8(out.stdout).expect("utf-8 output")
}

fn markdown_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("a readable docs folder") {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            markdown_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "md") {
            found.push(path);
        }
    }
}

fn refusal(engine: &mut Engine, rule: &str) -> Option<String> {
    let task = json!({ "title": "x", "recurrence": rule });
    engine.task_add(&task).err().map(|e| e.message)
}

/// Every text a user reads, by the name a failure gives it.
fn surfaces(engine: &mut Engine) -> Vec<(String, String)> {
    let mut all = vec![
        (
            "tasqx docs".into(),
            text_of(&stdout_of(&["docs", "--stdout"])),
        ),
        (
            "the refusal".into(),
            refusal(engine, "hourly").expect("hourly is refused"),
        ),
    ];
    for doc in COMMAND_REF {
        let mut args: Vec<&str> = doc.verb.split_whitespace().collect();
        args.push("--help");
        all.push((args.join(" "), stdout_of(&args)));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![root.join("README.md")];
    markdown_files(&root.join("docs"), &mut files);
    for file in files {
        let text = fs::read_to_string(&file).expect("a readable Markdown file");
        all.push((file.display().to_string(), text));
    }
    all
}

fn examples(engine: &mut Engine) -> Vec<Example> {
    let mut all = Vec::new();
    for (source, text) in surfaces(engine) {
        for (rule, refused) in rules_in(&text) {
            all.push(Example {
                source: source.clone(),
                rule,
                refused,
            });
        }
    }
    all
}

#[test]
fn every_repeat_example_is_accepted_and_every_refused_one_refused() {
    let mut engine = Engine::open_in_memory().expect("open a store");
    let all = examples(&mut engine);
    let wrong: Vec<String> = all
        .iter()
        .filter(|e| refusal(&mut engine, &e.rule).is_some() != e.refused)
        .map(|e| {
            let says = if e.refused { "refused" } else { "accepted" };
            format!("{}: {:?} is not {says}", e.source, e.rule)
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // One rule only that surface has, so none of them can go unread.
    for (source, rule) in [
        ("modify --help", "every monday"),
        ("add --help", "every 3 days"),
        ("tasqx docs", "monthly on the last friday"),
        ("the refusal", "every monday"),
        ("Dates-Reminders-and-Recurrence.md", "monthly on day 31"),
    ] {
        let read = |e: &Example| e.source.ends_with(source) && e.rule == rule;
        assert!(all.iter().any(read), "{source} no longer shows {rule:?}");
    }
    assert!(all.iter().any(|e| e.refused), "no refused example was read");
}

/// The scan finds a wrong example in each way the documents write one.
#[test]
fn the_scan_reads_every_way_a_rule_is_written() {
    let found = |text: &str| rules_in(text).pop();
    let shown = |rule: &str| Some((rule.to_string(), false));
    assert_eq!(found("repeat:\"mondays\""), shown("mondays"));
    assert_eq!(found("add x repeat:yearly, then"), shown("yearly"));
    assert_eq!(found("add x every:month"), shown("every month"));
    assert_eq!(found("--repeat \"on monday\""), shown("on monday"));
    assert_eq!(
        found("{\\\"recurrence\\\":\\\"hourly\\\"}"),
        shown("hourly")
    );
    assert_eq!(found("write `every\nblue moon`"), shown("every blue moon"));
    assert_eq!(
        found("Anything else is refused, such as `weekly on x`."),
        Some(("weekly on x".to_string(), true))
    );
    for none in [
        "[--repeat r]",
        "--repeat <REPEAT>",
        "`repeat:…` (or `every:`/`recur:`)",
        "\"recurrence\": null",
    ] {
        assert_eq!(found(none), None, "{none}");
    }
}
