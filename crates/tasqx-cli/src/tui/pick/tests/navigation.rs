//! Moving the cursor, and what enter, esc and `s` do from the list.

use ratatui::crossterm::event::{KeyCode, KeyEventKind};
use serde_json::json;

use super::{app, app_of, ctrl, draw, drawn_ids, line_at, press, search, start, task};
use crate::tui::list::Mode;
use crate::tui::pick::Action;

/// Up/Down must clamp, not wrap and not underflow. `cursor - 1` at the top
/// row is a usize underflow: a panic in debug, an out-of-bounds index in
/// release, both inside a raw-mode alt screen.
#[test]
fn the_cursor_clamps_at_both_ends() {
    let mut a = app();
    assert!(a.on_key(press(KeyCode::Up)).is_none());
    assert_eq!(a.cursor(), 0, "up at the top row must stay put");
    for _ in 0..10 {
        a.on_key(press(KeyCode::Down));
    }
    assert_eq!(a.cursor(), a.matches().len() - 1);
    assert_eq!(a.selected().map(|r| r.short_id), Some(55));
}

/// D124: in the list j/k move and are not letters. Type-to-filter (D100's
/// screen) cost the reader j/k, which is why D121 rejected it for the memory
/// browser; pick now takes the memory browser's shape.
#[test]
fn j_and_k_move_through_the_list() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('j')));
    assert!(
        a.ls.query.is_empty(),
        "j typed into a query: {:?}",
        a.ls.query
    );
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.selected().map(|r| r.short_id), Some(42));
    a.on_key(press(KeyCode::Char('G')));
    assert_eq!(a.selected().map(|r| r.short_id), Some(55));
    a.on_key(press(KeyCode::Char('g')));
    assert_eq!(a.selected().map(|r| r.short_id), Some(42));
}

/// D124: Enter reads the task and never starts it; `s` starts it.
#[test]
fn enter_reads_the_task_and_s_starts_it() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        None,
        "enter acted on the store"
    );
    assert_eq!(a.mode(), Mode::Detail);
    assert_eq!(
        a.wanted().map(|r| r.short_id),
        Some(43),
        "the card asks for the task under the cursor"
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(start(43)),
        "s on the card starts the task it shows"
    );

    let mut b = app();
    b.on_key(press(KeyCode::Down));
    assert_eq!(
        b.on_key(press(KeyCode::Char('s'))),
        Some(start(43)),
        "s in the list starts the task under the cursor"
    );
}

/// An empty candidate set survives every key and never starts a task. The
/// caller refuses an empty store before opening the screen, so the way in is a
/// search that empties the list.
///
/// #228.12 made Enter on an empty list leave, because on the chooser it did
/// nothing at all. On the browser Enter reads, and there is nothing to read:
/// it stays, under the sentence that names Esc (D124).
#[test]
fn an_empty_list_navigates_and_starts_nothing() {
    let mut a = app_of(Vec::new());
    assert!(a.selected().is_none());
    for code in [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Char('s'),
    ] {
        assert!(a.on_key(press(code)).is_none(), "{code:?}");
    }
    assert_eq!(a.mode(), Mode::List, "there was no card to open");
}

/// Ctrl-N/Ctrl-P move in both modes; Ctrl-C leaves from any state, mid-query
/// included.
#[test]
fn the_control_keys_navigate_and_interrupt() {
    let mut a = app();
    assert!(a.on_key(ctrl('n')).is_none());
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    assert!(a.on_key(ctrl('p')).is_none());
    assert_eq!(a.selected().map(|r| r.short_id), Some(42));
    search(&mut a, "api");
    assert_eq!(a.cursor(), 2, "the cursor followed #42 to the bottom");
    a.on_key(ctrl('p'));
    assert_eq!(a.cursor(), 1, "ctrl-p moves while typing");
    a.on_key(ctrl('n'));
    assert_eq!(a.cursor(), 2, "ctrl-n moves while typing");
    assert_eq!(a.ls.query, "api", "a control chord typed its letter");
    assert_eq!(a.on_key(ctrl('c')), Some(Action::Cancel));
}

/// PageUp/PageDown move a screenful — the list's rows at the observed size —
/// and Home/End jump to the ends.
#[test]
fn page_and_home_end_move_by_a_screenful_or_to_the_ends() {
    let mut a = app();
    a.observe(100, 7); // 7 rows less 5 of chrome: 2 list rows
    a.on_key(press(KeyCode::PageDown));
    assert_eq!(a.selected().map(|r| r.short_id), Some(47));
    a.on_key(press(KeyCode::PageDown));
    assert_eq!(a.selected().map(|r| r.short_id), Some(55), "clamped");
    a.on_key(press(KeyCode::PageUp));
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    a.on_key(press(KeyCode::Home));
    assert_eq!(a.selected().map(|r| r.short_id), Some(42));
    a.on_key(press(KeyCode::End));
    assert_eq!(a.selected().map(|r| r.short_id), Some(55));
}

/// Windows crossterm emits Press AND Release for every keystroke.
#[test]
fn a_key_release_is_not_a_second_key_press() {
    let mut a = app();
    let mut release = press(KeyCode::Char('j'));
    release.kind = KeyEventKind::Release;
    a.on_key(release);
    assert_eq!(a.cursor(), 0, "a Release event moved the cursor");
    search(&mut a, "");
    let mut release = press(KeyCode::Char('a'));
    release.kind = KeyEventKind::Release;
    a.on_key(release);
    assert!(a.ls.query.is_empty(), "a Release event typed a character");
}

/// `s` on a task `task.start` would refuse (done, cancelled, backlog) must not
/// leave the screen to fail: from the dashboard that error ended the whole
/// session. `s` asks; the read the caller makes before the write refuses,
/// and the key bar's row says why and the screen stays (D342).
#[test]
fn s_on_a_task_that_cannot_start_stays_and_says_why() {
    let mut done = task(70, "Shipped already", "work", "M", 1.0, &[]);
    done["status"] = json!("done");
    let mut a = app_of(vec![done.clone(), task(71, "Open", "work", "L", 1.0, &[])]);
    let Some(Action::Start { id, .. }) = a.on_key(press(KeyCode::Char('s'))) else {
        panic!("s did not ask")
    };
    assert!(!a.recheck(&id, &done), "the read did not refuse");
    let bar = line_at(&draw(&a, 100, 24), 23);
    // The sentence names BOTH statuses `task.start` takes, or it teaches the
    // reader that a running task cannot be started either (D105).
    assert!(bar.contains("#70") && bar.contains("done"), "{bar}");
    assert!(
        bar.contains("pending or running"),
        "the refusal must name every status that can start: {bar}"
    );
    a.on_key(press(KeyCode::Char('j')));
    assert!(
        line_at(&draw(&a, 100, 24), 23).contains("start"),
        "the bar came back"
    );
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), Some(start(71)));
}

/// Review round 1: PageDown moved by the list's lines, 19 at 80x24, while a
/// long selected title and its context left room for ten tasks, so a page
/// jumped past rows nobody had seen. A page is the tasks the screen fits
/// beside the selection, and two pages in a row leave none unseen.
#[test]
fn a_page_moves_by_the_tasks_that_fit_beside_a_long_selected_title() {
    let long = "harbor timetable ".repeat(40);
    let tasks = (1..=40)
        .map(|i| {
            let title = format!("Task {i} {long}");
            task(i, &title, "harbor", "M", 50.0 - i as f64, &[])
        })
        .collect();
    let mut a = app_of(tasks);
    a.observe(80, 24);
    let mut seen: Vec<i64> = Vec::new();
    for _ in 0..3 {
        let buf = draw(&a, 80, 24);
        let ids = drawn_ids(&buf);
        assert!(ids.len() < 15, "the long title took no room: {ids:?}");
        seen.extend(ids);
        a.on_key(press(KeyCode::PageDown));
    }
    seen.sort_unstable();
    seen.dedup();
    let last = *seen.last().unwrap();
    assert_eq!(seen, (1..=last).collect::<Vec<_>>(), "a page skipped tasks");
    assert!(last > 19, "two pages did not get past the first: {seen:?}");
    a.on_key(press(KeyCode::PageUp));
    a.on_key(press(KeyCode::PageUp));
    let back = drawn_ids(&draw(&a, 80, 24));
    assert!(
        back.first().is_some_and(|&f| f <= 5),
        "two pages up did not come back: {back:?}"
    );
}

/// Review round 2: the page was the current selection's fitted count, but the
/// next screen is centred on a selection of a different height. From a short
/// title at task 40 a page landed on a long one whose screen started past the
/// rows the first screen ended on. A page now starts from the viewport's own
/// bounds: PageDown selects the first task past the last one fully shown, and
/// PageUp the first task before the first shown, so adjacent screens meet.
#[test]
fn a_page_from_a_short_title_to_a_long_one_leaves_no_task_unseen() {
    let long = "harbor timetable ".repeat(40);
    let tasks = (1..=100)
        .map(|i| {
            let title = if i >= 49 {
                format!("Task {i} {long}")
            } else {
                format!("Task {i}")
            };
            task(i, &title, "harbor", "M", 200.0 - i as f64, &[])
        })
        .collect();
    let mut a = app_of(tasks);
    a.observe(80, 24);
    for _ in 0..39 {
        a.on_key(press(KeyCode::Char('j')));
    }
    let short = drawn_ids(&draw(&a, 80, 24));
    assert_eq!(a.selected().map(|r| r.short_id), Some(40));
    a.on_key(press(KeyCode::PageDown));
    let long_page = drawn_ids(&draw(&a, 80, 24));
    let last = *short.last().unwrap();
    assert_eq!(
        a.selected().map(|r| r.short_id),
        Some(last + 1),
        "PageDown selects the first task past the screen: {short:?}"
    );
    assert!(
        long_page.first().is_some_and(|&f| f <= last + 1),
        "a gap between {short:?} and {long_page:?}"
    );
    a.on_key(press(KeyCode::PageUp));
    let back = drawn_ids(&draw(&a, 80, 24));
    let first = *long_page.first().unwrap();
    assert_eq!(a.selected().map(|r| r.short_id), Some(first - 1));
    assert!(
        back.last().is_some_and(|&l| l >= first - 1),
        "a gap between {back:?} and {long_page:?}"
    );
}
