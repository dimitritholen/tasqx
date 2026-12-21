//! The settings screen's state machine, and what the tests of its parts share.

use super::*;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;
use tasqx_core::remote;

use crate::theme::{self, Caps, ColorDepth};

pub(super) fn caps() -> Caps {
    Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

/// Rows built the way the real command builds them: straight out of the
/// registry, with the theme candidates supplied from outside.
pub(super) fn app() -> App {
    let rows = config::SETTINGS
        .iter()
        .map(|s| Row {
            setting: s,
            // Every row starts at its DEFAULT, which is what `resolve`
            // returns for a store with no config file — the state this
            // screen is most often opened in. Naming two settings and
            // leaving the rest empty made the fixture disagree with the
            // real screen for every setting added afterwards, and left a
            // Bool row showing `""`, which the screen cannot toggle.
            value: s.default.to_string(),
            source: match s.home {
                Home::Store => "store".to_string(),
                Home::Toml => "default".to_string(),
            },
            choices: match s.choices {
                Choices::Themes => theme::BUILTINS.iter().map(|t| t.to_string()).collect(),
                Choices::Free | Choices::ManyOf(_) => Vec::new(),
                Choices::OneOf(values) => values.iter().map(|v| (*v).to_string()).collect(),
            },
        })
        .collect();
    App::new(rows, SyncInfo::default())
}

pub(super) fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// `d`, answered with the sync state the screen already shows.
pub(super) fn ask(app: &mut App) {
    assert_eq!(app.on_key(press(KeyCode::Char('d'))), Some(Action::SyncAsk));
    app.ask_disconnect(app.sync.clone());
}

pub(super) fn draw(app: &App) -> Buffer {
    let name = app.preview_theme().unwrap_or("nord");
    // `None` for the themes dir: the built-ins need no files, and reading
    // the user's real theme directory would make this test depend on the
    // machine it runs on.
    let th = theme::load(name, None);
    // Tall enough for the whole registry, the selected row's own help and
    // the chrome. A fixed 16 made this helper fail the day a tenth setting was
    // added — which says nothing about the screen, and hides what the tests
    // using it actually assert. Every test using this helper is therefore
    // asserting about an UNSCROLLED screen; the two that pin the window
    // itself call `draw_at` with a deliberately short terminal instead.
    let rows = config::SETTINGS.len() as u16 + 12;
    let mut term = Terminal::new(TestBackend::new(70, rows)).unwrap();
    term.draw(|f| render(app, &th, &caps(), f)).unwrap();
    term.backend().buffer().clone()
}

/// The same screen on a terminal of a stated size — the sizes `draw` was
/// built to avoid.
pub(super) fn draw_at(app: &App, w: u16, h: u16) -> Buffer {
    let th = theme::load(app.preview_theme().unwrap_or("nord"), None);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(app, &th, &caps(), f)).unwrap();
    term.backend().buffer().clone()
}

pub(super) fn line_at(buf: &Buffer, y: u16) -> String {
    (0..buf.area().width)
        .map(|x| buf[(x, y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub(super) fn all_text(buf: &Buffer) -> String {
    (0..buf.area().height)
        .map(|y| line_at(buf, y))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn row_of(buf: &Buffer, needle: &str) -> u16 {
    (0..buf.area().height)
        .find(|y| line_at(buf, *y).contains(needle))
        .unwrap_or_else(|| panic!("no line contains {needle:?} in:\n{}", all_text(buf)))
}

pub(super) fn field(key: &str, secret: bool) -> remote::Field {
    remote::Field {
        key: key.to_string(),
        label: key.to_uppercase(),
        secret,
        help: format!("enter {key}"),
        help_url: None,
    }
}

/// One screen in each mode, prepared so every key has somewhere to go:
/// off both ends of the list, a picker one value in, a connector list one
/// name in, a form, and the disconnect question.
pub(super) fn in_mode(mode: &str) -> App {
    let mut a = app();
    a.sync = SyncInfo {
        connector: Some("dir".into()),
        ..SyncInfo::default()
    };
    match mode {
        "browse" => {
            a.on_key(press(KeyCode::Char('j')));
            a.on_key(press(KeyCode::Char('j')));
            a.on_key(press(KeyCode::Char('k')));
        }
        "pick" => {
            a.selected = a.theme_row.unwrap();
            a.on_key(press(KeyCode::Enter));
            a.mode = Mode::Pick { cursor: 1 };
        }
        "sync pick" => {
            a.on_key(press(KeyCode::Char('c')));
            a.sync_names_found(vec!["dir".into(), "r2".into(), "x".into()]);
            a.on_key(press(KeyCode::Char('j')));
        }
        "form" => {
            a.on_key(press(KeyCode::Char('c')));
            a.sync_names_found(vec!["dir".into()]);
            a.sync_form_ready("dir".into(), vec![field("path", false)]);
            a.on_key(press(KeyCode::Tab));
            a.on_key(press(KeyCode::Char('x')));
        }
        "form end" => {
            a = in_mode("form");
            a.on_key(press(KeyCode::Tab));
            a.on_key(press(KeyCode::Char('x')));
        }
        "confirm" => {
            ask(&mut a);
            draw(&a);
        }
        // The same question where it does not fit, with its first lines
        // read and one below the first at the top.
        "confirm unread" => {
            ask(&mut a);
            draw_at(&a, 40, 12);
            a.on_key(press(KeyCode::Char('j')));
            draw_at(&a, 40, 12);
        }
        m => panic!("no mode {m}"),
    }
    a
}

pub(super) const SIZES: [(u16, u16); 4] = [(56, 16), (60, 20), (80, 24), (120, 36)];

pub(super) fn one_line(buf: &Buffer) -> String {
    all_text(buf)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn markers(buf: &Buffer) -> usize {
    all_text(buf).matches('▸').count()
}

pub(super) fn chord(c: char, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), mods)
}

pub(super) fn connected(name: &str) -> SyncInfo {
    SyncInfo {
        connector: Some(name.into()),
        encrypted: true,
        key_file: true,
        ..SyncInfo::default()
    }
}

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let a = app();
    let text = all_text(&draw_at(&a, 60, 11));
    assert!(
        text.contains("window too small") && text.contains("60x11 · needs 40x12"),
        "{text}"
    );
    assert!(!all_text(&draw_at(&a, 60, 12)).contains("too small"));
}

/// Up/Down must clamp, not wrap and not underflow. `selected - 1` at the top
/// row is an integer underflow on a usize, which panics in debug and indexes
/// out of bounds in release — inside a raw-mode alt screen, where the panic
/// message is the last thing the user can read.
#[test]
fn the_selection_clamps_at_both_ends() {
    let mut a = app();
    assert_eq!(a.selected, 0);
    assert!(a.on_key(press(KeyCode::Up)).is_none());
    assert_eq!(a.selected, 0, "up at the top row must stay put");
    for _ in 0..a.rows.len() + 4 {
        a.on_key(press(KeyCode::Down));
    }
    assert_eq!(
        a.selected,
        a.rows.len() - 1,
        "down past the end must stay on the last row"
    );
}

/// Windows crossterm emits Press AND Release for every keystroke. Without
/// the kind filter each press is applied twice: Down skips a row and Enter
/// opens the picker and instantly commits whatever it landed on. Nothing
/// about that is visible on Linux CI, which is exactly why it is pinned.
#[test]
fn a_key_release_is_not_a_second_key_press() {
    let mut a = app();
    let mut release = press(KeyCode::Down);
    release.kind = KeyEventKind::Release;
    assert!(a.on_key(release).is_none());
    assert_eq!(a.selected, 0, "a Release event moved the selection");

    a.on_key(press(KeyCode::Down));
    assert_eq!(a.selected, 1, "the Press that follows still counts");
}

/// A Bool toggles in place and asks the caller to persist it. The value the
/// screen shows and the value handed to `write_value` must be the same one —
/// showing `true` while saving `false` is the worst failure this screen has.
#[test]
fn enter_on_a_bool_toggles_and_asks_for_exactly_that_value_to_be_saved() {
    let mut a = app();
    a.selected = a
        .rows
        .iter()
        .position(|r| r.setting.kind == Kind::Bool)
        .unwrap();
    // Read the starting value off the row rather than assuming which Bool
    // sorts first or what its default is. The property under test is that
    // the shown value and the saved value agree; pinning a literal here made
    // this test fail the day a Bool was added above it, which taught nobody
    // anything about the screen.
    let before = a.rows[a.selected].value.clone();
    assert!(
        before == "true" || before == "false",
        "a Bool row must start at a real boolean, got {before:?}"
    );
    let expected = if before == "true" { "false" } else { "true" };

    let key = a.rows[a.selected].setting.key;

    let act = a
        .on_key(press(KeyCode::Enter))
        .expect("enter must produce a save");
    assert_eq!(
        act,
        Action::Save {
            key,
            value: expected.into()
        }
    );
    assert_eq!(
        a.rows[a.selected].value, before,
        "the row shows what is in force until the write is in"
    );
    a.refresh(key, expected.into(), "config.toml".into());
    assert_eq!(
        a.rows[a.selected].value, expected,
        "the screen must show what it saved"
    );

    let act = a
        .on_key(press(KeyCode::Enter))
        .expect("a second enter toggles back");
    assert_eq!(
        act,
        Action::Save {
            key,
            value: before.clone()
        }
    );
}

/// The store-homed row is visible but not editable, and pressing Enter must
/// say where to go instead. It reuses the registry's wording, so a user who
/// tried `config set default_project` and then tried the screen gets one
/// answer rather than two. Nothing is saved.
#[test]
fn enter_on_the_store_homed_row_explains_instead_of_writing() {
    let mut a = app();
    a.selected = a
        .rows
        .iter()
        .position(|r| r.setting.home == Home::Store)
        .unwrap();

    let act = a.on_key(press(KeyCode::Enter));
    assert!(
        act.is_none(),
        "a store-homed setting must never produce a Save: {act:?}"
    );
    let s = config::find("default_project").unwrap();
    assert_eq!(a.status, config::store_home_message(s));
    assert!(a.status.contains("tasqx use"), "{}", a.status);
}

/// #228.8: a save's status message used to sit in the description row
/// for the rest of the session — move to a different setting and the OLD
/// status ("saved tokens.enabled = false") stayed put next to the NEW
/// key, which is actively misleading, not just stale. It must clear the
/// moment the cursor moves.
#[test]
fn moving_the_cursor_after_a_save_clears_the_stale_status() {
    let mut a = app();
    let bool_row = a
        .rows
        .iter()
        .position(|r| r.setting.kind == Kind::Bool)
        .expect("at least one bool setting");
    a.selected = bool_row;
    let key = a.row().setting.key;
    let Some(Action::Save { value, .. }) = a.on_key(press(KeyCode::Enter)) else {
        panic!("a bool row's Enter must produce a Save");
    };
    // The screen's own driving loop calls this once the caller's write
    // to `config.toml` has actually happened; simulated here the same way.
    a.refresh(key, value.clone(), "config.toml".to_string());
    assert!(
        !a.status.is_empty(),
        "the toggle must leave a status to begin with"
    );

    a.on_key(press(KeyCode::Down));
    assert!(
        a.status.is_empty(),
        "the stale save status must not survive a cursor move: {}",
        a.status
    );

    // And the same for the other direction.
    a.selected = bool_row;
    a.on_key(press(KeyCode::Enter));
    a.refresh(key, value, "config.toml".to_string());
    assert!(!a.status.is_empty());
    a.on_key(press(KeyCode::Up));
    assert!(
        a.status.is_empty(),
        "Up must clear it too, not only Down: {}",
        a.status
    );
}

/// The picker opens on the value already in force, moves within its bounds,
/// and commits the candidate under the cursor. Opening at index 0 instead
/// would show a user on `mono` a cursor sitting on `nord`, one Enter away
/// from silently changing their theme.
#[test]
fn the_picker_opens_on_the_current_value_and_commits_the_one_under_the_cursor() {
    let mut a = app();
    a.rows[0].value = "dracula".to_string();
    let expected = theme::BUILTINS
        .iter()
        .position(|t| *t == "dracula")
        .unwrap();

    assert!(
        a.on_key(press(KeyCode::Enter)).is_none(),
        "opening a picker saves nothing"
    );
    assert_eq!(a.mode, Mode::Pick { cursor: expected });

    a.on_key(press(KeyCode::Down));
    let at = match a.mode {
        Mode::Pick { cursor } => cursor,
        m => panic!("left the picker: {m:?}"),
    };
    let act = a.on_key(press(KeyCode::Enter)).expect("enter commits");
    assert_eq!(
        act,
        Action::Save {
            key: "theme.name",
            value: theme::BUILTINS[at].to_string()
        }
    );
    assert_eq!(a.mode, Mode::Browse, "committing closes the picker");
}

/// THE point of this screen. While the picker moves, `preview_theme` must
/// report the candidate under the cursor rather than the saved value — that
/// is what lets the caller reload the theme and repaint before anything is
/// written. Cancelling must put the preview back, or a user who escaped out
/// is left looking at a theme they rejected.
#[test]
fn moving_the_picker_previews_the_candidate_without_saving_it() {
    let mut a = app();
    assert_eq!(a.preview_theme(), Some(theme::DEFAULT_THEME));

    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    assert_eq!(
        a.preview_theme(),
        Some(theme::BUILTINS[1]),
        "preview must follow the cursor"
    );
    assert_eq!(
        a.rows[0].value,
        theme::DEFAULT_THEME,
        "previewing must not change the stored value"
    );

    assert!(
        a.on_key(press(KeyCode::Esc)).is_none(),
        "esc in a picker must not quit the app"
    );
    assert_eq!(a.mode, Mode::Browse);
    assert_eq!(
        a.preview_theme(),
        Some(theme::DEFAULT_THEME),
        "cancelling must restore the preview"
    );
}

/// Esc/q quit from Browse but only close the picker from Pick. A `q` that
/// quit mid-pick would drop the user back to their shell with no idea
/// whether the theme they were looking at had been written.
#[test]
fn quit_keys_mean_different_things_inside_and_outside_the_picker() {
    for code in [KeyCode::Esc, KeyCode::Char('q')] {
        let mut a = app();
        assert_eq!(
            a.on_key(press(code)),
            Some(Action::Quit),
            "{code:?} must quit from browse"
        );

        let mut b = app();
        b.on_key(press(KeyCode::Enter));
        assert!(
            b.on_key(press(code)).is_none(),
            "{code:?} must not quit from a picker"
        );
        assert_eq!(b.mode, Mode::Browse);
    }
}

/// Ctrl-C has to work from inside the picker too. A modal state that traps
/// the conventional interrupt is how a TUI ends up being killed from another
/// window — with the terminal still in raw mode.
#[test]
fn ctrl_c_quits_from_every_mode() {
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let mut a = app();
    assert_eq!(a.on_key(ctrl_c), Some(Action::Quit));

    let mut b = app();
    b.on_key(press(KeyCode::Enter));
    assert_eq!(b.mode, Mode::Pick { cursor: 0 });
    assert_eq!(
        b.on_key(ctrl_c),
        Some(Action::Quit),
        "ctrl-c must escape the picker too"
    );
    for mode in ["sync pick", "form", "confirm"] {
        assert_eq!(in_mode(mode).on_key(ctrl_c), Some(Action::Quit), "{mode}");
    }
}

/// A write that lands in `config.toml` while `$TASQX_THEME` still outranks
/// it changes nothing the user will see on their next command. Reporting a
/// bare "saved" there is a lie the screen is uniquely placed to catch,
/// because it is the only surface that re-resolves right after writing.
#[test]
fn a_save_shadowed_by_a_higher_layer_is_reported_as_shadowed() {
    let mut a = app();
    a.refresh("theme.name", "mono".into(), "config.toml".into());
    assert_eq!(a.status, "saved theme.name = mono");
    assert_eq!(a.rows[0].value, "mono");

    a.refresh("theme.name", "gruvbox".into(), "$TASQX_THEME".into());
    assert!(
        a.status.contains("still wins"),
        "shadowing not reported: {}",
        a.status
    );
    assert!(a.status.contains("$TASQX_THEME"), "{}", a.status);
}

/// A failed write must be visible, and the row must go on showing what is
/// in force: it was flipped before the write, so a refused one left a value
/// on screen that was not on disk (D323).
#[test]
fn a_failed_write_is_shown_rather_than_swallowed() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter)).expect("a save");
    a.report_error("config.toml is not valid TOML".into());
    assert!(a.status.starts_with("not saved:"), "{}", a.status);
    assert!(a.status.contains("not valid TOML"), "{}", a.status);
    assert_eq!(a.rows[0].value, theme::DEFAULT_THEME);
    assert_eq!(a.preview_theme(), Some(theme::DEFAULT_THEME));
}

/// The value Enter wrote is the one named, not the one that still wins.
#[test]
fn a_shadowed_save_names_what_was_written_and_what_wins() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    a.refresh("theme.name", "mono".into(), "$TASQX_THEME".into());
    assert_eq!(
        a.status,
        "saved slate-light to config.toml, but $TASQX_THEME still wins: theme.name = mono"
    );
}

/// No Unicode, no `…`, `·` or `▏` either, in any mode.
#[test]
fn every_mode_is_ascii_on_an_ascii_terminal() {
    let ascii = Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    };
    for mode in ["browse", "pick", "sync pick", "form", "form end", "confirm"] {
        let mut a = in_mode(mode);
        if mode == "browse" {
            a.warn(config::store_home_message(
                config::find("default_project").unwrap(),
            ));
        }
        for (w, h) in [(40, 12), (56, 16), (80, 24)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| render(&a, &theme::load("slate", None), &ascii, f))
                .unwrap();
            let text = all_text(term.backend().buffer());
            assert!(text.is_ascii(), "{mode} {w}x{h}:\n{text}");
        }
    }
}

/// Ctrl+Y is not `y`: neither with Ctrl nor with Alt does a key of the
/// question, the list or a picker do what its letter does.
#[test]
fn a_key_with_ctrl_or_alt_is_not_its_letter() {
    let both = KeyModifiers::CONTROL | KeyModifiers::ALT;
    for mods in [KeyModifiers::CONTROL, KeyModifiers::ALT, both] {
        for c in ['y', 'Y'] {
            let mut a = in_mode("confirm");
            assert_eq!(a.on_key(chord(c, mods)), None, "{mods:?}+{c}");
            assert_eq!(a.mode, Mode::Browse);
        }
        for c in ['s', 'd', 'j', 'q'] {
            let mut a = in_mode("browse");
            let at = a.selected;
            assert_eq!(a.on_key(chord(c, mods)), None, "{mods:?}+{c}");
            assert_eq!((a.selected, &a.mode), (at, &Mode::Browse), "{mods:?}+{c}");
        }
        for mode in ["browse", "pick", "sync pick", "form end"] {
            let mut a = in_mode(mode);
            let before = a.mode.clone();
            assert_eq!(a.on_key(KeyEvent::new(KeyCode::Enter, mods)), None);
            assert_eq!(a.mode, before, "{mode}: {mods:?}+enter");
        }
    }
    let mut a = in_mode("confirm");
    assert_eq!(
        a.on_key(chord('Y', KeyModifiers::SHIFT)),
        Some(Action::SyncDisconnect)
    );
}
