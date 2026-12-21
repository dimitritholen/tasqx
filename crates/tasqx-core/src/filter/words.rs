//! Text to words and back: the tokenizer, its one quoting rule, and [`quote`].

use super::*;

/// Render `value` as a filter literal that parses back to exactly `value`.
///
/// This is the ONE escaping helper. Every caller that composes a filter from a
/// value it did not itself write — a project name, a tag — goes through it
/// rather than interpolating, because interpolation is correct right up until
/// the day someone names a project `Home Renovation` and the composed filter
/// starts answering a different question without saying so.
///
/// It quotes unconditionally, including values that would not have needed it.
/// A "does this need quoting?" branch is one more thing to get wrong for no
/// gain: the composed filter is machine-read, never shown.
pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        // Only these two are special inside quotes, so only these two are escaped.
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Compose one filter string from argv by joining the elements with a space.
///
/// It deliberately does NOT guess. An earlier version tried to put back the
/// quoting the shell removed: an element carrying whitespace and leading with a
/// value-taking prefix had its value re-quoted, so `list +"needs paint"` (which
/// reaches us as the single element `+needs paint`) meant the spaced tag.
///
/// That heuristic was reverted because the two readings it chose between are
/// GENUINELY ambiguous, and it therefore had to be wrong for somebody.
/// `project:Work and (+bug or +review)` arriving as one element is a valid
/// reading of both "one project name containing spaces" and "a whole filter
/// expression the user quoted as one argument" — and the heuristic answered
/// `list "+api or +web"` with a confident `No tasks.`, because it read the
/// expression as one tag literally named `api or +web`. It caused two bugs that
/// way. A guess that returns a silent wrong answer is worse than a refusal:
/// that is D27's own rule, and this heuristic was the thing D27 exists to
/// forbid, one layer up at the argv boundary.
///
/// So the ambiguity is handed to the user, who is the only one who knows which
/// they meant, and the grammar already gives them a way to say it: LITERAL
/// quotes, which survive the shell and reach `tokenize` intact.
///
/// ```text
/// tasqx list 'project:"Home Renovation"'   # the spaced value
/// tasqx list '+"needs paint"'              # the spaced tag
/// tasqx list "+api or +web"                # the expression
/// ```
///
/// The consequence, which is intended: `list project:Home Renovation` with the
/// shell eating the quotes is `project:Home` plus a stray token `Renovation`,
/// and is REFUSED. It fails loudly instead of answering wrongly, and
/// the project check (D109) is what refuses `project:Home Renovation`.
pub fn from_argv(args: &[String]) -> String {
    args.join(" ")
}

/// One token, plus whether any part of it arrived quoted.
///
/// The flag is not decoration: a quoted token must never be read as the keyword
/// `and`/`or` or as a `(`/`)`, otherwise a project named `and` would still be
/// unfilterable after all this. Quoting suppresses metacharacter meaning, which
/// is the whole point of quoting.
pub(super) struct Tok {
    pub(super) text: String,
    pub(super) quoted: bool,
}

/// Split into tokens, breaking out parentheses as their own tokens even when
/// glued to a word (`(+api` => `(`, `+api`), and honouring double quotes.
///
/// Inside `"..."`, whitespace and parentheses are ordinary characters, `\"` is a
/// literal quote and `\\` a literal backslash. Quotes may cover part of a token
/// (`project:"Home Renovation"`), which is what keeps the predicate prefixes
/// (`project:`, `+`, `-`) outside the quoted run where a reader expects them.
///
/// Fallible now: an unterminated quote is refused rather than closed at end of
/// input, for the same reason an unclosed `(` is — silently guessing evaluates
/// a filter the user did not write.
pub(super) fn tokenize(input: &str) -> Result<Vec<Tok>, FilterError> {
    scan(input, Parens::Break, "filter")
}

/// Does a bare `(`/`)` end the current token?
///
/// Only the read side has grouping. On the write side a paren is ordinary text
/// in a title (`add "call (mom)"`), so breaking there would be a new bug in
/// service of sharing code. This is the ONLY axis on which the two sides differ,
/// and it is lexical bookkeeping, not quoting — the quoting rule below is shared
/// character for character, which is the whole point of [`split_words`].
#[derive(PartialEq)]
enum Parens {
    Break,
    Ordinary,
}

/// A word produced by [`split_words`], plus whether any part of it arrived quoted.
///
/// The flag travels with the word because callers need to distinguish a value
/// the user *delimited* from one that merely happens to be one word: the read
/// side uses it to stop a quoted `and` being read as the keyword, the write side
/// to know whether a project name it failed to resolve could have been cut at a
/// space it never saw.
pub struct Word {
    /// The word with its quoting removed and its escapes resolved — what the
    /// user meant, not what they typed.
    pub text: String,
    /// True when ANY part of the word arrived inside `"…"`. A whole-word flag
    /// because that is the granularity every caller asks at; a partially quoted
    /// value like `project:"Home Renovation"` is still "the user delimited this".
    pub quoted: bool,
}

/// Split `input` into words under the ONE quoting rule of [`GRAMMAR`]'s
/// `QUOTED`, with `(`/`)` treated as ordinary characters.
///
/// This exists so the write side (`cli/sugar.rs`) can obey the rule the read
/// side documents instead of carrying a second, subtly different tokenizer.
/// It did carry one, and the two disagreed about the same syntax: a `"` was a
/// pure delimiter there with no escape at all, so `add '+say"hi'` stored the tag
/// `sayhi` — a value the user never typed — and `project:"My \"Big\" Project"`
/// stored the mangled `My \Big\ Project`. A value containing a quote was
/// therefore unrepresentable on the write side, which made the escape this
/// grammar documents unmatchable for tags: `filter::quote` could emit it and no
/// write path could produce a value needing it.
///
/// `context` names the surface in the error text, because "unterminated quote in
/// filter" is a lie when the line being refused was a `tasqx add`.
pub fn split_words(input: &str, context: &str) -> Result<Vec<Word>, FilterError> {
    scan(input, Parens::Ordinary, context).map(|ts| {
        ts.into_iter()
            .map(|t| Word {
                text: t.text,
                quoted: t.quoted,
            })
            .collect()
    })
}

fn scan(input: &str, parens: Parens, context: &str) -> Result<Vec<Tok>, FilterError> {
    let unterminated = || FilterError::UnterminatedQuote {
        context: context.to_string(),
    };
    let mut toks = Vec::new();
    let mut cur = String::new();
    // Tracked apart from `cur.is_empty()` so that `""` is an empty token — which
    // `predicate` then rejects by name — rather than no token at all.
    let mut started = false;
    let mut quoted = false;
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                started = true;
                quoted = true;
                loop {
                    match chars.next() {
                        None => return Err(unterminated()),
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '\\')) => cur.push(e),
                            None => return Err(unterminated()),
                            Some(other) => {
                                return Err(FilterError::UnknownEscape {
                                    context: context.to_string(),
                                    escaped: other,
                                });
                            }
                        },
                        Some(x) => cur.push(x),
                    }
                }
            }
            '(' | ')' if parens == Parens::Break => {
                if started {
                    toks.push(Tok {
                        text: std::mem::take(&mut cur),
                        quoted,
                    });
                    started = false;
                    quoted = false;
                }
                toks.push(Tok {
                    text: c.to_string(),
                    quoted: false,
                });
            }
            c if c.is_whitespace() => {
                if started {
                    toks.push(Tok {
                        text: std::mem::take(&mut cur),
                        quoted,
                    });
                    started = false;
                    quoted = false;
                }
            }
            _ => {
                started = true;
                cur.push(c);
            }
        }
    }
    if started {
        toks.push(Tok { text: cur, quoted });
    }
    Ok(toks)
}
