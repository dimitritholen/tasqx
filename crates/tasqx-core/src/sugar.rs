//! The CLI's inline capture sugar, as a token RECOGNISER (DESIGN.md §5, D169).
//!
//! The parser that turns `add "fix crash +bug due:friday"` into fields lives in
//! the CLI (`tasqx-cli/src/sugar.rs`); only the judgement "is this word sugar"
//! lives here, because the JSON/MCP door needs it too. That door stores a
//! title verbatim — it parses no sugar — and `task.add`/`task.modify` name the
//! sugar-shaped words they stored in a `warnings` entry (#621), so an agent
//! carrying a CLI habit is told rather than silently handed a task with no tag
//! and no due date. One recogniser, so the warning and the CLI can never
//! disagree about what counts as sugar (D30).

/// Which field a value key fills.
///
/// The key's *spelling* is data; the field it fills is a type. Dispatching on
/// this rather than on the string is what makes the loop's arm list exhaustive
/// — the compiler checks every key has a home, so an alias cannot be added to
/// the table and then quietly go nowhere.
/// `Copy` so the table can be read by value; the loop matches on patterns and
/// needs no `PartialEq`.
///
/// Public since the CLI's shell-completion dispatcher branches on it. That is
/// the point of the type rather than a leak of it: `complete::candidates` has
/// to answer "what can follow `project:`?" differently from "what can follow
/// `due:`?", and matching the VARIANT means the compiler asks that question
/// again for every key added to [`VALUE_KEYS`]. Matching the spelling would let
/// a new key quietly inherit whichever arm its string happened to fall into.
#[derive(Clone, Copy)]
pub enum ValueKey {
    /// `project:` / `proj:`.
    Project,
    /// `due:`.
    Due,
    /// `scheduled:` / `sched:`.
    Scheduled,
    /// `wait:`.
    Wait,
    /// The value IS the rule (`repeat:`/`recur:`).
    Repeat,
    /// The value is the rule's tail; `every ` is prepended (`every:`).
    Every,
    /// `remind:`.
    Remind,
    /// `estimate:` / `est:`.
    Estimate,
}

/// Sugar keys that take a *value*, listed longest-first (`estimate:` before
/// `est:`, `project:` before `proj:`). Used to spot an argv element the shell
/// already quoted for us, and — via [`split_key`] — to dispatch the CLI's parse loop,
/// so the two cannot disagree about what counts as sugar (D30).
///
/// The order is a courtesy, not the mechanism: every spelling ends in `:` and no
/// spelling is a prefix of another (`est:` does not open `estimate:`), so at
/// most one entry can match a token and `split_key` cannot depend on the order.
/// That prefix-freeness is the invariant, pinned by
/// `no_value_key_is_a_prefix_of_another`; add a spelling that breaks it and the
/// order becomes load-bearing, so the test fails first.
pub const VALUE_KEYS: [(&str, ValueKey); 12] = [
    ("scheduled:", ValueKey::Scheduled),
    ("estimate:", ValueKey::Estimate),
    ("project:", ValueKey::Project),
    ("remind:", ValueKey::Remind),
    ("repeat:", ValueKey::Repeat),
    ("every:", ValueKey::Every),
    ("recur:", ValueKey::Repeat),
    ("sched:", ValueKey::Scheduled),
    ("proj:", ValueKey::Project),
    ("wait:", ValueKey::Wait),
    ("due:", ValueKey::Due),
    ("est:", ValueKey::Estimate),
];

/// The tag a `+` token names, or `None` if it names none.
///
/// C6's rule for `+`: a token this declines must reach the TITLE. A bare `+`
/// used to be claimed by the tag branch, fail the non-empty check, and then be
/// unreachable by the title branch — pure deletion, at exit 0, with no warning.
/// `tasqx add -- "Implement Display + std::error::Error"` stored a title with no
/// `+` in it and created no tag. `+` is ordinary prose in a technical title
/// ("Display + Error", "C++", "a + b"), so the loss is not exotic.
///
/// A phone number is declined too: see [`phone_words`].
pub fn tag_of(tok: &str) -> Option<&str> {
    tok.strip_prefix('+')
        .filter(|t| !t.is_empty() && phone_words(tok.split_whitespace()) == 0)
}

/// How many of `words`, counted from the first, it takes to see that a phone
/// number starts there: `+31612345678` is one, `+31 6 12345678` is three. Zero
/// when none does.
///
/// `add "Call +31612345678 back"` stored "Call back" and the tag `31612345678`
/// (D385). A number has 8 digits, about the shortest with a country code, to 15,
/// the most that E.164 allows. So `+2026` and `+42` stay tags, and so does a
/// date such as `+2026-12-28`.
pub fn phone_words<'a>(words: impl Iterator<Item = &'a str>) -> usize {
    let mut digits = 0;
    for (i, word) in words.enumerate() {
        let part = if i == 0 {
            word.strip_prefix('+')
        } else {
            Some(word)
        };
        // The last group of a number can read as a date: `+31 6 20100314`. Only
        // a hyphenated date is surely one there.
        let is_date = (i == 0 || word.contains('-')) && part.is_some_and(is_date);
        let Some(more) = part.filter(|_| !is_date).and_then(phone_digits) else {
            return 0;
        };
        digits += more;
        if digits >= 8 {
            return if digits <= 15 { i + 1 } else { 0 };
        }
    }
    0
}

fn is_date(word: &str) -> bool {
    without_punctuation(word)
        .parse::<jiff::civil::Date>()
        .is_ok()
}

fn without_punctuation(word: &str) -> &str {
    word.trim_end_matches([',', ';', ':', '.', '?', '!'])
}

/// The digits in one written part of a phone number, or `None` for another word.
fn phone_digits(word: &str) -> Option<usize> {
    let part = without_punctuation(word);
    let is_part = part.starts_with(|c: char| c.is_ascii_digit() || c == '(')
        && part
            .chars()
            .all(|c| c.is_ascii_digit() || "-.()/".contains(c));
    is_part.then(|| part.chars().filter(char::is_ascii_digit).count())
}

/// The value key a token opens with, and the value after it — or `None` when the
/// token is not sugar at all and belongs to the title.
///
/// Two refusals, both of which used to be silent corruption:
///
/// **`::` is a path separator, not a key.** Every value key is also a plausible
/// first segment of a Rust module path, which is this project's own task
/// vocabulary. A bare `strip_prefix` read `recur::advance_once` as the
/// recurrence rule `":advance_once"` and refused the whole command, naming a
/// rule the user never wrote; `project::config` was worse — accepted, project
/// silently set to `:config`, and the word removed from the title.
///
/// **An empty value names nothing**, so `due:` alone is a word. It used to be
/// claimed by its branch and then dropped, exactly like the bare `+`.
///
/// The key is resolved ONCE, by first prefix match against [`VALUE_KEYS`], and
/// only then judged, so a token one key declines never falls through to
/// another.
pub fn split_key(tok: &str) -> Option<(ValueKey, &str)> {
    let (key, value) = VALUE_KEYS
        .iter()
        .find_map(|&(spelling, key)| Some((key, tok.strip_prefix(spelling)?)))?;
    (!value.is_empty() && !value.starts_with(':')).then_some((key, value))
}

/// Does this token reach a sugar branch of the CLI's `parse_add` loop rather than the
/// title branch?
///
/// Derived from the very functions the loop dispatches on — [`tag_of`],
/// [`split_key`], and the colon-less `!` — so a new sugar key joins this answer
/// by being added to [`VALUE_KEYS`], not by someone remembering a second list,
/// and a token one of them DECLINES is title text here too. That is D30's rule
/// ("when a fix can be spelled 'derive it' or 'keep a list in sync', derive it")
/// at the one place where getting it wrong decides between storing an element
/// verbatim and rejoining its words.
///
/// It matters in both directions. When this said `starts_with('+')` while the
/// loop required a non-empty tag, `add "Display + Error"` was denied the
/// verbatim path AND had its `+` eaten by the loop. When it said
/// `starts_with("recur:")`, `add "fix recur::advance_once"` was likewise denied
/// it and lost the word.
pub fn is_sugar_token(t: &str) -> bool {
    tag_of(t).is_some() || t.starts_with('!') || split_key(t).is_some()
}

/// The words of `title` the CLI would have read as inline sugar, as typed.
///
/// Split with [`crate::filter::split_words`], the scanner the CLI's sugar
/// uses, so `due:"in 3 days"` is one word; a title that scanner refuses (an
/// unterminated quote) falls back to whitespace, since this only names words
/// and never rejects a title the JSON door accepts.
pub(crate) fn inline_sugar_tokens(title: &str) -> Vec<String> {
    let words: Vec<String> = match crate::filter::split_words(title, "title") {
        Ok(words) => words.into_iter().map(|w| w.text).collect(),
        Err(_) => title.split_whitespace().map(str::to_string).collect(),
    };
    let mut found = Vec::new();
    let mut rest = words.as_slice();
    while let Some(word) = rest.first() {
        let phone = phone_words(rest.iter().map(String::as_str));
        if phone == 0 && is_sugar_token(word) {
            found.push(word.clone());
        }
        rest = &rest[phone.max(1)..];
    }
    found
}

/// The additive `warnings` entry for a title carrying sugar, or `None`.
pub(crate) fn title_sugar_warning(title: &str) -> Option<String> {
    let found = inline_sugar_tokens(title);
    (!found.is_empty()).then(|| {
        format!(
            "title contains CLI inline sugar this door does not parse: {} — stored verbatim; \
             set tags, due, project, priority and estimate through their own fields",
            found.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_value_key_is_a_prefix_of_another() {
        for (a, _) in VALUE_KEYS {
            assert!(a.ends_with(':'), "{a} must end in a colon");
            for (b, _) in VALUE_KEYS {
                assert!(a == b || !b.starts_with(a), "{a} is a prefix of {b}");
            }
        }
    }

    #[test]
    fn a_plus_before_a_phone_number_names_no_tag() {
        for phone in [
            "+31612345678",
            "+31-6-12345678",
            "+31(0)612345678",
            "+31612345678,",
            "+31 6 12345678",
            "+31 6 20100314",
            "+1 555 123 4567",
            "+3120 1234567",
        ] {
            assert_eq!(tag_of(phone), None, "{phone}");
            let title = format!("call {phone} back");
            assert!(inline_sugar_tokens(&title).is_empty(), "{title}");
        }
        for tag in [
            "api",
            "42",
            "2026",
            "2026-12-28",
            "1.2.3",
            "31612345678x",
            "1234567890123456",
        ] {
            assert_eq!(tag_of(&format!("+{tag}")), Some(tag));
        }
        assert_eq!(inline_sugar_tokens("ship +42 2026-12-28"), ["+42"]);
        assert_eq!(inline_sugar_tokens("+42 for 12345678 users"), ["+42"]);
    }

    #[test]
    fn names_the_sugar_words_and_nothing_else() {
        assert_eq!(
            inline_sugar_tokens("fix crash +bug due:friday project:x !H est:2h"),
            ["+bug", "due:friday", "project:x", "!H", "est:2h"]
        );
        assert_eq!(
            inline_sugar_tokens(r#"ship due:"in 3 days""#),
            ["due:in 3 days"]
        );
        for prose in [
            "Display + Error",
            "fix recur::advance_once",
            "due: soon",
            r"\+x",
            "C++",
        ] {
            assert!(inline_sugar_tokens(prose).is_empty(), "{prose}");
        }
        assert_eq!(inline_sugar_tokens(r#"odd "quote +tag"#), ["+tag"]);
    }
}
