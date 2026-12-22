//! That a screen's key table and its handler agree.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The presses a key table names: each ` / `-separated token of
/// [`crate::tui::Key::keys`] as the event a reader types. A token this cannot
/// read fails the test loudly rather than being skipped, so a table can
/// never advertise a key no test presses.
pub(crate) fn presses(table: &[crate::tui::Key]) -> Vec<(String, KeyEvent)> {
    let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    let mut out = Vec::new();
    for k in table {
        for tok in k.keys.split(" / ").map(str::trim) {
            let ev = match tok {
                "1-7" => {
                    out.extend(('1'..='7').map(|c| (c.to_string(), plain(KeyCode::Char(c)))));
                    continue;
                }
                "enter" => plain(KeyCode::Enter),
                "esc" => plain(KeyCode::Esc),
                "tab" => plain(KeyCode::Tab),
                "S-tab" => plain(KeyCode::BackTab),
                "space" => plain(KeyCode::Char(' ')),
                "up" => plain(KeyCode::Up),
                "down" => plain(KeyCode::Down),
                "pgdn" => plain(KeyCode::PageDown),
                "pgup" => plain(KeyCode::PageUp),
                "left" => plain(KeyCode::Left),
                "right" => plain(KeyCode::Right),
                "home" => plain(KeyCode::Home),
                "end" => plain(KeyCode::End),
                "del" => plain(KeyCode::Delete),
                "backspace" => plain(KeyCode::Backspace),
                t if t.starts_with("ctrl-") && t.chars().count() == 6 => {
                    ctrl(t.chars().last().unwrap())
                }
                t if t.chars().count() == 1 => plain(KeyCode::Char(t.chars().next().unwrap())),
                t => panic!("the key table names {t:?}, which this test cannot press"),
            };
            out.push((tok.to_string(), ev));
        }
    }
    out
}

/// What a state answers besides the keys its table names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Input {
    /// Nothing: every other key must do nothing.
    Keys,
    /// Typed text: a printable key may type, but a special key or a
    /// ctrl-letter the table leaves out must still do nothing.
    Text,
    /// Every key: a question that any key answers.
    Any,
}

/// Every key `table` names does something. Returns their presses.
fn assert_named_keys_act(
    state: &str,
    table: &[crate::tui::Key],
    moved: &dyn Fn(KeyEvent) -> bool,
) -> Vec<KeyEvent> {
    let named = presses(table);
    assert!(!named.is_empty(), "{state}: the table names no key");
    for (tok, ev) in &named {
        assert!(
            moved(*ev),
            "{state}: the table names `{tok}`, which does nothing"
        );
    }
    named.into_iter().map(|(_, ev)| ev).collect()
}

/// A key table and its screen's handler agree (D62, D302): every key the
/// table names does something, and every key it leaves out does nothing:
/// every printable key (unless the state types text), every ctrl-letter,
/// and enter, esc, tab, S-tab, backspace, delete, the arrows, home, end and
/// the page keys. A state that any key answers (`Input::Any`) is checked
/// one way only. `moved` presses one key on a freshly prepared screen and
/// says whether anything a reader could notice changed: an action, the
/// state, the status line, the help. The strip that names the keys is whole
/// at every width.
pub(crate) fn assert_table_agrees(
    state: &str,
    table: &[crate::tui::Key],
    input: Input,
    moved: &dyn Fn(KeyEvent) -> bool,
) {
    let named = assert_named_keys_act(state, table, moved);
    super::assert_strip_is_whole(state, table);
    if input == Input::Any {
        return;
    }
    let plain = (' '..='~').map(KeyCode::Char).chain([
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
    ]);
    // Typed text is the one thing a search or a form may answer unnamed.
    let typed = |code: &KeyCode| input == Input::Text && matches!(code, KeyCode::Char(_));
    let others = plain
        .filter(|code| !typed(code))
        .map(|code| KeyEvent::new(code, KeyModifiers::NONE))
        .chain(('a'..='z').map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
    // A handler that ignores ctrl on a letter gives ctrl-x the meaning of
    // x. When the table names x, that meaning is already in the help.
    // Not ctrl-c: that leaves every screen, whatever `c` does there.
    let plain_named = |ev: &KeyEvent| {
        ev.modifiers.contains(KeyModifiers::CONTROL)
            && ev.code != KeyCode::Char('c')
            && named.contains(&KeyEvent::new(ev.code, KeyModifiers::NONE))
    };
    let unnamed: Vec<String> = others
        .filter(|ev| !named.contains(ev) && !plain_named(ev) && moved(*ev))
        .map(|ev| {
            let ctrl = if ev.modifiers.contains(KeyModifiers::CONTROL) {
                "ctrl-"
            } else {
                ""
            };
            format!("{ctrl}{:?}", ev.code)
        })
        .collect();
    assert!(
        unnamed.is_empty(),
        "{state}: these keys do something, but the table never names them: {unnamed:?}"
    );
}
