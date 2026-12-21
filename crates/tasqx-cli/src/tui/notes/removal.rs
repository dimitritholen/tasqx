//! Removing a note: the question, what it holds, and its answer (D322, #75).

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::Span;
use ratatui::Frame;

use super::{App, Note};
use crate::tui::browser::RowInk;
use crate::tui::keys::STILL_HELD;
use crate::tui::task_row::{self, cells};
use crate::tui::{line_at, Hint, Key};

/// The note an open question is about, as it was shown when `x` was pressed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Asked {
    pub(super) id: String,
    pub(super) short_id: i64,
    pub(super) rev: i64,
    /// An import can put other words under the same rev, so the rev alone
    /// does not say the note is still the one shown.
    pub(super) body: String,
}

impl Asked {
    pub(super) fn of(n: &Note) -> Self {
        Asked {
            id: n.id.clone(),
            short_id: n.short_id,
            rev: n.rev,
            body: n.stored().to_string(),
        }
    }

    pub(super) fn is(&self, n: &Note) -> bool {
        self.id == n.id && self.rev == n.rev && self.body == n.stored()
    }
}

impl App {
    /// The lines of a question no frame has shown yet, for the caller to look
    /// for on the frame it drew.
    pub(crate) fn unseen_question(&self) -> Option<Vec<String>> {
        (self.confirm.is_some() && !self.seen).then(|| self.answer().1)
    }

    /// The question was drawn whole and what was typed before that is gone.
    pub(crate) fn question_seen(&mut self) {
        self.seen = self.confirm.is_some();
    }

    pub(crate) fn is_asking(&self) -> bool {
        self.confirm.is_some()
    }

    /// A key that never came up repeated into the question, which stands: it
    /// is no answer. A `y` hears what to do about it.
    pub(crate) fn still_held(&mut self, key: &KeyEvent) {
        if matches!(key.code, KeyCode::Char('y' | 'Y')) {
            self.echo = Some((STILL_HELD.to_string(), true));
        }
    }

    pub(super) fn refuse_removal(&mut self, asked: &Asked) {
        let id = asked.short_id;
        self.echo = Some((
            format!("Note #{id} changed or left the list; nothing was removed"),
            true,
        ));
    }

    /// What stands under the note while a removal is asked or declined, and
    /// the column it starts in: the text's own where it fits there, else
    /// nearer the edge, wrapped when a long number still leaves it too wide.
    /// It is never cut, whatever the columns above it are.
    pub(super) fn answer(&self) -> (usize, Vec<String>) {
        let said = match (&self.confirm, &self.kept) {
            (Some(a), _) => vec![
                format!("Remove note #{} for good?", a.short_id),
                "This cannot be undone.".to_string(),
            ],
            (None, Some(k)) => vec![format!("Kept note #{}.", k.short_id)],
            (None, None) => Vec::new(),
        };
        let room = |indent: usize| (self.ls.size.0 as usize).saturating_sub(indent + 1);
        let indent = self.cols().indent();
        if said.iter().all(|s| cells(s) <= room(indent)) {
            return (indent, said);
        }
        let wrap = |s: &String| task_row::title_lines(s, room(3), 3, self.unicode);
        (3, said.iter().flat_map(wrap).collect())
    }

    pub(super) fn answer_rows(&self) -> usize {
        self.answer().1.len()
    }
}

/// While `x` waits for an answer.
pub(super) const CONFIRM_KEYS: &[Key] = &[
    Key {
        keys: "y",
        help: "remove the note for good",
        footer: Some(Hint {
            keys: "y",
            word: "remove permanently",
            rank: 0,
        }),
    },
    Key {
        keys: "n / esc",
        help: "keep it, as any other key does",
        footer: Some(Hint {
            keys: "n/esc",
            word: "keep",
            rank: 1,
        }),
    },
];

/// The question a removal asks, under the note it is about, or that the note
/// was kept. Returns the row under it.
pub(super) fn draw_answer(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect, y: u16) -> u16 {
    let style = if app.confirm.is_some() {
        ink.sty("danger")
    } else {
        RtStyle::default().add_modifier(Modifier::BOLD)
    };
    let (indent, lines) = app.answer();
    let mut y = y;
    for line in lines {
        let spans = vec![Span::raw(" ".repeat(indent)), Span::styled(line, style)];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::browser::testing::{all, press};
    use crate::tui::notes::tests::{app, at, ch, draw, inbox, note, y_of, J, N, PACKING, X};
    use crate::tui::notes::{Filter, Op, Outcome};
    use ratatui::crossterm::event::KeyModifiers;

    /// `x` asks first; only y removes, and anything else keeps the note.
    #[test]
    fn x_removes_only_after_a_y() {
        let mut a = app();
        assert_eq!(a.on_key(ch('x')), Outcome::Stay);
        assert!(all(&draw(&a, 100, 24)).contains("Remove note #4 for good?"));
        assert_eq!(a.on_key(ch('y')), Outcome::Stay, "nobody had seen it yet");
        a.on_key(ch('x'));
        a.question_seen();
        assert_eq!(
            a.on_key(ch('y')),
            Outcome::Do(Op::Remove {
                id: "uuid-4".into(),
                short_id: 4,
                rev: 40,
                body: "idea: a dark-mode toggle".into(),
            })
        );
        for no in [ch('n'), press(KeyCode::Esc), ch('q')] {
            a.on_key(ch('x'));
            a.question_seen();
            assert_eq!(a.on_key(no), Outcome::Stay, "{no:?} removed the note");
            assert!(all(&draw(&a, 100, 24)).contains("Kept note #4"));
        }
    }

    /// Task #75: the question names the note and what cannot be undone,
    /// under the note's own text, and the strip carries the two answers.
    #[test]
    fn the_question_stands_beside_the_note_it_is_about() {
        for (w, h) in [(40, 12), (56, 16), (80, 24), (120, 36)] {
            for keys in [
                &[J, J, J, X][..],
                &[KeyCode::Char('G'), X],
                &[J, J, J, KeyCode::Enter, X],
                &[J, J, J, KeyCode::Enter, KeyCode::Char('G'), X],
            ] {
                let (a, text) = at(inbox(), w, h, keys);
                let id = a.selected().unwrap().short_id;
                let y = y_of(&text, &format!("\u{25b8} #{id}"));
                let q = y_of(&text, &format!("Remove note #{id} for good?"));
                assert!(q > y, "{text}");
                assert!(
                    text.lines()
                        .nth(q + 1)
                        .unwrap()
                        .contains("This cannot be undone."),
                    "{text}"
                );
                let bar = text.lines().last().unwrap();
                assert!(
                    bar.contains("y remove permanently") && bar.contains("n/esc keep"),
                    "{text}"
                );
                assert!(!bar.contains("archive"), "{text}");
            }
        }
    }

    /// The whole question, or the whole receipt, is on screen wherever the
    /// note stands and however long its number is: its rows come before the
    /// neighbours', and its width does not depend on the columns above it. In
    /// a window of 16 rows the reader used to keep the neighbours and let the
    /// key strip cover the question, with `y` still armed under it.
    #[test]
    fn the_question_and_the_receipt_are_whole_at_every_size() {
        let wide = 9_007_199_254_740_993_i64;
        for id in [0, wide] {
            for (w, h) in [(40, 12), (40, 13), (56, 16), (60, 20), (80, 24)] {
                for last in [true, false] {
                    for open in [true, false] {
                        for long in [false, true] {
                            let body = |n: i64| {
                                if long {
                                    PACKING.repeat(3)
                                } else {
                                    format!("note {n}")
                                }
                            };
                            let v = (1..=14)
                                .rev()
                                .map(|n| note(id + n, &body(n), "open", None))
                                .collect();
                            let mut keys = vec![KeyCode::Char(if last { 'G' } else { 'j' })];
                            keys.extend(open.then_some(KeyCode::Enter));
                            keys.push(X);
                            let a = App::new(v, Filter::default(), true);
                            let (a, text) = at(a, w, h, &keys);
                            let n = a.selected().unwrap().short_id;
                            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
                            let q = format!("Remove note #{n} for good? This cannot be undone.");
                            assert!(flat.contains(&q), "{w}x{h}\n{text}");
                            let (_, text) = at(a, w, h, &[N]);
                            assert!(
                                text.contains(&format!("Kept note #{n}.")),
                                "{w}x{h}\n{text}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Only a plain lowercase y removes. Every other key keeps the note, says
    /// so in the question's place, and does nothing else.
    #[test]
    fn every_key_but_a_plain_y_keeps_the_note_and_goes_no_further() {
        let none = KeyModifiers::NONE;
        for open in [false, true] {
            for (code, m) in [
                (KeyCode::Char('n'), none),
                (KeyCode::Esc, none),
                (KeyCode::Char('Y'), KeyModifiers::SHIFT),
                (KeyCode::Char('Y'), none),
                (KeyCode::Char('y'), KeyModifiers::SHIFT),
                (KeyCode::Char('y'), KeyModifiers::ALT),
                (KeyCode::Char('y'), KeyModifiers::CONTROL),
                (KeyCode::Char('q'), none),
                (KeyCode::Char('j'), none),
                (KeyCode::Char('a'), none),
                (KeyCode::Char('x'), none),
                (KeyCode::Char('?'), none),
                (KeyCode::Enter, none),
            ] {
                let mut keys = vec![J, J, J];
                keys.extend(open.then_some(KeyCode::Enter));
                let (mut a, _) = at(inbox(), 80, 24, &keys);
                let mode = a.ls.mode;
                a.on_key(ch('x'));
                a.question_seen();
                assert_eq!(a.on_key(KeyEvent::new(code, m)), Outcome::Stay, "{code:?}");
                assert_eq!((a.ls.mode, a.ls.scroll), (mode, 0), "{code:?} went through");
                assert_eq!(a.selected().unwrap().short_id, 11, "{code:?} moved");
                assert!(!a.help.is_open(), "{code:?} went through");
                let text = all(&draw(&a, 80, 24));
                assert!(text.contains("Kept note #11."), "{code:?}\n{text}");
                assert!(!text.contains("for good?"), "{code:?}\n{text}");
                assert!(text.lines().last().unwrap().contains("archive"), "{text}");
                // A y after the receipt answers no question.
                assert_eq!(a.on_key(ch('y')), Outcome::Stay, "{code:?} left it open");
            }
        }
    }

    /// Esc in the reader after a cancelled removal goes back to the row.
    #[test]
    fn a_cancelled_removal_in_the_reader_returns_to_the_same_row() {
        let (_, before) = at(inbox(), 80, 24, &[J, J, J]);
        let (_, after) = at(
            inbox(),
            80,
            24,
            &[J, J, J, KeyCode::Enter, X, N, KeyCode::Esc],
        );
        assert_eq!(before, after);
    }

    /// Task #75, the one that must never fail: rows that change under an open
    /// question cannot turn the y on another note. Whatever arrives, y
    /// removes the note that was asked about, as it was shown, or nothing.
    #[test]
    fn a_refresh_under_the_question_never_removes_another_note() {
        let asked = Outcome::Do(Op::Remove {
            id: "uuid-3".into(),
            short_id: 3,
            rev: 30,
            body: "note 3".into(),
        });
        let open = |s: &[i64]| -> Vec<Note> {
            s.iter()
                .map(|&n| note(n, &format!("note {n}"), "open", None))
                .collect()
        };
        let mut edited = open(&[4, 3, 2]);
        edited[1].rev = 31;
        let mut imported = open(&[4, 3, 2]);
        imported[1] = note(3, "other words, same rev", "open", None);
        let mut filed = open(&[4, 3, 2]);
        filed[1].archived = true;
        for (name, fresh, y) in [
            ("rows above it", open(&[9, 8, 7, 4, 3, 2]), asked.clone()),
            ("another order", open(&[2, 3, 4]), asked.clone()),
            ("its neighbours gone", open(&[3]), asked.clone()),
            ("the note gone", open(&[4, 2, 1]), Outcome::Stay),
            ("every note gone", open(&[]), Outcome::Stay),
            ("the note edited", edited, Outcome::Stay),
            ("other words under its rev", imported, Outcome::Stay),
            ("the note archived out of view", filed, Outcome::Stay),
        ] {
            for reader in [false, true] {
                let mut a = App::new(open(&[4, 3, 2]), Filter::default(), true);
                a.observe(80, 24);
                a.on_key(ch('j'));
                if reader {
                    a.on_key(press(KeyCode::Enter));
                }
                a.on_key(ch('x'));
                let again = fresh
                    .iter()
                    .map(|n| {
                        let mut c = note(n.short_id, &n.body, "open", None);
                        (c.rev, c.archived) = (n.rev, n.archived);
                        c
                    })
                    .collect();
                a.reload(again);
                let text = all(&draw(&a, 80, 24));
                assert_eq!(
                    text.contains("Remove note #3 for good?"),
                    y != Outcome::Stay,
                    "{name}: the question and the answer disagree\n{text}"
                );
                if y == Outcome::Stay {
                    assert!(text.contains("nothing was removed"), "{name}\n{text}");
                }
                a.question_seen();
                assert_eq!(a.on_key(ch('y')), y, "{name}, reader {reader}");
            }
        }
    }
}
