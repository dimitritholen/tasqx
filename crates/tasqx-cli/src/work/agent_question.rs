//! The one question `work` asks before a launch: which agent. What was typed
//! before it was shown is no answer to it, and neither is a held Enter (D344).

use std::io::{self, BufRead, Write};
use std::time::{Duration, Instant};

use crate::tui::discard_typed_input;
use crate::tui::list::KeyGate;

/// One line on stderr, one line read: the single pre-launch question.
pub(super) fn ask_agent(options: &[&'static str]) -> Option<&'static str> {
    let listed: Vec<String> = options
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{}) {o}", i + 1))
        .collect();
    eprint!(
        "Launch which agent? {}  [Enter: {}, q: cancel] ",
        listed.join("  "),
        options[0]
    );
    // The Enter that launched from the chooser, or ran the command, may have
    // repeated into the input already.
    discard_typed_input();
    let _ = io::stderr().flush();
    let shown = Instant::now();
    let stdin = io::stdin();
    let mut stdin = stdin.lock();
    read_answer(
        || {
            let mut line = String::new();
            match stdin.read_line(&mut line) {
                Ok(0) | Err(_) => None,
                Ok(_) => Some((line, shown.elapsed())),
            }
        },
        options,
    )
}

/// The answer, from lines read with how long after the question each came;
/// `None` at the end of the input. A held Enter goes on repeating after the
/// input was flushed, so an empty line sooner after the question than any
/// keyboard's first repeat, or sooner after such a line than its slowest
/// repeat, is that key and not the reader's: D320's pauses, as `KeyGate`
/// holds them.
pub(super) fn read_answer(
    mut next_line: impl FnMut() -> Option<(String, Duration)>,
    options: &[&'static str],
) -> Option<&'static str> {
    let mut held_until = KeyGate::FIRST_REPEAT;
    loop {
        let (line, at) = next_line()?;
        if line.trim().is_empty() && at < held_until {
            held_until = held_until.max(at + KeyGate::NEXT_REPEAT);
            continue;
        }
        return parse_answer(&line, options);
    }
}

/// The answer to the one agent question: Enter is the first option, a name
/// or its number picks it, anything else (`q`, EOF) cancels.
pub(super) fn parse_answer(line: &str, options: &[&'static str]) -> Option<&'static str> {
    let a = line.trim();
    if a.is_empty() {
        return options.first().copied();
    }
    if let Ok(n) = a.parse::<usize>() {
        return n.checked_sub(1).and_then(|i| options.get(i).copied());
    }
    options.iter().copied().find(|o| *o == a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: &[&str] = &["claude", "codex"];

    /// Lines as the reader would type them, each `ms` after the question.
    fn typed(lines: &[(&str, u64)]) -> impl FnMut() -> Option<(String, Duration)> {
        let mut lines: Vec<(String, Duration)> = lines
            .iter()
            .map(|(l, ms)| (l.to_string(), Duration::from_millis(*ms)))
            .collect();
        lines.reverse();
        move || lines.pop()
    }

    /// The Enter that launched from the chooser is still held: a repeat that
    /// came after the flush, and those after it, answer nothing. The name the
    /// reader then types does.
    #[test]
    fn a_held_enter_repeating_after_the_question_answers_nothing() {
        let repeats = [("\n", 30), ("\n", 560), ("\n", 590), ("\n", 1100)];
        let mut lines = repeats.to_vec();
        lines.push(("codex\n", 2500));
        assert_eq!(read_answer(typed(&lines), BOTH), Some("codex"));
    }

    #[test]
    fn a_name_or_its_number_picks_it_and_enter_takes_the_default() {
        assert_eq!(read_answer(typed(&[("codex\n", 900)]), BOTH), Some("codex"));
        assert_eq!(read_answer(typed(&[(" 2 \n", 50)]), BOTH), Some("codex"));
        assert_eq!(read_answer(typed(&[("\n", 2000)]), BOTH), Some("claude"));
        assert_eq!(read_answer(typed(&[("q\n", 2000)]), BOTH), None);
        assert_eq!(read_answer(typed(&[]), BOTH), None);
    }

    #[test]
    fn enter_takes_the_default_and_anything_unknown_cancels() {
        let o = BOTH;
        assert_eq!(parse_answer("\n", o), Some("claude"));
        assert_eq!(parse_answer(" codex \n", o), Some("codex"));
        assert_eq!(parse_answer("2", o), Some("codex"));
        assert_eq!(parse_answer("0", o), None);
        assert_eq!(parse_answer("3", o), None);
        assert_eq!(parse_answer("q", o), None);
    }
}
