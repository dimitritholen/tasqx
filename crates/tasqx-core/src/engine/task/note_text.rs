//! A note cut to one line.

/// How much of a task's opening note `task.next` carries as its summary (D213).
const NEXT_SUMMARY_CHARS: usize = 400;

/// `s` on one line: every run of whitespace becomes a single space.
pub(super) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` cut to `max` characters on a character boundary, with `…` after a cut.
pub(crate) fn cut_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// A note's opening summary: its first paragraph — up to the first blank
/// line, `\r\n` or `\n` alike — on one line and cut at
/// [`NEXT_SUMMARY_CHARS`]. `task.next`'s summary, and D237's description.
///
/// The same text as `cut_chars(&one_line(paragraph), NEXT_SUMMARY_CHARS)`,
/// built in one pass that stops at the cut: D237 takes it for every open
/// task on every add.
pub(in crate::engine) fn opening_summary(body: &str) -> String {
    let words = body
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .flat_map(str::split_whitespace);
    let mut out = String::new();
    let mut chars = 0;
    for word in words {
        let space = (!out.is_empty()).then_some(' ');
        for c in space.into_iter().chain(word.chars()) {
            if chars == NEXT_SUMMARY_CHARS {
                out.push('…');
                return out;
            }
            out.push(c);
            chars += 1;
        }
    }
    out
}
