//! What "sync now" shows of the numbers that changed.

use ratatui::crossterm::event::KeyCode;

use super::super::tests::{all_text, app, connected, draw_at, line_at, one_line, press, SIZES};
use super::super::{App, Mode};

fn synced(n: usize) -> App {
    let mut a = app();
    let moved = (1..=n)
        .map(|i| {
            format!(
                "renumbered: #{i} is taken here, so task \"Theirs {i}\" is now #{}",
                n + i
            )
        })
        .collect();
    a.sync_now_done(connected("dir"), "synced   3 new tasks".into(), moved);
    a
}

/// The list open on `n` tasks, as an 80x24 window has drawn it, one line in
/// when there is somewhere to go.
pub(in crate::tui::settings) fn opened(n: usize) -> App {
    let mut a = synced(n);
    draw_at(&a, 80, 24);
    a.on_key(press(KeyCode::Down));
    a
}

/// Every size shows the first of them whole, with the sync's own result, and
/// reading on reaches the last.
#[test]
fn sync_now_shows_every_renumbered_task_at_every_size() {
    for (w, h) in SIZES.into_iter().chain([(40, 12)]) {
        let mut a = synced(30);
        let text = one_line(&draw_at(&a, w, h));
        for says in [
            "changed numbers",
            "These 30 numbers changed on this machine:",
            "renumbered: #1 is taken here, so task \"Theirs 1\" is now #31",
            "synced 3 new tasks",
            "of 30",
            "j/k read on",
            "esc back",
        ] {
            assert!(text.contains(says), "{w}x{h}: {says:?} not in {text}");
        }
        for _ in 0..200 {
            a.on_key(press(KeyCode::Down));
        }
        let end = one_line(&draw_at(&a, w, h));
        assert!(end.contains("\"Theirs 30\" is now #60"), "{w}x{h}: {end}");
        a.on_key(press(KeyCode::Up));
        let up = one_line(&draw_at(&a, w, h));
        assert_ne!(up, end, "{w}x{h}: one press up moves at once");
    }
}

#[test]
fn a_list_the_window_holds_offers_no_scrolling() {
    let a = synced(1);
    let buf = draw_at(&a, 80, 24);
    let text = one_line(&buf);
    assert!(
        text.contains("This number changed on this machine:"),
        "{text}"
    );
    assert!(!line_at(&buf, 23).contains("read on"), "{text}");
    assert!(!text.contains(" of 1"), "{text}");
}

/// Closed, it is the settings again with the result still in the footer.
#[test]
fn closing_it_goes_back_to_the_settings_and_quits_nothing() {
    for code in [KeyCode::Esc, KeyCode::Enter, KeyCode::Char('q')] {
        let mut a = synced(2);
        assert_eq!(a.on_key(press(code)), None);
        assert_eq!(a.mode, Mode::Browse);
        let text = all_text(&draw_at(&a, 80, 24));
        assert!(text.contains("synced   3 new tasks"), "{text}");
        assert!(text.contains("SYNC  dir"), "{text}");
    }
}

/// Every other sync leaves the screen as it was.
#[test]
fn a_sync_that_renumbered_nothing_opens_nothing() {
    let a = synced(0);
    assert_eq!(a.mode, Mode::Browse);
}

/// What a failed sync merged stays, so its new numbers are shown as well,
/// with the failure under them.
#[test]
fn a_failed_sync_shows_what_it_renumbered_with_the_failure() {
    let mut a = app();
    let moved = vec!["renumbered: #1 is taken here, so task \"Theirs\" is now #2".into()];
    a.sync_now_failed("the link dropped".into(), moved);
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(text.contains("task \"Theirs\" is now #2"), "{text}");
    assert!(text.contains("sync failed: the link dropped"), "{text}");
}

/// A window made larger or smaller while it is open keeps a last line that
/// can be reached and no scroll past it.
#[test]
fn a_resize_keeps_the_scroll_inside_the_list() {
    let mut a = opened(40);
    for _ in 0..200 {
        a.on_key(press(KeyCode::Down));
    }
    let text = one_line(&draw_at(&a, 120, 200));
    assert!(text.contains("task \"Theirs 1\" is now #41"), "{text}");
}

/// Review round 1: a task whose first lines are scrolled away is still one of
/// those on the screen.
#[test]
fn the_footer_counts_a_task_that_is_only_partly_in_view() {
    for w in [40, 80] {
        let mut a = app();
        let long = format!("renumbered: #1, task \"{}\"", "word ".repeat(120));
        let moved = vec![long, "renumbered: #2, task \"Short\"".to_string()];
        a.sync_now_done(connected("dir"), "synced".into(), moved);
        draw_at(&a, w, 12);
        for _ in 0..200 {
            a.on_key(press(KeyCode::Down));
        }
        let text = one_line(&draw_at(&a, w, 12));
        assert!(text.contains("word") && text.contains("Short"), "{text}");
        assert!(text.contains("1–2 of 2"), "{w}: {text}");
    }
}
