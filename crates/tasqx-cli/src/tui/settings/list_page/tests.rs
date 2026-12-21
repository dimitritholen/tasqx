//! What the list of settings and its open values look like.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::Terminal;

use super::super::screen::ROOMY;
use super::super::tests::{
    all_text, app, caps, draw, draw_at, line_at, markers, one_line, press, row_of, SIZES,
};
use super::super::{render, Action};
use super::*;
use crate::config::{self, Choices};
use crate::theme::{self, Caps, ColorDepth};
use crate::tui::rt_style;

/// `otlp.port` and `daemon.idle_timeout` are `Toml`-homed with an empty
/// candidate list — no bool to toggle, no picker to open — so pressing
/// Enter on either only reports "no inline editor for … — use `tasqx
/// config set`" AFTER the keystroke. Before that, they were drawn exactly
/// like an editable numeric row, so the only way to learn which quarter of
/// the registry declines Enter was to press it on every row.
///
/// The store-homed row already gets this treatment (previous test); a row
/// with no closed choice set and nothing to toggle must get it too.
#[test]
fn a_row_with_no_inline_editor_is_dimmed_before_enter_is_pressed() {
    let a = app();
    let i = a
        .rows
        .iter()
        .position(|r| r.setting.key == "otlp.port")
        .expect("otlp.port is in the registry");
    assert!(
        a.rows[i].choices.is_empty() && a.rows[i].setting.kind != Kind::Bool,
        "otlp.port must be the no-picker, no-toggle case this test means to cover"
    );

    let th = theme::load(a.preview_theme().unwrap(), None);
    let buf = draw(&a);
    let y = row_of(&buf, "otlp.port");
    let line = line_at(&buf, y);
    let value_x = line
        .find(a.rows[i].value.as_str())
        .unwrap_or_else(|| panic!("value not on its own row: {line:?}")) as u16;

    let muted_fg = rt_style(th.role("muted"), &caps()).fg.unwrap();
    assert_eq!(
        buf[(value_x, y)].fg,
        muted_fg,
        "a setting with no inline editor must be dimmed before Enter is ever pressed: {line:?}"
    );
}

/// Every registered setting must appear. The screen is driven by
/// `config::SETTINGS`, so a fourth setting shows up here for free — but a
/// layout that clipped it, or a filter that skipped the store-homed row,
/// would make the screen quietly disagree with `config list` about what
/// tasqx can be configured to do.
#[test]
fn every_registered_setting_is_drawn_with_its_value_and_source() {
    let buf = draw(&app());
    let text = all_text(&buf);
    for s in config::SETTINGS {
        assert!(
            text.contains(s.key),
            "{} missing from the screen:\n{text}",
            s.key
        );
    }
    assert!(text.contains("nord"), "{text}");
    assert!(text.contains("false"), "{text}");
    assert!(
        text.contains("(unset)"),
        "an empty value must read as unset:\n{text}"
    );
    assert!(
        text.contains("store"),
        "the store-homed row must name its home:\n{text}"
    );
    assert!(
        text.contains("q quit"),
        "the key hints must be on screen:\n{text}"
    );
}

/// Every key is separated from its value by whitespace.
///
/// The key column was a literal `{:<18}`, which is a MINIMUM width with no
/// separator after it, so an 18-character key butted straight against its
/// value: `detail.time_formatboth` and `daemon.idle_timeout0` were both on
/// screen at every terminal size. The test the screen already had passed
/// throughout, because `contains(s.key)` is satisfied by a key with the
/// value glued to it — the value is what got lost, not the key.
#[test]
fn every_key_is_separated_from_its_value() {
    let buf = draw(&app());
    for s in config::SETTINGS {
        let line = line_at(&buf, row_of(&buf, s.key));
        let after = line
            .split_once(s.key)
            .expect("row_of found the key on this line")
            .1;
        assert!(
            after.starts_with(' '),
            "{} runs straight into its value:\n{line}",
            s.key
        );
    }
}

/// And the column is derived from the registry rather than assumed.
///
/// A wider fixed number would fix today's two keys and break again on the
/// next long one, with nothing to warn anybody: the fixed 18 was wide
/// enough for every key that existed when it was written, too. The row here
/// carries a key longer than anything in the registry, so it can only pass
/// if the width is measured.
#[test]
fn the_key_column_is_measured_not_assumed() {
    static LONG: Setting = Setting {
        key: "a.deliberately.very.long.setting.key",
        home: Home::Toml,
        kind: Kind::Bool,
        default: "false",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "Only ever drawn by this test.",
    };
    let mut a = app();
    a.rows.push(Row {
        setting: &LONG,
        value: "false".to_string(),
        source: "default".to_string(),
        choices: Vec::new(),
    });

    let buf = draw_at(&a, 100, config::SETTINGS.len() as u16 + 13);
    for key in config::SETTINGS
        .iter()
        .map(|s| s.key)
        .chain(std::iter::once(LONG.key))
    {
        let line = line_at(&buf, row_of(&buf, key));
        let after = line.split_once(key).expect("found on this line").1;
        assert!(
            after.starts_with(' '),
            "{key} runs into its value once a longer key exists:\n{line}"
        );
    }
}

/// Columns are measured in CELLS, not in `char`s.
///
/// `format!("{v:<22}")` counts chars, so a value of six CJK characters —
/// twelve cells — was padded as though it were six, and every column to its
/// right on that row alone sat six cells further across than on its
/// neighbours. `render::pad` exists precisely to end this, and its own doc
/// names the macro as the bug; this screen was still using it.
#[test]
fn a_double_width_value_does_not_shift_the_columns_after_it() {
    static WIDE: Setting = Setting {
        key: "wide.value",
        home: Home::Toml,
        kind: Kind::Bool,
        default: "false",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "Only ever drawn by this test.",
    };
    let mut a = app();
    a.rows.push(Row {
        setting: &WIDE,
        // Six characters, twelve cells.
        value: "日本語テスト".to_string(),
        source: "default".to_string(),
        choices: Vec::new(),
    });

    let buf = draw_at(&a, 100, config::SETTINGS.len() as u16 + 13);
    // The source column is last, so its start is where every earlier column
    // has finished. `rfind`, because a VALUE may also read "default".
    let source_x = |key: &str| {
        let line = line_at(&buf, row_of(&buf, key));
        // `line_at` returns ONE char per screen CELL — a double-width glyph
        // is its own char plus the continuation cell's space — so the column
        // is a char count here. `render::width` would count that glyph as
        // two and report a shift the screen does not have, which is how
        // this assertion first failed against a render that was correct.
        line.rfind("default")
            .map(|b| line[..b].chars().count())
            .unwrap_or_else(|| panic!("no source column on the {key} row:\n{line}"))
    };
    let plain = source_x("theme.name");
    assert_eq!(
        source_x(WIDE.key),
        plain,
        "a double-width value moved the source column:\n{}",
        all_text(&buf)
    );
}

/// The selection marker is the only thing telling the user which row Enter
/// will act on. A marker that did not move — or moved on the wrong row —
/// makes every subsequent keystroke a guess.
#[test]
fn the_selection_marker_sits_on_the_selected_row() {
    let mut a = app();
    // The first two rows by name, not by guess: naming a specific setting
    // as "the second row" made this test fail the day one was added above
    // it, which says nothing about the marker.
    let first = a.rows[0].setting.key;
    let second = a.rows[1].setting.key;

    let before = draw(&a);
    assert!(line_at(&before, row_of(&before, first)).starts_with(" ▸"));
    assert!(!line_at(&before, row_of(&before, second)).starts_with(" ▸"));

    a.on_key(press(KeyCode::Down));
    let after = draw(&a);
    assert!(line_at(&after, row_of(&after, second)).starts_with(" ▸"));
    assert!(!line_at(&after, row_of(&after, first)).starts_with(" ▸"));
}

/// Every row is reachable on a terminal too short to hold the registry.
///
/// This screen pushed all its rows into one `Paragraph` starting at index 0
/// while [`App::step`] clamped the selection to the number of SETTINGS, not
/// to what fits. Past the last visible row nothing on screen was marked at
/// all, and Enter then edited a setting the user had never seen — the same
/// failure `pick` shipped once and D55 fixed there with `first_visible`.
///
/// Driven through the REAL render at every selection, because the pure
/// window function can be right while `render` ignores it. That is exactly
/// the shape the bug took in both screens.
#[test]
fn a_registry_taller_than_the_terminal_scrolls_the_marker_into_view() {
    // 6 rows of chrome (2 header, 4 footer) leave 6 body rows here, so half
    // the registry is below the fold at this size.
    let (w, h) = (70, 12);
    for n in 0..config::SETTINGS.len() {
        let mut a = app();
        for _ in 0..n {
            a.on_key(press(KeyCode::Down));
        }
        let key = a.rows[a.selected].setting.key;
        let text = all_text(&draw_at(&a, w, h));
        assert!(
            text.lines().any(|l| l.starts_with(" ▸") && l.contains(key)),
            "after {n} Down the marker on {key} was not drawn at {w}x{h}:\n{text}"
        );
    }
}

/// And the candidate under the picker's own cursor, which is a second list
/// nested inside the first.
///
/// The rows are not uniform height: an open picker inserts a line per
/// candidate under one row, so a window computed over row INDICES would put
/// the marker back off screen the moment the picker opened. The window is
/// therefore computed over drawn LINES, and this is what says so.
#[test]
fn an_open_picker_keeps_its_own_cursor_on_screen_too() {
    let (w, h) = (70, 12);
    let mut a = app();
    // The LAST row that has candidates, found rather than named: a picker
    // opening at the top of the registry fits on any terminal and proves
    // nothing. This one opens below the fold and then extends further down.
    let deep = a
        .rows
        .iter()
        .rposition(|r| !r.choices.is_empty())
        .expect("the registry has at least one row with candidates");
    for _ in 0..deep {
        a.on_key(press(KeyCode::Down));
    }
    a.on_key(press(KeyCode::Enter));
    assert!(
        matches!(a.mode, Mode::Pick { .. }),
        "the picker must be open for this test to mean anything"
    );

    let names: Vec<String> = a.rows[deep].choices.clone();
    // The picker opens on the CURRENT value, not on index 0 — walk to the
    // top first so the loop below starts where it thinks it does.
    for _ in 0..names.len() {
        a.on_key(press(KeyCode::Up));
    }
    for (n, name) in names.iter().enumerate() {
        if n > 0 {
            a.on_key(press(KeyCode::Down));
        }
        // The indented CANDIDATE line, not any marked line containing the
        // name: the setting row above shows its current value in the same
        // column vocabulary, so `▸ detail.time_format  both` satisfies a
        // looser needle while the candidate `both` is off screen — which
        // is exactly how this assertion first passed against a broken
        // window.
        let want = format!("     ▸ {name}");
        let text = all_text(&draw_at(&a, w, h));
        assert!(
            text.lines().any(|l| l.starts_with(&want)),
            "candidate {n} ({name}) is not on screen at {w}x{h}:\n{text}"
        );
    }
}

/// The picker has to render its candidates, and render them under the row
/// they belong to. A picker drawn elsewhere on screen separates the value
/// being previewed from the list it came from.
#[test]
fn the_open_picker_lists_the_candidates_under_its_own_row() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let buf = draw(&a);
    let text = all_text(&buf);

    let owner = row_of(&buf, "theme.name");
    for name in theme::BUILTINS {
        assert!(text.contains(name), "candidate {name} missing:\n{text}");
        assert!(
            row_of(&buf, name) > owner || name == theme::DEFAULT_THEME,
            "{name} drawn above its row"
        );
    }
    assert!(
        text.contains("esc cancel"),
        "the picker must offer its own hints:\n{text}"
    );
}

/// The live preview, asserted on real cells rather than on `preview_theme`
/// alone: repainting with the previewed theme must actually change the
/// colours on screen. A render path that ignored the passed-in theme — or a
/// caller that reloaded it only after saving — would leave `preview_theme`
/// correct and the feature entirely absent.
#[test]
fn moving_the_picker_repaints_the_screen_in_the_previewed_theme() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter)); // picker opens on the default
    let on_first = draw(&a);
    a.on_key(press(KeyCode::Down)); // -> the next built-in
    let on_next = draw(&a);
    let (first, next) = (theme::BUILTINS[0], theme::BUILTINS[1]);
    assert_eq!(first, theme::DEFAULT_THEME);
    assert_eq!(a.preview_theme(), Some(next));
    // The title carries the `header` role, which differs between the two.
    let y = row_of(&on_first, "tasqx settings");
    let first_fg = on_first[(1, y)].fg;
    let next_fg = on_next[(1, y)].fg;
    assert_eq!(
        first_fg,
        rt_style(theme::load(first, None).role("header"), &caps())
            .fg
            .unwrap(),
        "the screen is not painted in the previewed theme"
    );
    assert_eq!(
        next_fg,
        rt_style(theme::load(next, None).role("header"), &caps())
            .fg
            .unwrap(),
    );
    assert_ne!(
        first_fg, next_fg,
        "moving the picker changed nothing on screen"
    );
    // The header also names the theme being previewed, in words.
    assert!(
        all_text(&on_next).contains(&format!("previewing {next}")),
        "{}",
        all_text(&on_next)
    );
}

/// The footer messages are longer than a terminal is wide. `store_home_message`
/// is ~130 characters, so an unwrapped footer showed the user "set it with
/// `tas" and cut the answer off exactly where it became useful — the whole
/// point of that message is naming `tasqx use`.
#[test]
fn a_footer_message_wider_than_the_screen_is_wrapped_not_truncated() {
    let mut a = app();
    a.selected = a
        .rows
        .iter()
        .position(|r| r.setting.home == Home::Store)
        .unwrap();
    a.on_key(press(KeyCode::Enter));
    assert!(
        a.status.len() > 80,
        "this guard assumes an over-wide message: {}",
        a.status
    );

    let th = theme::load("nord", None);
    // 60 columns: narrow enough that no part of the message fits by luck.
    // At 80 the words "tasqx use" happened to land before the cut, so an
    // unwrapped footer passed this guard while still losing the tail.
    let mut term = Terminal::new(TestBackend::new(60, 16)).unwrap();
    term.draw(|f| render(&a, &th, &caps(), f)).unwrap();
    // Newlines are where the wrap happened; every word must survive.
    let flat = all_text(term.backend().buffer()).replace('\n', " ");
    for word in a.status.split_whitespace() {
        assert!(
            flat.contains(word),
            "{word:?} was cut off the footer:\n{flat}"
        );
    }
    assert!(
        flat.contains("q quit"),
        "wrapping pushed the key hints off screen:\n{flat}"
    );
}

/// On a terminal with no Unicode the marker and the rule must degrade to
/// ASCII, exactly as `Ctx::arrow` already does for printed
/// output. Box-drawing bytes on a legacy Windows console render as mojibake
/// and misalign every column.
#[test]
fn a_non_unicode_terminal_gets_ascii_markers() {
    let a = app();
    let ascii = Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    };
    let mut term = Terminal::new(TestBackend::new(70, 16)).unwrap();
    term.draw(|f| render(&a, &theme::load("nord", None), &ascii, f))
        .unwrap();
    let text = all_text(term.backend().buffer());

    assert!(
        !text.contains('▸') && !text.contains('─'),
        "Unicode leaked into ASCII mode:\n{text}"
    );
    assert!(
        text.contains("> theme.name"),
        "no ASCII marker on the selected row:\n{text}"
    );
}

/// D301: under slate (the default `draw` previews) the selected row is
/// the mint band and the help line a strip; with the picker open the band
/// moves to the candidate being previewed.
#[test]
fn under_slate_the_selected_row_is_the_band_and_the_help_a_strip() {
    let mut a = app();
    let buf = draw(&a);
    let (w, h) = (buf.area().width, buf.area().height);
    // The last marked row: with the picker open, the row keeps its
    // glyph and the candidate under the cursor carries the band.
    let marked = |buf: &Buffer| {
        (0..h)
            .rev()
            .find(|&y| (0..w).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
            .expect("a cursor row")
    };
    crate::tui::testing::assert_slate_ground(&buf, marked(&buf), 0..w, h - 1);
    a.on_key(press(KeyCode::Enter));
    let open = draw(&a);
    let y = marked(&open);
    assert!(
        line_at(&open, y).contains(theme::DEFAULT_THEME),
        "{}",
        line_at(&open, y)
    );
    crate::tui::testing::assert_slate_ground(&open, y, 0..w, h - 1);
}

const FIVE_PANELS: &str = "tasks,projects,burndown,pulse,effort";

/// The app with `dashboard.panels` set to a list, as in the captures.
fn with_panels(value: &str) -> App {
    let mut a = app();
    let i = a
        .rows
        .iter()
        .position(|r| r.setting.key == "dashboard.panels")
        .unwrap();
    a.rows[i].value = value.to_string();
    a.rows[i].source = "config.toml".to_string();
    a
}

/// #132: `effortconfig.toml`. On every row, selected or not, the value and
/// its source are two columns with a gap, or the source is not there.
#[test]
fn a_long_value_never_touches_its_source() {
    for value in [FIVE_PANELS, "tasks,projects,burndown,pulse,effort,tokens"] {
        for (w, h) in SIZES {
            let mut a = with_panels(value);
            for _ in 0..a.rows.len() {
                let buf = draw_at(&a, w, h);
                for line in all_text(&buf).lines() {
                    let Some(rest) = line.split_once("dashboard.panels  ").map(|p| p.1) else {
                        continue;
                    };
                    let cells: Vec<&str> = rest.split_whitespace().collect();
                    assert!(
                        cells.len() == 2 && cells[1] == "config.toml",
                        "{w}x{h}: {line:?}"
                    );
                }
                a.on_key(press(KeyCode::Down));
            }
        }
    }
}

/// #77: what a narrow row leaves out is said in full under it: the value
/// that was cut and, where no source fits, the source.
#[test]
fn the_selected_row_says_what_its_columns_could_not() {
    let mut a = with_panels(FIVE_PANELS);
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    let narrow = draw_at(&a, 56, 16);
    let row = line_at(&narrow, row_of(&narrow, "▸ dashboard.panels"));
    assert!(row.contains('…'), "{row}");
    assert!(one_line(&narrow).contains(&format!("Value: {FIVE_PANELS}")));
    let floor = one_line(&draw_at(&a, 40, 20));
    assert!(floor.contains("Source: config.toml"), "{floor}");
    // Room for both: neither is said twice.
    let wide = one_line(&draw_at(&a, 120, 36));
    assert!(
        !wide.contains("Value: ") && !wide.contains("Source: "),
        "{wide}"
    );
}

/// #77: the help is the selected setting's, directly under it, and moves
/// with the selection; the Sync line is a line of its own.
#[test]
fn the_help_stands_under_the_selected_setting_and_sync_apart() {
    for (w, h) in SIZES {
        let mut a = app();
        for i in 0..a.rows.len() {
            let buf = draw_at(&a, w, h);
            let s = a.rows[i].setting;
            let y = row_of(&buf, &format!("▸ {}", s.key));
            let first: Vec<&str> = s.summary.split_whitespace().take(3).collect();
            let said = one_line(&buf);
            assert!(said.contains(&first.join(" ")), "{w}x{h} {}: {said}", s.key);
            assert!(
                (y + 1..y + 6).any(|y| line_at(&buf, y).contains(first[0])),
                "{w}x{h} {}: {said}",
                s.key
            );
            // The Sync line, the range on a row of its own, the keys.
            let sync = row_of(&buf, "   SYNC  not set up");
            let range = line_at(&buf, h - 2);
            assert!(!line_at(&buf, h - 1).contains(" of "), "{w}x{h}");
            if h >= ROOMY || range.contains(" of ") {
                assert_eq!(sync, h - 3, "{w}x{h}: {range:?}");
            } else {
                assert_eq!(sync, h - 2, "{w}x{h}: {range:?}");
            }
            let shown = (0..h)
                .filter(|&y| {
                    let line = line_at(&buf, y);
                    a.rows.iter().any(|r| {
                        line[..].starts_with(&format!("   {} ", r.setting.key))
                            || line.starts_with(&format!(" ▸ {} ", r.setting.key))
                    })
                })
                .count();
            if shown < a.rows.len() {
                assert!(
                    range.trim().ends_with(&format!(" of {}", a.rows.len())),
                    "{w}x{h}: {shown} rows shown and {range:?}"
                );
            } else {
                assert!(!range.contains(" of "), "{w}x{h}: {range:?}");
            }
            a.on_key(press(KeyCode::Down));
        }
    }
}

/// #77: while a theme is being tried only the candidate has the cursor,
/// the saved theme keeps its own `current` label, and slate stands beside
/// a user's own theme. Esc puts the saved colours back, cell for cell.
#[test]
fn a_theme_preview_has_one_cursor_and_changes_nothing_until_enter() {
    for (w, h) in SIZES {
        let mut a = app();
        a.rows[0].choices.push("harbor".to_string());
        let before = draw_at(&a, w, h);
        a.on_key(press(KeyCode::Enter));
        for next in theme::BUILTINS.iter().skip(1) {
            assert_eq!(a.on_key(press(KeyCode::Down)), None, "a move saves nothing");
            let buf = draw_at(&a, w, h);
            assert_eq!(markers(&buf), 1, "{}", all_text(&buf));
            assert!(line_at(&buf, row_of(&buf, "▸")).contains(next));
            let label = line_at(&buf, row_of(&buf, "current"));
            assert_eq!(
                label.split_whitespace().collect::<Vec<_>>(),
                [theme::DEFAULT_THEME, "current"]
            );
            assert!(line_at(&buf, 0).contains(&format!("previewing {next}")));
            assert_eq!(a.rows[0].value, theme::DEFAULT_THEME);
        }
        assert!(one_line(&draw_at(&a, w, h)).contains("Nothing is saved until Enter"));
        a.on_key(press(KeyCode::Esc));
        assert!(a.status.contains("kept theme.name = slate"), "{}", a.status);
        a.status.clear();
        assert_eq!(draw_at(&a, w, h), before, "esc must restore the screen");
    }
}

/// `--theme` outranks a preview, so the screen must not say it previews.
#[test]
fn a_theme_held_by_a_flag_is_not_said_to_preview() {
    let mut a = app();
    a.rows[0].source = "--theme".to_string();
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(!text.contains("previewing"), "{text}");
    assert!(
        text.contains("No preview: --theme holds this run"),
        "{text}"
    );
}

/// A theme whose file is broken is not previewed and not saved: the picker
/// says why, the screen keeps the saved theme, and the list stays open.
#[test]
fn a_broken_theme_is_refused_in_the_picker_with_its_reason() {
    for (w, h) in [(40, 12), (56, 16), (80, 24)] {
        let mut a = app();
        a.rows[0].choices.insert(1, "broken".into());
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.candidate_theme(), Some("broken"));
        a.candidate_problem(Some("not valid TOML: line 3".into()));
        assert_eq!(a.preview_theme(), Some(theme::DEFAULT_THEME));
        let text = one_line(&draw_at(&a, w, h));
        assert!(text.contains("cannot use broken"), "{w}x{h}: {text}");
        assert!(!text.contains("previewing"), "{text}");
        assert!(!text.contains("enter save"), "{text}");
        assert!(w < 56 || text.contains("not valid TOML: line 3"), "{text}");

        assert_eq!(a.on_key(press(KeyCode::Enter)), None, "it was saved");
        assert!(matches!(a.mode, Mode::Pick { .. }));
        assert_eq!(a.status, "not saved: broken cannot be used");
        a.on_key(press(KeyCode::Down));
        a.candidate_problem(None);
        assert!(a.status.is_empty());
        assert!(matches!(
            a.on_key(press(KeyCode::Enter)),
            Some(Action::Save { .. })
        ));
    }
}

/// The value in force stays in the open list, with its label, at every
/// size, wherever the cursor is and however long a name is; the cursor is
/// on screen too, and the values stay in order.
#[test]
fn the_open_list_always_shows_the_value_in_force() {
    for (w, h) in [(40, 12), (56, 16), (60, 20), (80, 24)] {
        for current in [0, 4, 11] {
            let mut a = app();
            let mut choices: Vec<String> = (0..12).map(|i| format!("theme-{i:02}")).collect();
            choices[7] = format!("theme-07-{}", "x".repeat(75));
            a.rows[0].value = choices[current].clone();
            a.rows[0].choices = choices;
            a.on_key(press(KeyCode::Enter));
            for _ in 0..12 {
                a.on_key(press(KeyCode::Up));
            }
            for at in 0..12 {
                let buf = draw_at(&a, w, h);
                let text = all_text(&buf);
                let line = |needle: &str| row_of(&buf, needle);
                let now = line_at(&buf, line("  current"));
                let name = format!("theme-{current:02}");
                assert!(now.contains(&name), "{w}x{h} at {at}:\n{text}");
                assert!(
                    line_at(&buf, line("     ▸ ")).contains(&format!("theme-{at:02}")),
                    "{w}x{h} at {at}:\n{text}"
                );
                let own = text.lines().filter(|l| l.starts_with("     "));
                let mut shown: Vec<usize> = Vec::new();
                for l in own {
                    let l = l.trim_start_matches([' ', '▸']);
                    // Not the help, which names the value too: `theme-04.`
                    if let Some(n) = l
                        .strip_prefix("theme-")
                        .filter(|n| !n[2..].starts_with('.'))
                    {
                        shown.push(n[..2].parse().unwrap());
                    }
                }
                assert!(shown.is_sorted() && shown.len() >= 2, "{shown:?}\n{text}");
                if shown.len() < 12 {
                    let range = format!("{} of 12", at + 1);
                    assert!(line_at(&buf, h - 2).contains(&range), "{text}");
                }
                a.on_key(press(KeyCode::Down));
            }
        }
    }
}
