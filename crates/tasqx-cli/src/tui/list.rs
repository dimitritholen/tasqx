//! The list screen the pick and memory screens share: three modes, a cursor
//! over the ranked matches, a query, a scroll offset and the terminal's size,
//! with the keys that move them. Each screen keeps what is its own (the rows,
//! what `s` or Esc does, what the detail view shows) and asks this for the
//! rest, so a key means the same thing on both.
//!
//! A search has two states (D320). While it is typed ([`Mode::Search`]) the
//! header carries a caret and a live count, and Enter only ends the typing.
//! Once applied, the header says `filter applied`, and the list's own keys
//! are back. `tui::search_spans` draws both, and [`no_match`] is what either
//! shows when nothing is left.

use std::time::Duration;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::style::Style;
use ratatui::text::Span;

use crate::render;
use crate::tui::fuzzy;
use crate::tui::task_row::{cells, cut};

/// Which keys the screen is listening to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Moving through the list: j/k, Enter opens, `/` starts a search.
    List,
    /// Typing a query: every character is a letter, so j and q type j and q.
    Search,
    /// One item, full screen, scrolling.
    Detail,
}

/// Tells a press of one key by the reader from one the keyboard repeated (D320).
///
/// In `work`'s chooser the Enter that applies a search is also the key that
/// then launches an agent, and a held key repeats; `config edit` asks it of the
/// `y` that disconnects (D323). Windows reports every repeat as an ordinary
/// press, so the event kind says nothing; what tells them apart is that a held
/// key is not let go. After any press, the next one is the reader's own when:
///
/// - the key was seen to be let go in between; or
/// - the pause since is longer than any keyboard's repeat
///   ([`FIRST_REPEAT`](Self::FIRST_REPEAT) after the press itself,
///   [`NEXT_REPEAT`](Self::NEXT_REPEAT) after a repeat). That also lets the
///   reader back in when the release went to another window; or
/// - another key was pressed in between, on a terminal that has not shown it
///   reports releases. Where it has, the first can still be down under it.
///
/// Some terminals make up a release right behind every press, repeats
/// included. Such a pair arrives together, where a finger takes longer, so a
/// release says the key was let go only when it had to be waited for
/// ([`LET_GO`](Self::LET_GO)). One that came sooner leaves it to the pause.
///
/// Time is only ever the time spent waiting for the event, never the time the
/// screen took to draw or read the store: a slow frame leaves repeats queued,
/// and on the clock those would look far apart.
pub struct KeyGate {
    key: KeyCode,
    since: Option<SincePress>,
    /// This terminal reports when a key is really let go.
    reports_releases: bool,
    repeated: bool,
}

/// What has happened since the last press of the key.
#[derive(Default)]
struct SincePress {
    waited: Duration,
    /// A release came that a finger made.
    let_go: bool,
    /// That press repeated the one before it with no other key in between, so
    /// the keyboard is past its first, longer delay.
    was_repeat: bool,
    other_key: bool,
}

impl KeyGate {
    /// Longer than the longest delay Windows offers before a repeat (1 s).
    const FIRST_REPEAT: Duration = Duration::from_millis(1200);
    /// Longer than the slowest repeat Windows offers (2 a second).
    const NEXT_REPEAT: Duration = Duration::from_millis(600);
    const LET_GO: Duration = Duration::from_millis(20);

    /// A gate for `key`, which is not down.
    pub fn new(key: KeyCode) -> Self {
        KeyGate {
            key,
            since: None,
            reports_releases: false,
            repeated: false,
        }
    }

    /// Treat the key as already down: the Enter that ran the command which
    /// opened this screen can still be held.
    pub fn arm(&mut self) {
        self.since = Some(SincePress::default());
    }

    /// Hear one key event, which arrived after `waited`. Every event of every
    /// kind goes through here, also one the screen then ignores.
    pub fn hear(&mut self, key: &KeyEvent, waited: Duration) {
        if let Some(since) = &mut self.since {
            since.waited += waited;
        }
        match key.kind {
            KeyEventKind::Release => {
                let by_hand = waited >= Self::LET_GO;
                self.reports_releases |= by_hand;
                if let Some(since) = self.since.as_mut().filter(|_| key.code == self.key) {
                    since.let_go |= by_hand;
                }
            }
            _ if key.code != self.key => {
                match &mut self.since {
                    Some(since) if self.reports_releases => since.other_key = true,
                    since => *since = None,
                }
                self.repeated = false;
            }
            _ => {
                let other_key = self.since.as_ref().is_some_and(|since| since.other_key);
                self.repeated = self.since.as_ref().is_some_and(|since| {
                    let pause = if since.was_repeat && !since.other_key {
                        Self::NEXT_REPEAT
                    } else {
                        Self::FIRST_REPEAT
                    };
                    !since.let_go && since.waited < pause
                });
                self.since = Some(SincePress {
                    was_repeat: self.repeated && !other_key,
                    ..SincePress::default()
                });
            }
        }
    }

    /// Whether the press just heard is a repeat of an earlier one.
    pub fn repeated(&self) -> bool {
        self.repeated
    }

    /// Whether this terminal has reported a real release, so letting go is
    /// what the reader is asked for rather than a pause.
    pub fn reports_releases(&self) -> bool {
        self.reports_releases
    }
}

/// Cursor, query and scroll state of a screen that filters a list as you type.
pub struct ListState {
    /// Indices into the screen's rows that match `query`, best first; every
    /// row, in the caller's own order, while there is no query.
    pub matches: Vec<usize>,
    /// Position within `matches`, NOT within the rows.
    pub cursor: usize,
    /// What the reader has typed after `/`.
    pub query: String,
    pub mode: Mode,
    /// The first line the detail view shows.
    pub scroll: usize,
    pub size: (u16, u16),
    /// The item the reader was on when the query being typed dropped it, so
    /// taking that query back returns to it (D320). It is never a selection:
    /// what is listed is what acts. Moving, or keeping the filter with a
    /// match under the cursor, makes that match the reader's item instead.
    ///
    /// The row, and how many rows there were: an index names an item only in
    /// the rows it was read from, so rows of another length drop it, and
    /// [`ListState::rows_replaced`] finds it again by its ID.
    held: Option<(usize, usize)>,
}

impl ListState {
    pub fn new(len: usize) -> Self {
        ListState {
            matches: (0..len).collect(),
            cursor: 0,
            query: String::new(),
            mode: Mode::List,
            scroll: 0,
            size: (80, 24),
            held: None,
        }
    }

    /// The row index under the cursor, or `None` when nothing matches.
    pub fn selected(&self) -> Option<usize> {
        self.matches.get(self.cursor).copied()
    }

    /// Move the cursor by `by`, clamped at both ends — never wrapped, and
    /// never a usize underflow inside a raw-mode alt screen.
    pub fn step(&mut self, by: isize) {
        let last = self.matches.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + by).clamp(0, last.max(0)) as usize;
        self.choose_shown();
    }

    /// The match under the cursor is the reader's item now, when there is one.
    fn choose_shown(&mut self) {
        if self.selected().is_some() {
            self.held = None;
        }
    }

    /// Re-rank `0..len` against the query, keeping the highlight on the SAME
    /// item (see [`fuzzy::refilter`]), also across a query that dropped it
    /// in between. Until that one is back the highlight is the best match, and
    /// among equals it stays where it is (D322).
    pub fn refilter(&mut self, len: usize, score: impl Fn(usize, &[&str]) -> Option<i64>) {
        let held = self.held.filter(|&(_, rows)| rows == len).map(|(i, _)| i);
        let on = held.or(self.selected());
        let tied = fuzzy::refilter(len, &self.query, score, &mut self.matches, &mut self.cursor);
        let at = on.and_then(|on| self.matches.iter().position(|&i| i == on));
        let best = if self.cursor < tied { self.cursor } else { 0 };
        self.cursor = at.unwrap_or(best);
        self.held = on.filter(|_| at.is_none()).map(|i| (i, len));
    }

    /// The screen is about to replace its rows (a reload), after which there
    /// are `len`. `find` answers where the row at an old index is now, by its
    /// ID, or `None` when that item is gone; an index alone would hand the
    /// remembered place to whatever sits there after the reload.
    pub fn rows_replaced(&mut self, len: usize, find: impl FnOnce(usize) -> Option<usize>) {
        self.held = self.held.and_then(|(i, _)| Some((find(i)?, len)));
    }

    /// The list's keys that both screens share. `true` when the key was
    /// dealt with (a chord this screen has no use for is dealt with too, so
    /// it never types or quits); `false` leaves `s`, `q` and an Esc with
    /// nothing to undo to the screen.
    pub fn list_key(
        &mut self,
        key: KeyEvent,
        ctrl: bool,
        page: usize,
        len: usize,
        score: impl Fn(usize, &[&str]) -> Option<i64>,
    ) -> bool {
        let page = page as isize;
        match key.code {
            KeyCode::Char('n') if ctrl => self.step(1),
            KeyCode::Char('p') if ctrl => self.step(-1),
            KeyCode::Char('d') if ctrl => self.step(page / 2),
            KeyCode::Char('u') if ctrl => self.step(-page / 2),
            _ if ctrl => {}
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::PageDown => self.step(page),
            KeyCode::PageUp => self.step(-page),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => {
                self.cursor = self.matches.len().saturating_sub(1);
            }
            KeyCode::Char('/') => self.mode = Mode::Search,
            KeyCode::Enter => {
                if self.selected().is_some() {
                    self.mode = Mode::Detail;
                    self.scroll = 0;
                }
            }
            // Esc undoes the search first, and only leaves once there is
            // nothing left to undo, so the key that ends a search is never the
            // key that quits the screen by surprise.
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refilter(len, score);
            }
            _ => return false,
        }
        true
    }

    /// Every key while typing a query.
    pub fn search_key(
        &mut self,
        key: KeyEvent,
        ctrl: bool,
        len: usize,
        score: impl Fn(usize, &[&str]) -> Option<i64>,
    ) {
        match key.code {
            // Both keep the filter: the search is finished, not abandoned.
            // Esc in the list clears it afterwards, one press further on.
            // Spaces alone filter nothing, so they are not kept as one.
            KeyCode::Enter | KeyCode::Esc => {
                if self.query.trim().is_empty() {
                    self.query.clear();
                }
                self.choose_shown();
                self.mode = Mode::List;
            }
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            KeyCode::Char('n') if ctrl => self.step(1),
            KeyCode::Char('p') if ctrl => self.step(-1),
            // The readline pair that goes with ctrl-n/ctrl-p: clear the line,
            // and delete the word behind the cursor.
            KeyCode::Char('u') if ctrl => {
                self.query.clear();
                self.refilter(len, score);
            }
            KeyCode::Char('w') if ctrl => {
                // Trailing whitespace, then the word behind it — a shell's
                // ctrl-w, so `"foo "` becomes `""` in one press.
                let cut = self
                    .query
                    .trim_end()
                    .rfind(char::is_whitespace)
                    .map_or(0, |i| i + 1);
                self.query.truncate(cut);
                self.refilter(len, score);
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter(len, score);
            }
            KeyCode::Char(c) if !ctrl => {
                self.query.push(c);
                self.refilter(len, score);
            }
            _ => {}
        }
    }

    /// Every key on the detail view: scrolling, and the ways back. `true`
    /// when the key went back to the list.
    pub fn detail_key(&mut self, key: KeyEvent, page: usize, max: usize) -> bool {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll = (self.scroll + 1).min(max),
            KeyCode::Char('k') | KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Char(' ') | KeyCode::PageDown => self.scroll = (self.scroll + page).min(max),
            KeyCode::Char('b') | KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(page),
            KeyCode::Char('g') | KeyCode::Home => self.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => self.scroll = max,
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace | KeyCode::Left => {
                self.mode = Mode::List;
                return true;
            }
            _ => {}
        }
        false
    }
}

/// What a list shows when the query matches nothing (D320): the query as it
/// was typed, then the keys that recover, one per line. `all` names what
/// taking the query back shows again (`14 tasks`). The keys differ with the
/// state: while typing, Esc keeps the filter, so it is not offered as the way
/// to clear it. In a narrow window the query is cut, never the words around it.
pub(crate) fn no_match(
    query: &str,
    searching: bool,
    all: &str,
    width: usize,
    key: Style,
    muted: Style,
    unicode: bool,
) -> Vec<Vec<Span<'static>>> {
    const LEAD: &str = "   ";
    let (before, after) = ("Nothing matches \"", "\".");
    let room = width.saturating_sub(cells(LEAD) + cells(before) + cells(after) + 1);
    let said = cut(&render::san(query), room, unicode);
    let show = format!("show all {all}");
    let keys: &[(&str, &str)] = if searching {
        &[
            ("backspace", "edit the search"),
            ("ctrl-w", "remove a word"),
            ("ctrl-u", &show),
        ]
    } else {
        &[("/", "edit the search"), ("esc", &show)]
    };
    let col = keys.iter().map(|(k, _)| k.len()).max().unwrap_or(0) + 3;
    let mut lines = vec![
        vec![
            Span::raw(LEAD),
            Span::styled(before, muted),
            Span::raw(said),
            Span::styled(after, muted),
        ],
        Vec::new(),
    ];
    lines.extend(keys.iter().map(|(k, what)| {
        vec![
            Span::raw(LEAD),
            Span::styled(format!("{k:col$}"), key),
            Span::styled(what.to_string(), muted),
        ]
    }));
    lines
}

#[cfg(test)]
pub(crate) fn draw(
    w: u16,
    h: u16,
    render: impl FnOnce(&crate::theme::Theme, &crate::theme::Caps, &mut ratatui::Frame),
) -> ratatui::buffer::Buffer {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    let th = crate::theme::load("nord", None);
    let caps = crate::theme::Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    term.draw(|f| render(&th, &caps, f)).unwrap();
    term.backend().buffer().clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn enter(kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, kind)
    }

    /// `d` and `u` are Enter going down and up, `x` another key, each after
    /// the wait in milliseconds; the answer is whether the last Enter that
    /// went down was a repeat.
    fn last_repeats(events: &[(char, u64)]) -> bool {
        let mut gate = KeyGate::new(KeyCode::Enter);
        for &(what, ms) in events {
            let key = match what {
                'd' => enter(KeyEventKind::Press),
                'u' => enter(KeyEventKind::Release),
                _ => KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
            };
            gate.hear(&key, Duration::from_millis(ms));
        }
        gate.repeated()
    }

    /// The first Enter applied a search; what a second one is, on the three
    /// kinds of terminal there are.
    #[test]
    fn a_repeated_enter_is_told_from_a_second_press() {
        for (what, events, repeat) in [
            ("the first press", &[('d', 0)][..], false),
            // Releases reported, as Windows Terminal does.
            ("two quick taps", &[('d', 0), ('u', 60), ('d', 80)], false),
            ("held", &[('d', 0), ('d', 500), ('d', 33)], true),
            (
                "held a second before repeating",
                &[('d', 0), ('d', 1000)],
                true,
            ),
            (
                "held, let go, pressed",
                &[('d', 0), ('d', 500), ('d', 33), ('u', 25), ('d', 200)],
                false,
            ),
            (
                "held a second before repeating, once releases are known",
                &[('x', 0), ('u', 60), ('d', 0), ('d', 1000)],
                true,
            ),
            (
                "another key while Enter is down, once releases are known",
                &[('x', 0), ('u', 60), ('d', 0), ('x', 90), ('d', 90)],
                true,
            ),
            (
                "the same, held into a new query",
                &[
                    ('x', 0),
                    ('u', 60),
                    ('d', 0),
                    ('d', 33),
                    ('x', 90),
                    ('d', 90),
                    ('d', 1000),
                ],
                true,
            ),
            (
                "let go in another window, then pressed after a pause",
                &[('x', 0), ('u', 60), ('d', 0), ('d', 1300)],
                false,
            ),
            (
                "let go in another window, then two taps",
                &[
                    ('x', 0),
                    ('u', 60),
                    ('d', 0),
                    ('d', 200),
                    ('u', 60),
                    ('d', 80),
                ],
                false,
            ),
            // A release made up behind every press, as ConPTY does for the
            // keys it reads out of a byte stream.
            (
                "held, with releases made up",
                &[
                    ('d', 0),
                    ('u', 0),
                    ('d', 500),
                    ('u', 0),
                    ('d', 33),
                    ('u', 0),
                ],
                true,
            ),
            (
                "pressed after a pause, with releases made up",
                &[('d', 0), ('u', 0), ('d', 1300), ('u', 0)],
                false,
            ),
            (
                "held, with releases made up after a real one",
                &[
                    ('x', 0),
                    ('u', 60),
                    ('d', 0),
                    ('u', 0),
                    ('d', 500),
                    ('u', 0),
                ],
                true,
            ),
            (
                "let go right behind a repeat, then pressed after a pause",
                &[
                    ('x', 0),
                    ('u', 60),
                    ('d', 0),
                    ('d', 500),
                    ('u', 4),
                    ('d', 650),
                ],
                false,
            ),
            // No releases at all, as most terminals off Windows.
            (
                "held, no releases",
                &[('d', 0), ('d', 660), ('d', 40)],
                true,
            ),
            ("pressed after a pause", &[('d', 0), ('d', 1300)], false),
            (
                "held, then pressed after a pause",
                &[('d', 0), ('d', 660), ('d', 40), ('d', 700)],
                false,
            ),
            ("queued behind a slow frame", &[('d', 0), ('d', 0)], true),
            (
                "another key in between",
                &[('d', 0), ('x', 90), ('d', 90)],
                false,
            ),
        ] {
            assert_eq!(last_repeats(events), repeat, "{what}");
        }
    }

    /// An index names a row only until the rows are replaced. A reload that
    /// says where the remembered item went returns to that item, and one that
    /// does not say, or that lost it, returns to nothing.
    #[test]
    fn the_remembered_item_is_found_by_its_id_after_a_reload() {
        let start = ["ferry", "tide", "ramp"];
        let score = |rows: Vec<&'static str>| {
            move |i: usize, terms: &[&str]| terms.iter().all(|t| rows[i].contains(t)).then_some(0)
        };
        let gone_from_the_query = || {
            let mut ls = ListState::new(3);
            ls.step(2);
            ls.query = "ferry".into();
            ls.refilter(3, score(start.to_vec()));
            assert_eq!(ls.selected(), Some(0));
            ls
        };
        // `ramp` was at 2: now at 0, the same number of rows, others moved.
        for (rows, told, on) in [
            (vec!["ramp", "ferry", "tide"], true, "ramp"),
            (vec!["ramp", "new", "ferry", "tide"], true, "ramp"),
            (vec!["ramp", "new", "ferry", "tide"], false, "ferry"),
            (vec!["new", "ferry", "tide"], true, "ferry"),
        ] {
            let mut ls = gone_from_the_query();
            if told {
                ls.rows_replaced(rows.len(), |i| rows.iter().position(|r| *r == start[i]));
            }
            ls.matches = vec![rows.iter().position(|r| *r == "ferry").unwrap()];
            ls.query.clear();
            ls.refilter(rows.len(), score(rows.clone()));
            assert_eq!(rows[ls.selected().unwrap()], on, "{rows:?} told: {told}");
        }
    }
}
