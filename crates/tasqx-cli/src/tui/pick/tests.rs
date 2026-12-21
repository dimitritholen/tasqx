//! The task browser's tests (D55, D100, D124).
//!
//! Several of these were written against the chooser `pick` was before D124
//! and kept their intent through it: the cursor clamps, follows the task
//! through a refilter, never starts a task that is not highlighted, and the
//! screen marks the running task apart from the cursor. What moved is the key
//! that reaches each of those states — the query is behind `/` now, and `s`
//! starts where Enter did — so those tests press the new keys.

use super::*;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use serde_json::json;

use crate::theme::{self, ColorDepth};

fn caps() -> Caps {
    Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

fn ascii() -> Caps {
    Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    }
}

fn now() -> Timestamp {
    "2026-09-10T12:00:00Z".parse().unwrap()
}

fn task(id: i64, title: &str, project: &str, prio: &str, urgency: f64, tags: &[&str]) -> Value {
    let mut t = json!({
        "short_id": id, "title": title, "project": project,
        "urgency": urgency, "tags": tags, "status": "pending",
    });
    if prio != "-" {
        t["priority"] = json!(prio);
    }
    t
}

fn app_with(tasks: Vec<Value>, caps: Caps, theme: &str) -> App {
    let ctx = Ctx::new(theme::load(theme, None), caps);
    let mut a = App::new(
        tasks.into_iter().map(Row::new).collect(),
        &ctx,
        "@working",
        now(),
    );
    a.observe(100, 24);
    a
}

fn app_of(tasks: Vec<Value>) -> App {
    app_with(tasks, caps(), "nord")
}

/// Four tasks with deliberately overlapping words, so a query that narrows
/// has something to narrow away from.
fn app() -> App {
    app_of(vec![
        task(
            42,
            "Ship the v1 JSON API freeze",
            "work.tasqx",
            "H",
            11.8,
            &["release", "api"],
        ),
        task(43, "Publish API docs", "work.tasqx", "M", 6.0, &["docs"]),
        task(
            47,
            "Write API conformance tests",
            "work.tasqx",
            "M",
            9.4,
            &["api", "test"],
        ),
        task(55, "Draft README quickstart", "home", "L", 4.2, &["docs"]),
    ])
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.on_key(press(KeyCode::Char(c)));
    }
}

/// `/`, the query, and Enter: a search finished with its filter kept.
fn search(app: &mut App, text: &str) {
    app.on_key(press(KeyCode::Char('/')));
    typed(app, text);
}

fn ids(app: &App) -> Vec<i64> {
    app.matches()
        .iter()
        .map(|i| app.rows()[*i].short_id)
        .collect()
}

fn draw(app: &App, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(app, f)).unwrap();
    term.backend().buffer().clone()
}

fn line_at(buf: &Buffer, y: u16) -> String {
    (0..buf.area().width)
        .map(|x| buf[(x, y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn all_text(buf: &Buffer) -> String {
    (0..buf.area().height)
        .map(|y| line_at(buf, y))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- state machine ----------------------------------------------------------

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

/// D124: `/` is the only way into the query, and there every letter is a
/// letter — `j`, `k`, `q` and `s` type themselves rather than moving,
/// quitting or starting a task mid-word.
#[test]
fn slash_opens_the_search_where_every_letter_types() {
    let mut a = app();
    assert_eq!(a.on_key(press(KeyCode::Char('/'))), None);
    assert_eq!(a.mode(), Mode::Search);
    for c in ['j', 'k', 'q', 's'] {
        assert_eq!(a.on_key(press(KeyCode::Char(c))), None, "`{c}` acted");
    }
    assert_eq!(a.ls.query, "jkqs");
    assert_eq!(a.mode(), Mode::Search, "q must not leave the search");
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
        a.wanted(),
        Some(43),
        "the card asks for the task under the cursor"
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: 43 }),
        "s on the card starts the task it shows"
    );

    let mut b = app();
    b.on_key(press(KeyCode::Down));
    assert_eq!(
        b.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: 43 }),
        "s in the list starts the task under the cursor"
    );
}

/// D245: `tasqx work`'s chooser opens on `next`'s answer, and Enter picks
/// the task under the cursor instead of opening its card.
#[test]
fn the_chooser_starts_on_the_preselected_task_and_enter_picks_it() {
    let mut a = app().choosing(Some(47));
    assert_eq!(a.selected().map(|r| r.short_id), Some(47));
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        Some(Action::Start { short_id: 47 })
    );
    // A preselect that is not listed leaves the cursor on the first row.
    let b = app().choosing(Some(999));
    assert_eq!(b.selected().map(|r| r.short_id), Some(42));
    // The chooser's bar names enter as the launch.
    let mut c = app().choosing(None);
    c.observe(100, 20);
    assert!(all_text(&draw(&c, 100, 20)).contains("launch"));
    c.on_key(press(KeyCode::Char('q')));
}

/// The card is read once per task, and Esc goes back to the row it came from.
#[test]
fn the_card_is_asked_for_once_and_esc_returns_to_its_row() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.wanted(), Some(43));
    a.set_detail(
        43,
        Ok(task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[])),
    );
    assert_eq!(a.wanted(), None);
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(a.mode(), Mode::List, "q on the card goes back, not out");
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.wanted(), Some(47), "a different row wants its own card");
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

/// `s` on a search that matches nothing must not start anything — above all
/// not whatever sat at index 0 of the unfiltered list.
#[test]
fn s_on_a_search_that_matches_nothing_starts_nothing() {
    let mut a = app();
    search(&mut a, "zzzz");
    a.on_key(press(KeyCode::Enter));
    assert!(ids(&a).is_empty(), "the fixture query must match nothing");
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    assert!(a.selected().is_none());
}

/// The query narrows by SUBSEQUENCE, and whitespace splits it into terms that
/// must all match.
#[test]
fn the_query_narrows_by_subsequence_and_ands_its_terms() {
    let mut a = app();
    assert_eq!(ids(&a), vec![42, 43, 47, 55], "an empty query matches all");
    search(&mut a, "wac");
    assert_eq!(
        ids(&a),
        vec![47],
        "a subsequence of `Write API conformance`"
    );

    // The terms run in the OPPOSITE order to the text, which is what makes
    // this falsifiable: read as one literal subsequence, `test api` matches
    // nothing. Only an intersection of two terms finds #47.
    let mut b = app();
    search(&mut b, "test api");
    assert_eq!(ids(&b), vec![47]);

    let mut c = app();
    search(&mut c, "API");
    let mut got = ids(&c);
    got.sort_unstable();
    assert_eq!(got, vec![42, 43, 47], "matching is case-insensitive");

    let mut d = app();
    search(&mut d, "55");
    assert_eq!(ids(&d), vec![55], "the short_id is searchable");
    let mut e = app();
    search(&mut e, "home");
    assert_eq!(ids(&e), vec![55], "the project is searchable");
}

/// #203: the best match goes on top whatever order the store handed in.
#[test]
fn ranking_promotes_the_contiguous_match_over_a_scattered_one_regardless_of_input_order() {
    let mut a = app_of(vec![
        task(
            10,
            "Random unrelated meeting notes for email marketing",
            "work",
            "H",
            9.9,
            &["misc"],
        ),
        task(
            90,
            "Fix the memory leak in the parser",
            "work",
            "L",
            2.0,
            &["bugfix"],
        ),
    ]);
    search(&mut a, "mem");
    assert_eq!(ids(&a), vec![90, 10]);
}

/// D124, D121's finding brought to pick: the word the reader typed outranks
/// the same letters scattered through another word, and it outranks them from
/// the project too.
#[test]
fn a_query_found_whole_outranks_its_letters_scattered() {
    let mut a = app_of(vec![
        task(1, "Fix punctuation in emails", "work", "H", 9.0, &[]),
        task(2, "House style", "tasqx-tui-restyle", "L", 1.0, &[]),
    ]);
    search(&mut a, "tui");
    assert_eq!(ids(&a), vec![2, 1], "scattered letters outranked the word");
}

/// Narrowing keeps the highlight on the task it was already on (D55).
///
/// The fixture's query moves the highlighted task OFF the top of the ranking
/// and asserts that it did: a cursor that simply reset to 0 would pass a
/// fixture where the task also ranks first, which is how the memory browser's
/// version of this test once went silent (D121).
#[test]
fn narrowing_keeps_the_highlight_on_the_same_task() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.selected().map(|r| r.short_id), Some(47));
    search(&mut a, "s");
    assert_ne!(
        ids(&a)[0],
        47,
        "the fixture no longer moves #47 off the top"
    );
    assert_eq!(
        a.selected().map(|r| r.short_id),
        Some(47),
        "the cursor followed the index"
    );

    // And when the highlighted task falls out of the set, the cursor lands
    // inside the new one rather than past its end.
    typed(&mut a, " home");
    assert_eq!(ids(&a), vec![55]);
    assert_eq!(a.selected().map(|r| r.short_id), Some(55));
}

/// `s` names the highlighted task of the NARROWED list, never the unfiltered
/// row at the same index — which would start an unrelated task.
#[test]
fn s_starts_the_highlighted_task_of_the_narrowed_list() {
    let mut a = app();
    search(&mut a, "s");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    let expected = ids(&a)[2];
    assert_ne!(expected, 47, "narrowed and unfiltered index 2 must differ");
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: expected })
    );
}

/// Enter or Esc leave the search with the filter kept; Esc again clears it,
/// and only then does Esc leave (D121(b)).
#[test]
fn enter_or_esc_leaves_the_search_with_the_filter_kept_and_esc_again_clears_it() {
    for leave in [KeyCode::Enter, KeyCode::Esc] {
        let mut a = app();
        search(&mut a, "api");
        assert_eq!(a.on_key(press(leave)), None);
        assert_eq!(a.mode(), Mode::List);
        assert_eq!(a.ls.query, "api", "{leave:?} dropped the filter");
        assert_eq!(ids(&a).len(), 3);
        assert_eq!(a.on_key(press(KeyCode::Esc)), None, "the first esc clears");
        assert_eq!(ids(&a), vec![42, 43, 47, 55], "clearing restores all");
        assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Cancel));
    }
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

/// Ctrl-U and Ctrl-W edit the query the readline way.
#[test]
fn ctrl_u_and_ctrl_w_edit_the_query_the_readline_way() {
    let mut a = app();
    search(&mut a, "publish api docs");
    a.on_key(ctrl('w'));
    assert_eq!(a.ls.query, "publish api ");
    a.on_key(ctrl('w'));
    assert_eq!(a.ls.query, "publish ", "ctrl-w eats the space it exposed");
    a.on_key(ctrl('u'));
    assert!(a.ls.query.is_empty());
    assert_eq!(a.matches().len(), a.rows().len());
}

/// Backspace edits the query and the match list follows it back out.
#[test]
fn backspace_widens_the_match_list_again() {
    let mut a = app();
    search(&mut a, "apix");
    assert!(ids(&a).is_empty());
    a.on_key(press(KeyCode::Backspace));
    assert_eq!(a.ls.query, "api");
    assert_eq!(ids(&a).len(), 3, "the list did not widen back");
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

/// Task text is untrusted (`store.import`, MCP writes). The search reads only
/// sanitised text, and nothing a title carries reaches the frame as an escape
/// — which matters more than it did, because [`tui::painted_line`] honours
/// SGR: an escape that survived to it would restyle the row.
#[test]
fn a_row_is_searched_and_drawn_only_as_sanitised_text() {
    let a = app_of(vec![task(
        1,
        "quiet\x1b[31mRED title",
        "proj\x1b[2J",
        "H",
        1.0,
        &["t\u{9b}"],
    )]);
    assert!(!a.rows()[0].title.chars().any(char::is_control));
    let mut b = app_of(vec![task(1, "quiet\x1b[31mRED title", "p", "H", 1.0, &[])]);
    search(&mut b, "\u{1b}");
    assert!(
        b.matches().is_empty(),
        "an escape byte must not be searchable"
    );

    let buf = draw(&a, 100, 12);
    let text = all_text(&buf);
    assert!(
        text.contains("quiet[31mRED"),
        "the escape's bytes must arrive as text, not as a style:\n{text}"
    );
    let y = (0..12).find(|y| line_at(&buf, *y).contains("RED")).unwrap();
    let x = (0..100u16)
        .find(|x| buf[(*x, y)].symbol() == "R" && buf[(*x + 1, y)].symbol() == "E")
        .unwrap();
    assert_ne!(buf[(x, y)].fg, Color::Indexed(1), "the title turned red");
}

/// Every key each table advertises changes something, so the bar cannot
/// promise a key the screen ignores (D62's rule, D121(c)); and every key a
/// table leaves out does nothing, so the help hides no binding (D302).
#[test]
fn every_key_in_the_tables_does_something() {
    let long: Vec<Value> = (0..60)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect();
    let setup = |mode: Mode| {
        let mut a = app();
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('k')));
        match mode {
            Mode::List => {}
            // `a` keeps all four and ranks #43 third, so up and down
            // both have somewhere to go.
            Mode::Search => search(&mut a, "a"),
            Mode::Detail => {
                a.on_key(press(KeyCode::Enter));
                let mut t = task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]);
                t["annotations"] = json!(long);
                a.set_detail(43, Ok(t));
                a.observe(80, 20);
                for _ in 0..10 {
                    a.on_key(press(KeyCode::Char('j')));
                }
            }
        }
        a
    };
    let state = |a: &App| {
        (
            a.mode(),
            a.cursor(),
            a.ls.query.clone(),
            a.ls.scroll,
            a.help_open(),
            a.status.clone(),
        )
    };
    // The empty states: a search that matched nothing, kept and still open.
    let empty = |open: bool| {
        let mut a = app();
        search(&mut a, "zzqx");
        if !open {
            a.on_key(press(KeyCode::Enter));
        }
        a
    };
    // A search kept, with the cursor off the ends so j and k both move.
    let filtered = || {
        let mut a = setup(Mode::Search);
        a.on_key(press(KeyCode::Enter));
        a
    };
    let fits = || {
        let mut a = setup(Mode::List);
        a.on_key(press(KeyCode::Enter));
        a.set_detail(
            43,
            Ok(task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[])),
        );
        a
    };
    type State<'a> = (&'a str, &'a [Key], &'a dyn Fn() -> App);
    let chooser = || setup(Mode::List).choosing(None);
    let chooser_filtered = || {
        let mut a = setup(Mode::Search).choosing(None);
        a.on_key(press(KeyCode::Enter));
        a
    };
    let tables: [State; 9] = [
        ("chooser", CHOOSE_KEYS, &chooser),
        (
            "chooser with a search kept",
            CHOOSE_FILTERED_KEYS,
            &chooser_filtered,
        ),
        ("list", LIST_KEYS, &|| setup(Mode::List)),
        ("list with a search kept", LIST_FILTERED_KEYS, &filtered),
        ("search", SEARCH_KEYS, &|| setup(Mode::Search)),
        ("card", DETAIL_KEYS, &|| setup(Mode::Detail)),
        ("card that fits", DETAIL_FIT_KEYS, &fits),
        ("empty list", LIST_EMPTY_KEYS, &|| empty(false)),
        ("empty search", SEARCH_EMPTY_KEYS, &|| empty(true)),
    ];
    for (mode, table, make) in tables {
        let input = if mode.starts_with("search") || mode == "empty search" {
            tui::testing::Input::Text
        } else {
            tui::testing::Input::Keys
        };
        tui::testing::assert_table_agrees(mode, table, input, &|ev| {
            let mut a = make();
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        });
    }
}

/// The bar that says what a key does must agree with what it does: the one
/// key with an effect on the store is `s` in both tables that carry it, and
/// Enter is never described as starting anything.
#[test]
fn the_key_tables_say_s_starts_and_enter_reads() {
    for table in [LIST_KEYS, DETAIL_KEYS] {
        let s = table
            .iter()
            .find(|k| k.keys == "s")
            .expect("s is in the table");
        assert!(s.help.contains("start"), "{}", s.help);
    }
    let enter = LIST_KEYS.iter().find(|k| k.keys == "enter").unwrap();
    assert!(!enter.help.contains("start"), "{}", enter.help);
}

// ---- rendering --------------------------------------------------------------

/// D312: a row carries its right edge — the running clock of this run,
/// `blocked`, the deadline — and the list a quiet label where `list`'s
/// column headings were; the gauge stays on the printed table.
#[test]
fn a_row_carries_its_edge_and_no_gauge() {
    let mut running = task(62, "Write the release notes", "work", "M", 13.5, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:30:00Z");
    running["due"] = json!("2026-09-11T17:00:00Z");
    let mut blocked = task(61, "Waiting on legal", "work", "H", 7.0, &[]);
    blocked["blocked"] = json!(true);
    let mut later = task(60, "Book the venue", "work", "L", 2.0, &[]);
    later["due"] = json!("2026-09-11T17:00:00Z");
    let text = all_text(&draw(&app_of(vec![running, blocked, later]), 100, 12));
    let row = |needle: &str| text.lines().find(|l| l.contains(needle)).unwrap();
    assert!(row("release notes").ends_with("▶ 30m"), "{text}");
    assert!(row("legal").ends_with("blocked"), "{text}");
    assert!(row("venue").ends_with("tomorrow 17:00"), "{text}");
    assert!(
        !text.chars().any(|c| matches!(c, '▁' | '▂' | '▃' | '▄')),
        "{text}"
    );
    assert!(text.contains("TASKS") && !text.contains("DUE"), "{text}");
}

/// Rule 8 on the header: the filter that was asked, and the facts the reader
/// cannot count at a glance — not `4/4`.
#[test]
fn the_header_names_the_filter_and_what_the_set_holds() {
    let mut late = task(63, "Renew the certificate", "infra", "H", 18.1, &[]);
    late["due"] = json!("2026-09-08T00:00:00Z");
    let mut running = task(62, "Write notes", "work", "M", 3.0, &[]);
    running["status"] = json!("active");
    let head = line_at(&draw(&app_of(vec![late, running]), 100, 12), 0);
    for needle in ["pick", "@working", "2 tasks", "1 overdue", "#62 running"] {
        assert!(head.contains(needle), "{needle:?} missing: {head}");
    }
    assert!(!head.contains("2/2"), "{head}");
}

/// The query sits on the header line with how much it kept, so the list does
/// not move when a search opens, and an empty result says so in words.
#[test]
fn the_query_and_the_match_count_are_drawn_on_the_header() {
    let mut a = app();
    search(&mut a, "api");
    let buf = draw(&a, 100, 12);
    let head = line_at(&buf, 0);
    assert!(
        head.contains("/ api") && head.contains("3 of 4 match"),
        "{head}"
    );
    assert!(line_at(&buf, 3).contains("42") || all_text(&buf).contains("47"));
    typed(&mut a, "zz");
    let text = all_text(&draw(&a, 100, 12));
    assert!(text.contains("0 of 4 match"), "{text}");
    assert!(text.contains("Nothing matches"), "{text}");
}

/// Every candidate is drawn with the fields that tell tasks apart, and the key
/// bar says what Enter and `s` do.
#[test]
fn every_candidate_is_drawn_with_the_fields_that_tell_them_apart() {
    let text = all_text(&draw(&app(), 100, 12));
    for needle in [
        "42",
        "Ship the v1 JSON API freeze",
        // The selected row's context: the columns the other rows leave out.
        "work.tasqx",
        "+release +api",
        "11.8",
        "55",
        "Draft README quickstart",
        "enter read",
        "s start",
    ] {
        assert!(text.contains(needle), "{needle:?} missing from:\n{text}");
    }
}

/// The key bar is the bottom row in every mode, drawn from that mode's table.
#[test]
fn the_key_bar_is_the_bottom_row_in_every_mode() {
    let mut a = app();
    let last = |a: &App| line_at(&draw(a, 100, 24), 23);
    assert!(
        last(&a).contains("leave") && last(&a).contains("start"),
        "{}",
        last(&a)
    );
    a.on_key(press(KeyCode::Char('/')));
    assert!(
        last(&a).contains("done") && !last(&a).contains("leave"),
        "{}",
        last(&a)
    );
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    a.set_detail(42, Ok(task(42, "Ship", "w", "H", 11.8, &[])));
    assert!(
        last(&a).contains("back") && last(&a).contains("start"),
        "{}",
        last(&a)
    );
}

/// Enter shows `show`'s card for the task: the same rail and rows `tasqx show`
/// prints (D122), rendered at the screen's width less its one-cell lead and
/// one-cell margin — to the cell. A card drawn one cell wider or narrower is
/// caught: the fixtures put a fact exactly on the edge where `show` stops
/// pairing two facts on a line, and the loop asserts that edge is really
/// there, so the test cannot go vacuous by the fixture drifting off it.
#[test]
fn the_card_is_shows_card() {
    let card_at = |t: &Value, cols: usize| -> Vec<String> {
        let ctx = Ctx::new(theme::load("nord", None), caps()).with_cols(cols);
        render::task_detail(&ctx, t, now())
            .lines()
            .map(|l| {
                tui::painted_line(l)
                    .spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    };
    let (mut narrower, mut wider) = (false, false);
    for len in 40..70 {
        let tag = "t".repeat(len);
        let t = task(42, "Ship", "work.tasqx", "H", 11.8, &[tag.as_str()]);
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.set_detail(42, Ok(t.clone()));
        let buf = draw(&a, 100, 24);
        let want = card_at(&t, 98);
        for (i, l) in want.iter().enumerate() {
            let got: String = line_at(&buf, i as u16).chars().skip(1).collect();
            assert_eq!(&got, l, "tag of {len}, line {i}");
        }
        narrower |= card_at(&t, 97) != want;
        wider |= card_at(&t, 99) != want;
    }
    assert!(
        narrower && wider,
        "no fixture sits on the pairing edge, so a one-cell drift would pass"
    );
    assert!(
        all_text(&draw(&app_with_card(), 100, 24)).contains("▌"),
        "no rail"
    );

    // A task that is gone by the time the key arrives says so on the card.
    let mut a = app_with_card();
    a.set_detail(42, Err("#42 is gone".into()));
    assert!(all_text(&draw(&a, 100, 24)).contains("#42 is gone"));
}

fn app_with_card() -> App {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(42, Ok(task(42, "Ship", "w", "H", 11.8, &[])));
    a
}

/// A card longer than the screen scrolls, and the bar says where the reader is.
#[test]
fn a_long_card_scrolls_and_says_where_it_is() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..40)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    a.set_detail(42, Ok(t));
    a.observe(100, 12);
    let top = all_text(&draw(&a, 100, 12));
    assert!(top.contains("1–10 of"), "{top}");
    a.on_key(press(KeyCode::Char('j')));
    let next = line_at(&draw(&a, 100, 12), 11);
    assert!(next.contains("2–11 of"), "{next}");
    a.on_key(press(KeyCode::Char('G')));
    a.on_key(press(KeyCode::Char('j')));
    let end = line_at(&draw(&a, 100, 12), 11);
    let total: usize = end.rsplit(' ').next().unwrap().parse().unwrap();
    assert!(
        end.contains(&format!("of {total}")) && end.contains(&format!("–{total}")),
        "{end}"
    );
}

/// The marker tracks the cursor through a search, and marks one row.
#[test]
fn the_marker_sits_on_the_highlighted_task() {
    let mut a = app();
    let before = all_text(&draw(&a, 100, 12));
    assert!(
        before
            .lines()
            .any(|l| l.starts_with(" ▸") && l.contains("Ship")),
        "{before}"
    );
    a.on_key(press(KeyCode::Down));
    search(&mut a, "api");
    let after = all_text(&draw(&a, 100, 12));
    assert!(
        after
            .lines()
            .any(|l| l.starts_with(" ▸") && l.contains("Publish")),
        "{after}"
    );
    assert_eq!(
        after.lines().filter(|l| l.starts_with(" ▸")).count(),
        1,
        "{after}"
    );
}

/// The row under the cursor is emphasised by more than a glyph: its title is
/// bold, which survives `NO_COLOR` and `mono`, where the accent colour does
/// not (rule 4's reader, D76's "only what you act on is emphasized").
#[test]
fn the_cursor_row_title_is_bold_under_no_color_and_mono() {
    let nc = Caps {
        depth: ColorDepth::None,
        ansi: true,
        unicode: true,
    };
    for (caps, theme) in [(nc, "nord"), (caps(), "mono")] {
        let buf = draw(&app_with(app_tasks(), caps, theme), 100, 12);
        let (y, x) = find(&buf, "Ship");
        assert!(
            buf[(x, y)].modifier.contains(Modifier::BOLD),
            "{theme} {caps:?}"
        );
        let (y, x) = find(&buf, "Publish");
        assert!(
            !buf[(x, y)].modifier.contains(Modifier::BOLD),
            "{theme}: every row bold"
        );
    }
}

fn app_tasks() -> Vec<Value> {
    vec![
        task(
            42,
            "Ship the v1 JSON API freeze",
            "work.tasqx",
            "H",
            11.8,
            &[],
        ),
        task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]),
    ]
}

fn find(buf: &Buffer, needle: &str) -> (u16, u16) {
    let first = needle.chars().next().unwrap().to_string();
    for y in 0..buf.area().height {
        let line = line_at(buf, y);
        if let Some(pos) = line.find(needle) {
            let cells = line[..pos].chars().count() as u16;
            assert_eq!(buf[(cells, y)].symbol(), first);
            return (y, cells);
        }
    }
    panic!("{needle} not drawn");
}

/// #205: the running task is marked apart from the cursor, on whichever row
/// it is — and (rule 4) without Unicode its mark is `*`, never the `>` the
/// cursor draws there, which was two meanings on one glyph on the terminal
/// with no colour left to tell them apart.
#[test]
fn the_running_task_is_marked_independently_of_the_cursor() {
    let mut running = task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:00:00Z");
    let tasks = vec![
        task(42, "Ship the freeze", "work.tasqx", "H", 11.8, &[]),
        running,
    ];
    let text = all_text(&draw(&app_of(tasks.clone()), 100, 12));
    let r42 = text.lines().find(|l| l.contains("Ship")).unwrap();
    let r43 = text.lines().find(|l| l.contains("Publish")).unwrap();
    assert!(r43.contains('▶'), "{r43:?}");
    assert!(!r42.contains('▶'), "{r42:?}");

    let text = all_text(&draw(&app_with(tasks, ascii(), "nord"), 100, 12));
    let r43 = text.lines().find(|l| l.contains("Publish")).unwrap();
    assert!(r43.contains('*') && !r43.contains('>'), "{r43:?}");
}

/// Without Unicode every glyph degrades: no cursor triangle, no rail glyphs,
/// no gauge, no caret — and no rule, because there is no rule at all (rule 7).
#[test]
fn a_non_unicode_terminal_gets_ascii_glyphs_and_no_rule_anywhere() {
    let mut a = app_with(app_tasks(), ascii(), "nord");
    let text = all_text(&draw(&a, 100, 12));
    for glyph in ['▸', '─', '▊', '▏', '▶', '▄', '▁', '·'] {
        assert!(
            !text.contains(glyph),
            "{glyph} leaked into ASCII mode:\n{text}"
        );
    }
    assert!(
        text.lines()
            .any(|l| l.starts_with(" > ") && l.contains("Ship")),
        "{text}"
    );
    a.on_key(press(KeyCode::Char('/')));
    let head = line_at(&draw(&a, 100, 12), 0);
    assert!(head.contains("/ _"), "no ASCII caret: {head}");
    let unicode = all_text(&draw(&app(), 100, 12));
    assert!(!unicode.contains('─'), "a rule is drawn:\n{unicode}");
}

/// An over-wide title gives way with an ellipsis and its edge stays whole
/// (D312): the deadline is never what is cut.
#[test]
fn an_over_wide_title_is_cut_with_an_ellipsis_before_its_edge() {
    let long = "VH-STD-001 ratificatie: Owner invullen, D39 STS-vraag, effective date (RC 28-7) and then some more words";
    let mut t = task(
        9,
        long,
        "qore-architecture",
        "H",
        18.5,
        &["pr-55", "vh-std"],
    );
    t["due"] = json!("2026-09-11T17:00:00Z");
    let other = task(8, "Second", "qore-architecture", "L", 1.0, &[]);
    let mut a = app_of(vec![other, t]);
    // The long one unselected, so it is the one-line row.
    a.on_key(press(KeyCode::Char('k')));
    for w in [60u16, 80, 140] {
        let text = all_text(&draw(&a, w, 12));
        let row = text.lines().find(|l| l.contains("VH-STD")).unwrap();
        if render::width(long) > w as usize - 25 {
            assert!(row.contains('…'), "{w}: {row:?}");
        }
        assert!(row.ends_with("tomorrow 17:00"), "{w}: {row:?}");
    }
}

/// #202's other half: a long project runs into TAGS with no separator.
#[test]
fn an_over_wide_project_is_truncated_with_a_visible_gap_before_tags() {
    let a = app_of(vec![task(
        9,
        "short title",
        "qore-architecture",
        "H",
        18.5,
        &["pr-55"],
    )]);
    let text = all_text(&draw(&a, 200, 12));
    let row = text.lines().find(|l| l.contains("short title")).unwrap();
    assert!(!row.contains("qore-architecture+pr-55"), "{row:?}");
}

/// pick draws no project headings, and a search matches on the project, so
/// the selected row's context names it once the list spans more than one
/// project (D312); a list of one project says nothing it already says.
#[test]
fn the_selected_row_names_its_project_when_the_list_spans_several() {
    let long = "VH-STD-001 ratificatie: Owner invullen, D39 STS-vraag, effective date (RC 28-7)";
    let one = app_of(vec![
        task(9, long, "qore-arch", "H", 18.5, &["vh-std"]),
        task(8, "Second", "qore-arch", "L", 1.0, &[]),
    ]);
    let text = all_text(&draw(&one, 80, 12));
    assert!(!text.contains("qore-arch"), "{text}");
    let two = app_of(vec![
        task(9, long, "qore-arch", "H", 18.5, &["vh-std"]),
        task(8, "Second", "home", "L", 1.0, &[]),
    ]);
    let text = all_text(&draw(&two, 80, 12));
    let context = text.lines().find(|l| l.contains("qore-arch")).unwrap();
    assert!(context.trim_start().starts_with("18.5  ·  "), "{text}");
    assert!(
        !text.contains("home"),
        "an unselected row named its project:\n{text}"
    );
}

/// At 60 columns (D120) every line is FITTED rather than clipped by the frame:
/// the test backend clips whatever overruns it, so the check is that each line
/// ends on something whole — a row on a whole column, the header on a whole
/// fact, the bar on a whole hint.
#[test]
fn at_sixty_columns_every_line_is_fitted_not_clipped() {
    let mut late = task(
        63,
        "Renew the TLS certificate for api.example.dev",
        "infra",
        "H",
        18.1,
        &["ops"],
    );
    late["due"] = json!("2026-09-08T00:00:00Z");
    let mut soon = task(
        64,
        "Ship the v2 pricing page",
        "website",
        "H",
        18.2,
        &["launch"],
    );
    soon["due"] = json!("2026-09-10T17:00:00Z");
    let mut running = task(65, "Write notes", "work", "M", 3.0, &[]);
    running["status"] = json!("active");
    running["active_since"] = json!("2026-09-10T11:00:00Z");
    let mut blocked = task(66, "Waiting", "work", "L", 1.0, &[]);
    blocked["blocked"] = json!(true);
    let mut a = app_of(vec![late, soon, running, blocked]);
    a.observe(60, 20);
    let buf = draw(&a, 60, 20);

    // Every row inside the frame with its edge whole (D312): a clip by the
    // frame would cut `! overdue` or `today 17:00` mid-word.
    for y in 3..19 {
        assert!(
            render::width(&line_at(&buf, y)) <= 59,
            "{}",
            line_at(&buf, y)
        );
    }
    let text = all_text(&buf);
    let row = |needle: &str| text.lines().find(|l| l.contains(needle)).unwrap();
    assert!(row("#63").ends_with("! overdue"), "{text}");
    assert!(row("#64").ends_with("today 17:00"), "{text}");
    assert!(row("#65").ends_with("▶ 1h"), "{text}");
    assert!(row("#66").ends_with("blocked"), "{text}");
    let labels = line_at(&buf, 2);
    assert!(labels.ends_with("by urgency"), "{labels}");
    // The header: facts drop from the right until the line fits (rule 9), so
    // it ends on a whole one.
    let head = line_at(&buf, 0);
    let last = head.rsplit(" · ").next().unwrap();
    assert!(
        ["1 overdue", "1 due today", "#65 running", "1 blocked"].contains(&last),
        "the header was clipped mid-fact: {head}"
    );
    assert!(head.contains("1 overdue"), "{head}");
    // The bar: hints are taken whole or not at all.
    let bar = line_at(&buf, 19);
    assert!(bar.ends_with("leave"), "{bar}");
}

/// The same property through the REAL render on a terminal too short for the
/// list: the marker scrolls into view, and `s` names the task it sits on.
/// Twelve rows is the floor a screen lays out at (`tui::FLOOR`), which leaves
/// seven for the list, so ten tasks outgrow it.
#[test]
fn a_list_taller_than_the_terminal_scrolls_the_marker_into_view() {
    let ten = || {
        app_of(
            (0..10)
                .map(|n| {
                    task(
                        60 + n,
                        &format!("Task{n} body"),
                        "w",
                        "M",
                        20.0 - n as f64,
                        &[],
                    )
                })
                .collect(),
        )
    };
    for presses in [0, 4, 7, 9] {
        let mut b = ten();
        b.observe(100, 12);
        for _ in 0..presses {
            b.on_key(press(KeyCode::Down));
        }
        let text = all_text(&draw(&b, 100, 12));
        let expected = format!("Task{presses} ");
        assert!(
            text.lines()
                .any(|l| l.starts_with(" ▸") && l.contains(&expected)),
            "after {presses} Down the marker on {expected} was not drawn:\n{text}"
        );
    }
    let mut a = ten();
    a.observe(100, 12);
    for _ in 0..9 {
        a.on_key(press(KeyCode::Down));
    }
    let text = all_text(&draw(&a, 100, 12));
    assert!(
        text.contains("Task9 ") && !text.contains("Task0 "),
        "{text}"
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: 69 })
    );
}

/// Under the floor every screen draws the same two lines instead of a layout
/// too cramped to read (owner ruling 2026-12-20), and draws them whole.
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    for (w, h) in [(39, 20), (100, 11), (20, 5), (39, 11)] {
        let mut a = app();
        a.observe(w, h);
        let text = all_text(&draw(&a, w, h));
        assert!(text.contains("window too small"), "{w}x{h}:\n{text}");
        assert!(
            text.contains(&format!("{w}x{h} · needs 40x12")),
            "{w}x{h}:\n{text}"
        );
        assert!(
            !text.contains("Ship"),
            "{w}x{h} drew the list under the message"
        );
    }
    let mut a = app();
    a.observe(40, 12);
    assert!(!all_text(&draw(&a, 40, 12)).contains("too small"));
}

/// Painted through the theme it is handed, like every other surface.
#[test]
fn the_screen_is_painted_in_the_theme_it_is_handed() {
    let nord = draw(&app_with(app_tasks(), caps(), "nord"), 100, 12);
    let gruvbox = draw(&app_with(app_tasks(), caps(), "gruvbox"), 100, 12);
    let header = |b: &Buffer| b[(1, 0)].fg;
    assert_eq!(
        Some(header(&nord)),
        rt_style(theme::load("nord", None).role("header"), &caps()).fg
    );
    assert_ne!(
        header(&nord),
        header(&gruvbox),
        "the screen ignored the theme"
    );
}

// ---- found by the adversarial pass -------------------------------------------

/// `s` on a task `task.start` would refuse (done, cancelled, backlog) must not
/// leave the screen to fail: from the dashboard that error ended the whole
/// session. It says why on the key bar's row instead and stays.
#[test]
fn s_on_a_task_that_cannot_start_stays_and_says_why() {
    let mut done = task(70, "Shipped already", "work", "M", 1.0, &[]);
    done["status"] = json!("done");
    let mut a = app_of(vec![done, task(71, "Open", "work", "L", 1.0, &[])]);
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), None, "s left to fail");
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
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: 71 })
    );
}

/// The count on a search header is a number, and a number never gives way
/// (rule 2): at 40 columns the filter goes first and then the query, but
/// `1 of 4 match` stays whole.
#[test]
fn the_search_header_keeps_its_count_whole_on_a_narrow_terminal() {
    let mut a = app();
    search(&mut a, "draft readme quick");
    let head = line_at(&draw(&a, 40, 12), 0);
    assert!(head.contains("1 of 4 match"), "{head}");
    // And under an empty result the query is cut with an ellipsis, not the
    // sentence around it, nor mid-word by the frame.
    typed(&mut a, "zzz");
    let msg = line_at(&draw(&a, 40, 12), 2);
    assert!(msg.contains('…') && msg.ends_with("\"."), "{msg}");
}

/// The card's position is a number too: at 44 columns it must not be cut
/// to `1–10 of 1` by the hints beside it.
#[test]
fn the_card_position_stays_whole_on_a_narrow_terminal() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..8)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    a.set_detail(42, Ok(t));
    a.observe(44, 12);
    let bar = line_at(&draw(&a, 44, 12), 11);
    let total = a.card().len();
    assert!(bar.ends_with(&format!("1–10 of {total}")), "{bar}");
}

/// In the search, Esc keeps the filter, so the empty result may not tell the
/// reader Esc clears it.
#[test]
fn the_empty_result_names_the_key_that_does_it_in_each_mode() {
    let mut a = app();
    search(&mut a, "zzqx");
    let text = all_text(&draw(&a, 100, 12));
    assert!(!text.contains("esc "), "{text}");
    assert!(text.contains("backspace"), "{text}");
    a.on_key(press(KeyCode::Enter));
    let text = all_text(&draw(&a, 100, 12));
    assert!(text.contains("esc   show all 4 tasks"), "{text}");
    assert!(!text.contains("backspace"), "{text}");
}

/// A card is read each time it is opened, so one that failed is tried again
/// and one left open does not go stale behind a list the reader moved on in.
#[test]
fn the_card_is_read_again_each_time_it_opens() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(42, Err("#42 could not be read".into()));
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.wanted(), Some(42), "a failed read is never retried");
}

/// The search bar has no glyph an ASCII terminal cannot draw.
#[test]
fn the_search_bar_degrades_to_ascii() {
    let mut a = app_with(app_tasks(), ascii(), "nord");
    a.on_key(press(KeyCode::Char('/')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(bar.is_ascii(), "{bar}");
}

// ---- found by review round 1 ------------------------------------------------

/// Every mode's bar names the way out at any width the screen draws, down to
/// the floor's 40 columns, where the list's bar used to drop `q` and `esc`
/// whole.
#[test]
fn every_bar_names_the_way_out_at_any_width() {
    for w in 40..=100u16 {
        let mut a = app();
        a.observe(w, 12);
        assert!(line_at(&draw(&a, w, 12), 11).contains("q "), "list at {w}");
        a.on_key(press(KeyCode::Char('/')));
        assert!(
            line_at(&draw(&a, w, 12), 11).contains("enter"),
            "search at {w}"
        );
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        a.set_detail(42, Ok(task(42, "Ship", "w", "H", 11.8, &[])));
        assert!(line_at(&draw(&a, w, 12), 11).contains("esc"), "card at {w}");
    }
}

/// Below `list`'s floors a row overflows; the frame must not cut it mid-word.
/// It is cut to the width with an ellipsis, as every other overlong line is.
#[test]
fn a_row_past_its_floors_is_cut_with_an_ellipsis() {
    let a = app();
    let buf = draw(&a, 40, 12);
    for y in 2..7 {
        let l = line_at(&buf, y);
        assert!(
            l.chars().count() < 40 || l.ends_with('…'),
            "line {y} was clipped by the frame: {l:?}"
        );
    }
}

/// The refusal sentence degrades like every other glyph on the screen.
#[test]
fn the_s_refusal_is_ascii_without_unicode() {
    let mut done = task(70, "Shipped already", "work", "M", 1.0, &[]);
    done["status"] = json!("done");
    let mut a = app_with(vec![done], ascii(), "nord");
    a.on_key(press(KeyCode::Char('s')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(bar.contains("#70") && bar.is_ascii(), "{bar}");
}

/// With nothing listed, the bar names only keys that still do something
/// (D62): no enter, no `s`, no moving.
#[test]
fn an_empty_list_bar_names_only_live_keys() {
    let mut a = app();
    search(&mut a, "zzqx");
    a.on_key(press(KeyCode::Enter));
    let bar = line_at(&draw(&a, 100, 12), 11);
    for dead in ["enter", "s start", "j/k", "g/G"] {
        assert!(
            !bar.contains(dead),
            "{dead:?} offered with nothing listed: {bar}"
        );
    }
    assert!(bar.contains("esc") && bar.contains("q "), "{bar}");
    // The search line's own bar, with nothing matching, drops its move keys.
    a.on_key(press(KeyCode::Char('/')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(!bar.contains("move"), "{bar}");
}

/// `q` leaves `pick`: to the shell, or back to the dashboard it was opened
/// from. Its word on the bar must be true in both.
#[test]
fn q_is_called_what_it_does_from_either_door() {
    // Found by what the bar prints, since Esc shares `q`'s row when there is
    // no search to clear (`q / esc`).
    for table in [LIST_KEYS, LIST_FILTERED_KEYS, LIST_EMPTY_KEYS] {
        let q = table
            .iter()
            .filter_map(|k| k.footer.as_ref())
            .find(|h| h.keys == "q")
            .expect("every list table names q");
        assert_eq!(q.word, "leave");
    }
}

// ---- found by review round 2 ------------------------------------------------

/// The §5 sample in DESIGN.md says it was captured from the binary; its key
/// bar must be the one the screen draws from its own table in that state (a
/// search kept, 88 columns), or the doc is describing a screen that is gone.
///
/// It reads §5 and stops at the next `## ` heading, rather than compiling the
/// whole spec into the test binary (task #62).
#[test]
fn the_design_sample_shows_the_bar_the_screen_draws() {
    use std::io::BufRead;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../DESIGN.md");
    let file = std::fs::File::open(path).expect("DESIGN.md at the workspace root");
    let section: String = std::io::BufReader::new(file)
        .lines()
        .map(|l| l.expect("DESIGN.md is UTF-8"))
        .skip_while(|l| !l.starts_with("## 5. "))
        .enumerate()
        .take_while(|(i, l)| *i == 0 || !l.starts_with("## "))
        .map(|(_, l)| l + "\n")
        .collect();
    let sample = section
        .split("**10 — Task browser")
        .nth(1)
        .and_then(|s| s.split("```console").nth(1))
        .and_then(|s| s.split("```").next())
        .expect("DESIGN.md §5 has the task browser sample");
    let bar = sample
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap()
        .trim_end();
    let mut a = app();
    search(&mut a, "api");
    a.on_key(press(KeyCode::Enter));
    a.observe(88, 12);
    assert_eq!(line_at(&draw(&a, 88, 12), 11), bar);
}

/// A card that fits the screen has nothing to scroll: the bar names only
/// `s` and the way back (D62: only live keys).
#[test]
fn a_card_that_fits_offers_no_scrolling_keys() {
    let a = app_with_card();
    let bar = line_at(&draw(&a, 100, 24), 23);
    for dead in ["scroll", "page", "ends"] {
        assert!(
            !bar.contains(dead),
            "{dead:?} offered on a card that fits: {bar}"
        );
    }
    assert!(bar.contains("s start") && bar.contains("esc back"), "{bar}");
}

/// With no search kept, Esc leaves, so the bar may not call it `clear`.
#[test]
fn esc_is_not_called_clear_when_there_is_nothing_to_clear() {
    let mut a = app();
    let bar = line_at(&draw(&a, 100, 24), 23);
    assert!(!bar.contains("esc clear"), "{bar}");
    search(&mut a, "api");
    a.on_key(press(KeyCode::Enter));
    let bar = line_at(&draw(&a, 100, 24), 23);
    assert!(bar.contains("esc clear"), "{bar}");
}

// ---- found by review round 3 ------------------------------------------------

/// At the narrowest width the screen draws, the bar keeps the keys that DO
/// something over the ones that only look: the way out, then `s`, then the
/// rest. It used to drop `s start` at 40 columns and keep `enter read`.
#[test]
fn a_narrow_bar_keeps_the_key_with_an_effect() {
    let mut a = app();
    a.observe(40, 12);
    let bar = line_at(&draw(&a, 40, 12), 11);
    assert!(bar.contains("s start"), "{bar}");
    assert!(bar.contains("q leave"), "{bar}");
    assert!(
        !bar.contains("enter read"),
        "a looking key outranked s: {bar}"
    );
}

/// D302: at 60 columns the bar keeps how to move and how to see every key,
/// ahead of `/ search`, which the help still names.
#[test]
fn a_sixty_column_bar_keeps_moving_ahead_of_search() {
    let mut a = app();
    a.observe(60, 20);
    let bar = line_at(&draw(&a, 60, 20), 19);
    assert!(bar.contains("j/k move"), "{bar}");
    assert!(bar.contains("? keys"), "{bar}");
    assert!(bar.contains("q leave"), "{bar}");
    let at = |h: &str| bar.find(h);
    assert!(
        at("/ search").is_none() || at("j/k move") < at("/ search"),
        "{bar}"
    );
}

/// A card longer than the screen says which key scrolls it, at every width it
/// draws: the position alone (`1–22 of 86`) says there is more and not how to
/// reach it.
#[test]
fn a_scrolling_card_always_says_what_scrolls_it() {
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..40)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    for w in [40u16, 60, 100] {
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.set_detail(42, Ok(t.clone()));
        a.observe(w, 12);
        let bar = line_at(&draw(&a, w, 12), 11);
        assert!(bar.contains("j/k scroll"), "at {w}: {bar}");
        assert!(bar.contains("esc back"), "at {w}: {bar}");
    }
}

/// #36: the card is painted once per (task, rev, width), not on every frame.
/// A draw asks for it up to four times (scroll limit, key table, position,
/// body), and each ask used to run `render::task_detail` again. The same
/// `Rc` back is the proof it was not rebuilt; a new rev, a new width, or a
/// re-read through `set_detail` each build it afresh, and the new card is the
/// one drawn.
#[test]
fn the_card_is_built_once_per_task_rev_and_width() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["_rev"] = json!(3);
    a.set_detail(42, Ok(t.clone()));
    let first = a.card();
    draw(&a, 100, 24);
    a.observe(100, 24);
    assert!(
        std::rc::Rc::ptr_eq(&first, &a.card()),
        "a redraw at the same width rebuilt the card"
    );

    a.observe(80, 24);
    let narrower = a.card();
    assert!(
        !std::rc::Rc::ptr_eq(&first, &narrower),
        "a resize kept the old card"
    );
    assert!(all_text(&draw(&a, 80, 24)).contains("rev"));

    t["_rev"] = json!(4);
    t["title"] = json!("Ship it twice");
    a.set_detail(42, Ok(t));
    assert!(
        !std::rc::Rc::ptr_eq(&narrower, &a.card()),
        "a re-read kept the old card"
    );
    assert!(
        all_text(&draw(&a, 80, 24)).contains("Ship it twice"),
        "the card drawn is not the one the store sent last"
    );
}

/// #36: the summary walks every candidate, so it is built once per width; a
/// resize rebuilds it, and what is drawn matches a screen that never had a
/// cache.
#[test]
fn the_list_is_laid_out_once_per_width() {
    let a = app();
    let before = all_text(&draw(&a, 100, 24));
    assert_eq!(all_text(&draw(&a, 100, 24)), before);
    let narrow = all_text(&draw(&a, 60, 24));
    assert_eq!(
        narrow,
        all_text(&draw(&app(), 60, 24)),
        "a resize kept the wide fit"
    );
    assert_eq!(all_text(&draw(&a, 100, 24)), before);
}

/// D301: under slate the list sits on the canvas, the cursor row on the mint
/// band from edge to edge, and the key bar on its strip; under nord nothing
/// is painted, as before.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
    let mut a = app();
    a.theme = theme::load("slate", None);
    let buf = draw(&a, 80, 24);
    let y = (0..24)
        .find(|&y| line_at(&buf, y).contains('\u{25b8}'))
        .expect("a cursor row");
    crate::tui::testing::assert_slate_ground(&buf, y, 0..80, 23);
    let nord = draw(&app(), 80, 24);
    assert_eq!(nord[(0, y)].bg, Color::Reset);
    assert_eq!(nord[(0, 23)].bg, Color::Reset);
}

/// D302: `?` opens the help over the list, the card or the chooser, and
/// closing it acts on nothing behind it: the cursor, the kept search and the
/// card are as they were, and the `s` that closed it started nothing.
#[test]
fn closing_the_help_restores_the_screen_behind_it() {
    let mut a = app();
    search(&mut a, "a");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Char('j')));
    let before = (a.mode(), a.cursor(), a.ls.query.clone());
    for close in [
        KeyCode::Char('s'),
        KeyCode::Enter,
        KeyCode::Char('q'),
        KeyCode::Esc,
    ] {
        assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
        assert!(a.help_open());
        let text = all_text(&draw(&a, 80, 24));
        assert!(
            text.contains("tasqx keys") && text.contains("IN THE LIST"),
            "{text}"
        );
        assert_eq!(
            a.on_key(press(close)),
            None,
            "{close:?} acted behind the help"
        );
        assert!(!a.help_open());
        assert_eq!(
            (a.mode(), a.cursor(), a.ls.query.clone()),
            before,
            "{close:?}"
        );
    }
    // From the card, the help comes back to the card.
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Char('?')));
    assert!(a.help_open());
    a.on_key(press(KeyCode::Char('x')));
    assert_eq!(a.mode(), Mode::Detail);
    // In the search, `?` is a letter of the query.
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    a.on_key(press(KeyCode::Char('?')));
    assert!(!a.help_open() && a.ls.query == "?");
}

/// The help tells the two meanings of the keys a reader carries in from the
/// dashboard apart, and in the chooser it says Enter launches.
#[test]
fn the_help_says_what_enter_and_s_do_here() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('?')));
    let text = all_text(&draw(&a, 120, 36));
    let s = LIST_KEYS.iter().find(|k| k.keys == "s").unwrap();
    assert!(
        text.contains(s.help) && text.contains("never starts it"),
        "{text}"
    );
    let mut c = app().choosing(None);
    c.on_key(press(KeyCode::Char('?')));
    let text = all_text(&draw(&c, 120, 36));
    assert!(
        text.contains("work") && text.contains("launches the agent"),
        "{text}"
    );
}

/// D301, D302: the help is a screen like the others, so under slate it sits on
/// the canvas and its strip on the key ground, scrolling or not.
#[test]
fn under_slate_the_help_sits_on_the_canvas_and_its_strip() {
    for (w, h) in [(80u16, 24u16), (120, 40)] {
        let mut a = app();
        a.theme = theme::load("slate", None);
        a.on_key(press(KeyCode::Char('?')));
        let buf = draw(&a, w, h);
        crate::tui::testing::assert_slate_ground(&buf, 0, 0..0, h - 1);
    }
}

// ---- D312: the selected task's room, and the running clock (#65, #71) ------

const FERRY: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// The study's harbor queue at 12:00 UTC (pick's own `now()` is a different
/// day): the ferry task due today 17:00 with a two-hour estimate, and with
/// `running` its timer going since 11:48 after five hours of earlier runs.
fn harbor(running: bool, caps: Caps) -> App {
    let mut late = task(
        38,
        "Correct Sunday departures at East Pier",
        "harbor",
        "H",
        15.3,
        &[],
    );
    late["due"] = json!("2026-09-15T12:00:00Z");
    let mut ferry = task(42, FERRY, "harbor", "H", 13.5, &["mobile", "offline"]);
    ferry["due"] = json!("2026-09-16T17:00:00Z");
    ferry["estimate"] = json!("PT2H");
    if running {
        ferry["status"] = json!("active");
        ferry["active_since"] = json!("2026-09-16T11:48:00Z");
        ferry["tracked"] = json!("PT5H12M");
    }
    let rows = vec![
        late,
        task(51, "Recheck transfer times at North Quay", "harbor", "H", 14.4, &[]),
        ferry,
        task(37, "Add a route key to the pocket map", "harbor", "M", 12.6, &[]),
        task(
            53,
            "Check ferry fares against the ticket office, the kiosk, the harbor website and the night boat's own price list",
            "harbor",
            "M",
            9.9,
            &[],
        ),
    ];
    let ctx = Ctx::new(theme::load("slate", None), caps);
    App::new(
        rows.into_iter().map(Row::new).collect(),
        &ctx,
        "@working",
        "2026-09-16T12:00:00Z".parse().unwrap(),
    )
}

/// The list's lines: the frame less its header (which names the running
/// task too) and the blank line under it.
fn lines_at(app: &mut App, w: u16, h: u16) -> Vec<String> {
    app.observe(w, h);
    all_text(&draw(app, w, h))
        .lines()
        .skip(2)
        .map(str::to_string)
        .collect()
}

/// #65 in pick: at all three reference sizes the selected ferry task shows
/// every word of its title and the whole `today 17:00`, then one context line
/// with priority, urgency, estimate and tags; an unselected long title stays
/// on one line, cut with an ellipsis.
#[test]
fn the_selected_task_shows_its_whole_title_deadline_and_context() {
    for (w, h) in [(120, 36), (80, 24), (60, 20)] {
        let mut a = harbor(false, caps());
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        let text = lines_at(&mut a, w, h);
        let at = text
            .iter()
            .position(|l| l.contains("#42"))
            .unwrap_or_else(|| panic!("{w}x{h}: no ferry row:\n{}", text.join("\n")));
        assert!(text[at].contains('▸'), "{w}x{h}: {}", text[at]);
        assert!(text[at].ends_with("today 17:00"), "{w}x{h}: {}", text[at]);
        let col = text[at].chars().position(|c| c == 'K').unwrap();
        let mut words = String::new();
        let mut next = at;
        for line in &text[at..] {
            let rest: String = line.chars().skip(col).collect();
            if rest.starts_with("13.5  ") {
                break;
            }
            words.push_str(rest.trim_end_matches("today 17:00").trim());
            words.push(' ');
            next += 1;
        }
        assert_eq!(words.trim(), FERRY, "{w}x{h}:\n{}", text.join("\n"));
        assert!(
            text[next].trim_start().starts_with("13.5  ·  2h"),
            "{w}x{h}: {}",
            text[next]
        );
        assert!(
            text.iter()
                .any(|l| l.contains("#53") && l.contains('…') && !l.contains("price list")),
            "{w}x{h}:\n{}",
            text.join("\n")
        );
        assert!(
            text.iter()
                .any(|l| l.contains("#38") && l.ends_with("! overdue")),
            "{w}x{h}:\n{}",
            text.join("\n")
        );
    }
}

/// #71 in pick: the running row carries its marker and THIS run's clock — 12
/// minutes since 11:48, not the five hours tracked before — on its own row
/// wherever the cursor is, and selected it keeps its deadline and estimate.
#[test]
fn the_running_clock_is_this_runs_and_stays_with_its_task() {
    for down in 0..4 {
        let mut a = harbor(true, caps());
        for _ in 0..down {
            a.on_key(press(KeyCode::Char('j')));
        }
        let text = lines_at(&mut a, 120, 36);
        let ferry: Vec<&String> = text.iter().filter(|l| l.contains("#42")).collect();
        assert_eq!(ferry.len(), 1, "{}", text.join("\n"));
        assert!(
            ferry[0].ends_with("▶ 12m"),
            "cursor {down}:\n{}",
            text.join("\n")
        );
        assert!(
            !text.iter().any(|l| l.contains("5h")),
            "cursor {down}: the tracked total is not this run's clock:\n{}",
            text.join("\n")
        );
        assert_eq!(
            text.iter().filter(|l| l.contains('▸')).count(),
            1,
            "{}",
            text.join("\n")
        );
    }
    let mut a = harbor(true, caps());
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Char('j')));
    let text = lines_at(&mut a, 120, 36);
    assert!(
        text.iter().any(|l| l
            .trim_start()
            .starts_with("Running 12m  ·  since 11:48 UTC  ·  due today 17:00  ·  2h")),
        "{}",
        text.join("\n")
    );
}

/// #71 in monochrome: clock, overdue word and cursor are three shapes.
#[test]
fn running_overdue_and_the_cursor_differ_without_colour() {
    let mut a = harbor(true, Caps::PLAIN);
    a.on_key(press(KeyCode::Char('j')));
    let text = lines_at(&mut a, 80, 24);
    let line = |id: &str| text.iter().find(|l| l.contains(id)).unwrap().clone();
    assert!(line("#42").ends_with("* 12m"), "{}", line("#42"));
    assert!(line("#38").ends_with("! overdue"), "{}", line("#38"));
    assert!(
        line("#51").trim_start().starts_with("> #51"),
        "{}",
        line("#51")
    );
}

/// The `#id` of every task row drawn between the label and the key bar.
fn drawn_ids(buf: &Buffer) -> Vec<i64> {
    (3..buf.area().height.saturating_sub(2))
        .filter_map(|y| {
            let line = line_at(buf, y);
            let rest = line.trim_start().trim_start_matches("▸ ");
            let digits: String = rest
                .strip_prefix('#')?
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        })
        .collect()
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

/// Review round 1: pick read the clock once, on entry, so a run started at
/// 11:48 still said 12m after any number of keys. Every redraw measures the
/// run again from its `active_since`, at the one instant that frame is
/// drawn at.
#[test]
fn the_running_clock_moves_on_from_active_since_at_every_redraw() {
    let mut a = harbor(true, caps());
    a.observe(120, 36);
    assert!(all_text(&draw(&a, 120, 36)).contains("▶ 12m"));
    a.retime("2026-09-16T12:05:00Z".parse().unwrap());
    a.on_key(press(KeyCode::Char('j')));
    let text = all_text(&draw(&a, 120, 36));
    assert!(text.contains("▶ 17m"), "{text}");
    assert!(!text.contains("12m"), "{text}");
    // Hours later the row still ends on its last cell.
    a.retime("2026-09-16T15:30:00Z".parse().unwrap());
    a.on_key(press(KeyCode::Char('k')));
    let buf = draw(&a, 120, 36);
    let ferry = (3..36)
        .map(|y| line_at(&buf, y))
        .find(|l| l.contains("#42"))
        .unwrap();
    assert!(ferry.ends_with("▶ 3h42"), "{ferry:?}");
    assert_eq!(ferry.chars().count(), 119, "{ferry:?}");
}

/// Review round 1: under a query the list is ranked by how well each task
/// matches, so the heading says that rather than `by urgency`.
#[test]
fn the_heading_says_by_match_while_a_query_ranks_the_list() {
    let mut a = app();
    let heading = |a: &App| line_at(&draw(a, 100, 24), 2);
    assert!(heading(&a).ends_with("by urgency"), "{}", heading(&a));
    search(&mut a, "api");
    assert!(heading(&a).ends_with("by match"), "{}", heading(&a));
    a.on_key(press(KeyCode::Enter));
    assert!(heading(&a).ends_with("by match"), "{}", heading(&a));
    a.on_key(press(KeyCode::Esc));
    assert!(heading(&a).ends_with("by urgency"), "{}", heading(&a));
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

// ---- D320: typing, applied, launching ----------------------------------------

/// Typing and applied are told apart in words and by the caret, so a frame
/// without any colour still says which one it is (task #70).
#[test]
fn an_applied_filter_says_so_and_carries_no_caret() {
    for w in [56, 80, 120] {
        let mut a = app();
        search(&mut a, "api");
        let head = line_at(&draw(&a, w, 16), 0);
        assert!(head.contains("/ api▏   3 of 4 match"), "{head}");
        assert!(!head.contains("applied"), "{head}");
        a.on_key(press(KeyCode::Enter));
        let head = line_at(&draw(&a, w, 16), 0);
        assert!(
            head.contains("/ api   filter applied · 3 of 4"),
            "{w}: {head}"
        );
        assert!(!head.contains('▏'), "{head}");
        // `/` edits the same query, from its end.
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "x");
        assert_eq!(a.ls.query, "apix");
    }
}

/// The header keeps the row's margin cell at the right, however long the
/// query: the count does not touch the window's edge.
#[test]
fn the_search_header_leaves_the_right_margin_clear() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    for _ in 0..60 {
        typed(&mut a, "a");
        for applied in [false, true] {
            if applied {
                a.on_key(press(KeyCode::Enter));
            }
            for w in [40, 56] {
                let head = line_at(&draw(&a, w, 16), 0);
                assert!(render::width(&head) < w as usize, "{w}: {head}");
                assert!(head.contains("of 4"), "{w}: {head}");
            }
        }
        a.on_key(press(KeyCode::Char('/')));
    }
}

/// A query too long for the row gives up its head, never the state word.
#[test]
fn a_long_applied_query_keeps_its_state_and_its_count() {
    let mut a = app();
    search(&mut a, "draft readme quickstart");
    a.on_key(press(KeyCode::Enter));
    let head = line_at(&draw(&a, 40, 12), 0);
    assert!(head.contains("applied · 1 of 4"), "{head}");
    assert!(head.contains('…'), "{head}");
}

/// Spaces alone filter nothing, so leaving the search on them applies no
/// filter and leaves Esc nothing to clear.
#[test]
fn a_blank_query_is_not_an_applied_filter() {
    let mut a = app();
    search(&mut a, "  ");
    a.on_key(press(KeyCode::Enter));
    let head = line_at(&draw(&a, 80, 24), 0);
    assert!(
        !head.contains("applied") && head.contains("4 tasks"),
        "{head}"
    );
    assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Cancel));
}

/// A search that matched nothing can be taken back: the candidate the reader
/// was on returns, by Backspace, by Ctrl+W and by Ctrl+U, not the first row.
#[test]
fn leaving_a_zero_match_query_restores_the_same_task() {
    let edits: [(&str, KeyEvent, usize); 3] = [
        ("apiq", press(KeyCode::Backspace), 3),
        ("api zzz", ctrl('w'), 3),
        ("api zzz", ctrl('u'), 4),
    ];
    for (query, key, kept) in edits {
        let mut a = app();
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.selected().map(|r| r.short_id), Some(47));
        search(&mut a, query);
        assert!(a.selected().is_none(), "{query:?} still selects a task");
        a.on_key(key);
        assert_eq!(ids(&a).len(), kept, "{query:?}");
        assert_eq!(a.selected().map(|r| r.short_id), Some(47), "{query:?}");
    }
    // A match moved to, or kept with Enter, is the reader's task from then on.
    for choose in [KeyCode::Down, KeyCode::Enter] {
        let mut a = app();
        a.on_key(press(KeyCode::End));
        search(&mut a, "api");
        a.on_key(press(choose));
        let id = a.selected().unwrap().short_id;
        a.on_key(press(KeyCode::Char('/')));
        a.on_key(ctrl('u'));
        assert_eq!(a.selected().map(|r| r.short_id), Some(id), "{choose:?}");
    }
    // Applied and then cleared with Esc, the same as Ctrl+U.
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    search(&mut a, "zzqx");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
}

/// With no match there is no task to act on: not by Enter, not by `s`, in
/// either screen, typing or applied.
#[test]
fn a_zero_match_query_opens_and_starts_nothing() {
    for choose in [false, true] {
        let mut a = app();
        if choose {
            a = a.choosing(Some(47));
        }
        search(&mut a, "zzqx");
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
        assert_eq!(a.mode(), Mode::List);
        assert_eq!(a.wanted(), None);
    }
}

/// The empty result shows the text as typed and every key that recovers.
#[test]
fn a_zero_match_query_is_quoted_with_the_keys_that_recover() {
    let mut a = app();
    search(&mut a, "c:\\zz");
    for w in [40, 56, 80, 120] {
        let text = all_text(&draw(&a, w, 16));
        for needle in [
            "Nothing matches \"c:\\zz\".",
            "backspace   edit the search",
            "ctrl-w      remove a word",
            "ctrl-u      show all 4 tasks",
        ] {
            assert!(text.contains(needle), "{w}: {needle:?} missing:\n{text}");
        }
    }
    a.on_key(press(KeyCode::Enter));
    let text = all_text(&draw(&a, 56, 16));
    assert!(text.contains("/     edit the search"), "{text}");
    assert!(text.contains("esc   show all 4 tasks"), "{text}");
}

/// Two screens, one layout, two meanings of Enter: the chooser names the
/// launch above its rows and on its strip, the picker reads (task #72).
#[test]
fn the_chooser_says_launch_before_the_key_and_the_picker_says_read() {
    for w in [56, 80, 120] {
        let screen = |a: &App| {
            let buf = draw(a, w, 16);
            (line_at(&buf, 0), line_at(&buf, 2), line_at(&buf, 15))
        };
        let mut pick = app();
        let mut work = app().choosing(Some(47));
        for kept in [false, true] {
            if kept {
                for a in [&mut pick, &mut work] {
                    search(a, "api");
                    a.on_key(press(KeyCode::Enter));
                }
            }
            let (name, label, strip) = screen(&pick);
            assert!(name.starts_with(" pick"), "{name}");
            assert!(label.starts_with(" TASKS"), "{label}");
            assert!(strip.contains("enter read"), "{w}: {strip}");
            assert!(!strip.contains("launch"), "{strip}");
            let (name, label, strip) = screen(&work);
            assert!(name.starts_with(" work"), "{name}");
            assert!(label.starts_with(" CHOOSE A TASK TO LAUNCH"), "{label}");
            assert!(strip.contains("enter launch"), "{w}: {strip}");
            if kept {
                for s in [screen(&pick).2, strip] {
                    assert!(s.contains("esc clear"), "{w}: {s}");
                }
            }
        }
        // Typing, Enter does neither yet, and the strip says so.
        work.on_key(press(KeyCode::Char('/')));
        let (_, label, strip) = screen(&work);
        assert!(label.starts_with(" CHOOSE A TASK TO LAUNCH"), "{label}");
        assert!(strip.contains("enter done"), "{strip}");
        assert!(!strip.contains("launch"), "{strip}");
    }
}

/// In the chooser Enter ends the search first; only the next one launches,
/// and it launches the task on the marked row.
#[test]
fn enter_in_the_choosers_search_launches_nothing_yet() {
    let mut a = app().choosing(Some(47));
    search(&mut a, "api");
    a.on_key(press(KeyCode::Up));
    let id = a.selected().unwrap().short_id;
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    let text = all_text(&draw(&a, 56, 16));
    assert!(text.contains(&format!("▸ #{id}")), "{text}");
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        Some(Action::Start { short_id: id })
    );
}

// ---- found by the review of D320 --------------------------------------------

/// A query is measured in the cells ratatui draws (D312's rule): a lam-alef
/// pair is two there and one to `unicode-width`, so a long Arabic query hid the
/// state and the count, or panicked while it was being cut. Neither state may
/// lose its caret, its words or its count, whatever is typed.
#[test]
fn a_query_in_any_script_keeps_the_caret_the_state_and_the_count() {
    for piece in ["لا", "中文", "é", "a", "👩‍🚀"] {
        for n in [1, 9, 19, 20, 27, 28, 33, 60] {
            let query = piece.repeat(n);
            let mut a = app();
            search(&mut a, &query);
            for w in [40, 56, 80] {
                let kept = a.matches().len();
                let what = format!("{piece:?} x {n} at {w}");
                let text = all_text(&draw(&a, w, 16));
                let head = text.lines().next().unwrap();
                assert!(head.contains('▏'), "{what}: {head}");
                assert!(
                    head.ends_with(&format!("{kept} of 4 match")),
                    "{what}: {head}"
                );
                let mut b = app();
                search(&mut b, &query);
                b.on_key(press(KeyCode::Enter));
                let text = all_text(&draw(&b, w, 16));
                let head = text.lines().next().unwrap();
                assert!(
                    head.ends_with(&format!("applied · {kept} of 4")),
                    "{what}: {head}"
                );
                if kept == 0 {
                    let said = text.lines().nth(2).unwrap();
                    assert!(said.ends_with("\"."), "{what}: {said}");
                    assert!(text.contains("esc   show all 4 tasks"), "{what}: {text}");
                }
            }
        }
    }
}

/// Down to the smallest window a screen draws in (D285), an applied filter
/// shows the key that clears it, beside what acts and the way out.
#[test]
fn an_applied_filter_names_its_way_out_at_every_width() {
    for w in 40..=120 {
        for choose in [false, true] {
            for query in ["api", "zzqx"] {
                let mut a = app();
                if choose {
                    a = a.choosing(None);
                }
                a.observe(w, 12);
                search(&mut a, query);
                a.on_key(press(KeyCode::Enter));
                let bar = line_at(&draw(&a, w, 12), 11);
                let acts = match (query, choose) {
                    ("zzqx", _) => "esc clear",
                    (_, true) => "enter launch",
                    (_, false) => "s start",
                };
                for hint in ["esc clear", acts, "q leave"] {
                    assert!(bar.contains(hint), "{w} {query}: no {hint:?}: {bar}");
                }
            }
        }
    }
}

/// Windows reports AltGr as Ctrl+Alt, so a character that needs it is text in
/// the search (task #168), while plain Ctrl chords stay chords and the list
/// takes neither for a command.
#[test]
fn an_altgr_character_types_and_a_ctrl_chord_does_not() {
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    let mut a = app();
    search(&mut a, "a");
    for c in ['@', '\\', '{', '}', '[', ']', '|', '€', 'ś'] {
        a.on_key(KeyEvent::new(KeyCode::Char(c), altgr));
    }
    assert_eq!(a.ls.query, "a@\\{}[]|€ś");
    a.on_key(ctrl('x'));
    assert_eq!(
        a.ls.query, "a@\\{}[]|€ś",
        "a control chord typed its letter"
    );
    a.on_key(ctrl('u'));
    assert_eq!(a.ls.query, "");
    assert_eq!(a.on_key(ctrl('c')), Some(Action::Cancel));
    let mut a = app();
    assert_eq!(a.on_key(KeyEvent::new(KeyCode::Char('s'), altgr)), None);
}
