//! The marks inside a paragraph: code, strong and emphasis.

use std::collections::HashMap;

use super::Ink;

/// `code`, `**strong**` and `*emphasis*` spans, without their markers. A
/// marker with no partner is text, and so is a `*` between two words or
/// numbers. A run of more than three stars is no marker, so it stands.
///
/// It reads the text once: an opener with no closer after it is known to be
/// text without another look at the rest ([`Closers`]), and a span ends at the
/// first closer of its kind. What is inside holds none of that kind, so spans
/// nest three deep at most, however many markers there are.
pub(super) fn inline(text: &str) -> Vec<(Ink, &str)> {
    let last = Closers::of(text);
    let mut out: Vec<(Ink, &str)> = Vec::new();
    // Where the plain text not yet passed on begins, and where to look next.
    let (mut plain, mut at) = (0, 0);
    while let Some((i, run)) = next_run(text, at) {
        at = i + run.len();
        let Some((ink, inner, end)) = span(text, i, run, &last) else {
            continue;
        };
        if plain < i {
            out.push((Ink::Text, &text[plain..i]));
        }
        if ink == Ink::Code {
            out.push((ink, inner));
        } else {
            out.extend(inline(inner).into_iter().map(|(i, t)| match i {
                Ink::Text => (ink, t),
                i => (i, t),
            }));
        }
        (plain, at) = (end, end);
    }
    if plain < text.len() {
        out.push((Ink::Text, &text[plain..]));
    }
    out
}

/// The start of the last run of each length that can close a span: ticks by
/// their exact number, stars as one, two or three.
#[derive(Default)]
struct Closers {
    ticks: HashMap<usize, usize>,
    stars: HashMap<usize, usize>,
}

impl Closers {
    fn of(text: &str) -> Self {
        let mut last = Closers::default();
        let mut at = 0;
        while let Some((i, run)) = next_run(text, at) {
            at = i + run.len();
            if run.starts_with('`') {
                last.ticks.insert(run.len(), i);
            } else if closes(text, i, run) {
                last.stars.insert(run.len(), i);
            }
        }
        last
    }
}

/// The next run of one marker from byte `at`, and where it starts.
fn next_run(text: &str, at: usize) -> Option<(usize, &str)> {
    let i = at + text[at..].find(['`', '*'])?;
    let rest = &text[i..];
    let after = rest.trim_start_matches(char::from(rest.as_bytes()[0]));
    Some((i, &rest[..rest.len() - after.len()]))
}

/// Whether a run of stars at `i` can end a span: three at most, text right
/// before it, and no word right after.
fn closes(text: &str, i: usize, run: &str) -> bool {
    let before = text[..i].chars().next_back();
    let after = text[i + run.len()..].chars().next();
    run.len() <= 3
        && before.is_some_and(|c| !c.is_whitespace())
        && !after.is_some_and(char::is_alphanumeric)
}

/// The span the run at `i` opens: its ink, the text inside, and where it
/// ends.
fn span<'a>(text: &'a str, i: usize, run: &str, last: &Closers) -> Option<(Ink, &'a str, usize)> {
    if run.starts_with('`') {
        code(text, i, run, last)
    } else {
        stars(text, i, run, last)
    }
}

fn code<'a>(text: &'a str, i: usize, run: &str, last: &Closers) -> Option<(Ink, &'a str, usize)> {
    last.ticks.get(&run.len()).filter(|&&l| l > i)?;
    let from = i + run.len();
    let mut at = from;
    loop {
        let (end, close) = next_run(text, at)?;
        at = end + close.len();
        if close == run {
            return Some((Ink::Code, &text[from..end], at));
        }
    }
}

fn stars<'a>(text: &'a str, i: usize, run: &str, last: &Closers) -> Option<(Ink, &'a str, usize)> {
    // Three open strong text around emphasis.
    let (n, ink) = match run.len() {
        1 => (1, Ink::Emph),
        2 | 3 => (2, Ink::Strong),
        _ => return None,
    };
    let mut at = i + run.len();
    let word = text[..i].chars().next_back();
    let opens = text[at..].chars().next();
    let closed = [n, 3]
        .iter()
        .any(|k| last.stars.get(k).is_some_and(|&l| l > i));
    if word.is_some_and(char::is_alphanumeric) || opens.is_none_or(char::is_whitespace) || !closed {
        return None;
    }
    loop {
        let (end, close) = next_run(text, at)?;
        at = end + close.len();
        let ours = close.len() == n || close.len() == 3;
        if close.starts_with('*') && ours && closes(text, end, close) {
            // The marks nearest the edge are this span's.
            return Some((ink, &text[i + n..at - n], at));
        }
    }
}
