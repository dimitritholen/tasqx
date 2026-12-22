//! What a note is called: the title `note.promote` gives it, and the words
//! that name it where its number is not enough.

use serde_json::{json, Value};

/// The longest title `note.promote` derives from a body, in characters,
/// before the `…` that says it was cut.
const NOTE_TITLE_CHARS: usize = 80;

/// The title `note.promote` derives: the body's first non-blank line,
/// trimmed, cut at the last word break inside [`NOTE_TITLE_CHARS`] (or at
/// the limit when there is none in its second half) and marked with `…`.
pub(super) fn note_title(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= NOTE_TITLE_CHARS {
        return line.to_string();
    }
    let cut: String = line.chars().take(NOTE_TITLE_CHARS).collect();
    let at = match cut.rfind(char::is_whitespace) {
        Some(i) if cut[..i].chars().count() >= NOTE_TITLE_CHARS / 2 => i,
        _ => cut.len(),
    };
    format!("{}…", cut[..at].trim_end())
}

/// What names a note to a person who knew it by a number it no longer has: the
/// title `note.promote` would give it, with every control character out and a
/// tab read as a space.
pub fn note_first_words(body: &str) -> String {
    let title = note_title(body);
    let spaced = title.chars().map(|c| if c == '\t' { ' ' } else { c });
    spaced.filter(|c| !c.is_control()).collect()
}

/// One entry of `store.import`'s `notes_renumbered` (D241, D355).
pub(super) fn renumbered(id: &str, from: i64, to: i64, body: &str) -> Value {
    json!({ "id": id, "from": from, "to": to, "text": note_first_words(body) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_first_non_blank_line_cut_at_a_word() {
        assert_eq!(note_title("\n  hello  \nworld"), "hello");
        let long = format!("{} tail", "word ".repeat(20));
        let t = note_title(&long);
        assert!(t.ends_with("word…"), "{t}");
        assert!(t.chars().count() <= 81, "{t}");
        let unbroken = "x".repeat(100);
        assert_eq!(note_title(&unbroken), format!("{}…", "x".repeat(80)));
    }

    /// Task #251: one line, with nothing in it that could steer a terminal.
    #[test]
    fn the_first_words_hold_no_control_character() {
        assert_eq!(note_first_words("\n  Buy\tmilk \nand bread"), "Buy milk");
        assert_eq!(note_first_words("a\u{1b}[31mb\u{7}\u{9b}c"), "a[31mbc");
        let long = "word ".repeat(40);
        assert_eq!(note_first_words(&long), note_title(&long));
    }
}
