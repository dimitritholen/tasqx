//! `watch`'s frames, judged by the bytes they write: a small terminal here
//! takes them one glyph at a time and says what was on screen in between.

use super::*;
use crate::theme::{self, Caps, ColorDepth};
use ratatui::buffer::CellWidth;
use serde_json::json;
use std::cell::RefCell;
use std::sync::mpsc;
use unicode_segmentation::UnicodeSegmentation;

/// A cell: its glyph (`""` behind a wide one) and the SGR it was drawn in.
type Cell = (String, String);

/// The part of a terminal `paint` speaks to. Anything it does not know is a
/// panic, so a new sequence cannot slip past the assertions below.
struct Screen {
    w: usize,
    h: usize,
    cells: Vec<Vec<Cell>>,
    x: usize,
    y: usize,
    sgr: String,
    autowrap: bool,
    /// Whether a line ever ran past the right edge with automatic wrap on.
    wrapped: bool,
}

impl Screen {
    fn new(w: usize, h: usize) -> Self {
        Screen {
            w,
            h,
            cells: vec![vec![(" ".into(), String::new()); w]; h],
            x: 0,
            y: 0,
            sgr: String::new(),
            autowrap: true,
            wrapped: false,
        }
    }

    /// The window dragged to another size: kept where it still fits, blank
    /// where it is new, as the alternate screen does it.
    fn resize(&mut self, w: usize, h: usize) {
        let blank = (" ".to_string(), String::new());
        for row in &mut self.cells {
            row.resize(w, blank.clone());
        }
        self.cells.resize(h, vec![blank; w]);
        (self.w, self.h) = (w, h);
    }

    /// Draw `bytes`, calling `seen` after every glyph and every sequence.
    fn feed(&mut self, bytes: &str, mut seen: impl FnMut(&Screen)) {
        let mut rest = bytes;
        while !rest.is_empty() {
            if let Some(seq) = rest.strip_prefix("\x1b[") {
                let end = seq
                    .find(|c: char| ('@'..='~').contains(&c))
                    .expect("a whole CSI");
                self.csi(&seq[..end], &seq[end..=end]);
                rest = &seq[end + 1..];
            } else {
                let g = rest.graphemes(true).next().unwrap();
                self.put(g);
                rest = &rest[g.len()..];
            }
            seen(self);
        }
    }

    fn csi(&mut self, args: &str, end: &str) {
        let blank = (" ".to_string(), self.sgr.clone());
        match (args, end) {
            ("?2026", "h" | "l") => {}
            ("?7", _) => self.autowrap = end == "h",
            (_, "m") => self.sgr = args.to_string(),
            ("", "H") => (self.x, self.y) = (0, 0),
            (at, "H") => {
                let (y, x) = at.split_once(';').expect("row;column");
                self.y = (y.parse::<usize>().unwrap() - 1).min(self.h - 1);
                self.x = (x.parse::<usize>().unwrap() - 1).min(self.w - 1);
            }
            ("", "K") => {
                let x = self.x.min(self.w - 1);
                self.cells[self.y][x..].fill(blank);
            }
            ("", "J") => {
                let x = self.x.min(self.w - 1);
                self.cells[self.y][x..].fill(blank.clone());
                for row in &mut self.cells[self.y + 1..] {
                    row.fill(blank.clone());
                }
            }
            ("2", "J") => {
                for row in &mut self.cells {
                    row.fill(blank.clone());
                }
            }
            _ => panic!("the frame wrote ESC[{args}{end}, which this does not draw"),
        }
    }

    fn put(&mut self, g: &str) {
        if g == "\n" || g == "\r\n" {
            self.x = 0;
            if self.y + 1 == self.h {
                self.cells.remove(0);
                self.cells
                    .push(vec![(" ".into(), self.sgr.clone()); self.w]);
            } else {
                self.y += 1;
            }
            return;
        }
        let n = usize::from(g.cell_width());
        if self.x + n > self.w {
            if self.autowrap {
                self.wrapped = true;
                self.put("\n");
            } else {
                self.x = self.w - n;
            }
        }
        self.cells[self.y][self.x] = (g.to_string(), self.sgr.clone());
        for i in 1..n {
            self.cells[self.y][self.x + i] = (String::new(), self.sgr.clone());
        }
        self.x += n;
    }

    fn lines(&self) -> Vec<String> {
        self.cells
            .iter()
            .map(|r| {
                let s: String = r.iter().map(|c| c.0.as_str()).collect();
                s.trim_end().to_string()
            })
            .collect()
    }

    fn text(&self) -> String {
        self.lines().join("\n")
    }
}

const NOW: &str = "2026-09-16T09:00:00Z";

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn slate() -> Ctx {
    Ctx::new(
        theme::builtin("slate").unwrap(),
        Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    )
}

/// `n` tasks, hottest first, with titles longer than a side pane.
fn queue(n: i64) -> Value {
    let tasks: Vec<Value> = (1..=n)
        .map(|id| {
            json!({
                "short_id": id, "urgency": (n - id) as f64, "priority": "M",
                "title": format!("task {id} keeps the last ferry timetable available offline 東京"),
                "project": "harbor", "due": "2026-09-18T17:00:00Z",
                "tags": ["mobile", "offline"], "status": "pending"
            })
        })
        .collect();
    json!({ "count": n, "total": n, "next_offset": Value::Null, "tasks": tasks })
}

fn view(result: Value) -> View {
    View {
        filter: "@working".into(),
        result,
        note: None,
        read: at(NOW),
        lost: false,
    }
}

const SIZES: [(u16, u16); 9] = [
    (120, 36),
    (80, 24),
    (56, 16),
    (40, 12),
    (30, 9),
    (17, 6),
    (8, 3),
    (2, 2),
    (1, 1),
];

/// Task #32: a frame homes the cursor, writes each line and clears what is
/// left of it, and clears below, inside synchronized output. It never clears
/// the screen first, which is the blank frame a reader saw on every push.
#[test]
fn a_frame_writes_over_the_last_one_and_never_clears_the_screen() {
    for size in SIZES {
        let f = frame(&slate(), &view(queue(44)), at(NOW), size);
        assert!(f.starts_with("\x1b[?2026h\x1b[?7l\x1b[H"), "{size:?}");
        assert!(f.ends_with("\x1b[?7h\x1b[?2026l"), "{size:?}");
        assert!(!f.contains("\x1b[2J"), "{size:?}: a clear per frame");
        assert!(!f.contains('\n'), "{size:?}: a newline can scroll");
        assert_eq!(f.matches("\x1b[J").count(), 1, "{size:?}");
        let lines = 1 + f.matches(";1H").count();
        assert_eq!(f.matches("\x1b[K").count(), lines, "{size:?}");
        assert!(lines <= size.1.into(), "{size:?}: {lines} lines");
    }
}

/// The proof there is no flicker: played one glyph at a time, a second frame
/// never shows a cell that is in neither the frame before it nor the one it is
/// drawing. That holds on a terminal that ignores synchronized output too.
#[test]
fn no_cell_is_ever_blank_between_two_frames() {
    let ctx = slate();
    let mut fewer = queue(44);
    fewer["tasks"].as_array_mut().unwrap().remove(1);
    let mut noted = view(queue(44));
    noted.note = Some("3 events dropped".into());
    let mut lost = view(queue(44));
    lost.lost = true;
    let frames = [
        view(queue(44)),
        view(fewer),
        noted,
        lost,
        view(queue(3)),
        view(queue(0)),
        view(queue(44)),
    ];
    for (w, h) in SIZES {
        let mut screen = Screen::new(w.into(), h.into());
        screen.feed(&frame(&ctx, &frames[0], at(NOW), (w, h)), |_| {});
        for (n, v) in frames.iter().enumerate().skip(1) {
            let bytes = frame(&ctx, v, at(NOW), (w, h));
            let old = screen.cells.clone();
            let mut done = Screen::new(w.into(), h.into());
            done.feed(&bytes, |_| {});
            screen.feed(&bytes, |s| {
                for (y, row) in s.cells.iter().enumerate() {
                    for (x, c) in row.iter().enumerate() {
                        assert!(
                            *c == old[y][x] || *c == done.cells[y][x],
                            "{w}x{h} frame {n}: ({x},{y}) showed {c:?} on the way from {:?} \
                             to {:?}",
                            old[y][x],
                            done.cells[y][x]
                        );
                    }
                }
            });
            assert_eq!(screen.cells, done.cells, "{w}x{h} frame {n}: left-overs");
        }
    }
}

/// A script of window sizes for [`follow`]: each tick reads the next, and the
/// terminal goes away after the last.
fn run_sizes(ctx: &Ctx, v: View, sizes: &[(u16, u16)]) -> (Vec<String>, Screen) {
    let (tx, rx) = mpsc::channel();
    let screen = RefCell::new(Screen::new(sizes[0].0.into(), sizes[0].1.into()));
    let mut wrote = Vec::new();
    let mut tx = Some(tx);
    let mut n = 0;
    let end = follow(
        ctx,
        v,
        &rx,
        || {
            let s = sizes[n.min(sizes.len() - 1)];
            n += 1;
            if n >= sizes.len() {
                tx = None;
            }
            screen.borrow_mut().resize(s.0.into(), s.1.into());
            s
        },
        || at(NOW),
        |bytes| {
            screen.borrow_mut().feed(bytes, |_| {});
            wrote.push(bytes.to_string());
            true
        },
    );
    assert_eq!(end, Ok(()));
    (wrote, screen.into_inner())
}

/// Task #32: the width was read once, at start-up, so a narrowed pane folded
/// every row and the frame outgrew the window (#206 again). No push arrives
/// here: the window changing is enough.
#[test]
fn a_window_that_changes_size_is_drawn_again_at_that_size() {
    let (wrote, screen) = run_sizes(
        &slate(),
        view(queue(44)),
        &[(120, 36), (56, 16), (100, 30), (48, 12)],
    );
    assert_eq!(wrote.len(), 4, "one frame per size");
    assert!(!screen.wrapped);
    let mut fresh = Screen::new(48, 12);
    fresh.feed(
        &frame(&slate(), &view(queue(44)), at(NOW), (48, 12)),
        |_| {},
    );
    assert_eq!(screen.cells, fresh.cells, "\n{}", screen.text());
    let text = screen.text();
    assert!(text.contains("task 1 "), "the hottest row is on: {text}");
}

/// The table still fits at every width a pane narrows to: laid out for that
/// width, not cut off at it.
#[test]
fn a_narrowed_pane_cuts_titles_with_an_ellipsis() {
    let (_, screen) = run_sizes(&slate(), view(queue(44)), &[(120, 36), (56, 16)]);
    let row = screen
        .lines()
        .into_iter()
        .find(|l| l.contains("task 1 "))
        .expect("the hottest row");
    assert!(row.contains('…'), "{row}");
}

/// A window dragged narrower after its size was read, before the frame lands:
/// no line folds and nothing scrolls, so the next look puts it right.
#[test]
fn a_frame_for_a_wider_window_neither_folds_nor_scrolls() {
    let ctx = slate();
    let late = frame(&ctx, &view(queue(44)), at(NOW), (120, 36));
    let mut screen = Screen::new(50, 10);
    screen.feed(&late, |_| {});
    assert!(!screen.wrapped);
    let first = screen.lines()[0].clone();
    let mut whole = Screen::new(120, 36);
    whole.feed(&late, |_| {});
    assert!(
        whole.lines()[0].starts_with(first.trim_end_matches(|c: char| !c.is_ascii()))
            || first.chars().take(20).eq(whole.lines()[0].chars().take(20)),
        "the top line scrolled away: {first}"
    );
}

/// Nothing changed, nothing written: a pane left open is still.
#[test]
fn a_look_that_finds_nothing_new_writes_nothing() {
    let (wrote, _) = run_sizes(&slate(), view(queue(5)), &[(80, 24); 6]);
    assert_eq!(wrote.len(), 1);
}

/// Pushes that arrive together are one frame, of the last answer.
#[test]
fn a_burst_of_pushes_is_drawn_once() {
    let (tx, rx) = mpsc::channel();
    for n in 2..=40 {
        tx.send(Update::Queue {
            result: queue(n),
            note: None,
        })
        .unwrap();
    }
    drop(tx);
    let mut wrote = Vec::new();
    follow(
        &slate(),
        view(queue(1)),
        &rx,
        || (80, 24),
        || at(NOW),
        |b| {
            wrote.push(b.to_string());
            true
        },
    )
    .unwrap();
    assert_eq!(wrote.len(), 2, "the first paint and the burst");
    assert!(wrote[1].contains("40 tasks"), "{}", wrote[1]);
}

/// The reader going away and the daemon refusing both end the loop.
#[test]
fn the_loop_ends_with_its_terminal_or_with_a_refusal() {
    let (tx, rx) = mpsc::channel();
    let gone = follow(
        &slate(),
        view(queue(1)),
        &rx,
        || (80, 24),
        || at(NOW),
        |_| false,
    );
    assert_eq!(gone, Ok(()));
    tx.send(Update::Refused("daemon error: no".into())).unwrap();
    let refused = follow(
        &slate(),
        view(queue(1)),
        &rx,
        || (80, 24),
        || at(NOW),
        |_| true,
    );
    assert_eq!(refused, Err("daemon error: no".into()));
}

/// The colours a terminal is sent are the ones its depth has: 24-bit, the
/// 256-colour index, and for the first 16 the basic codes.
#[test]
fn a_style_is_one_sequence_that_starts_from_nothing() {
    let s = Style::default()
        .fg(Color::Rgb(1, 2, 3))
        .bg(Color::Rgb(4, 5, 6));
    assert_eq!(
        sgr(s.add_modifier(Modifier::BOLD)),
        "\x1b[0;1;38;2;1;2;3;48;2;4;5;6m"
    );
    let s = Style::default()
        .fg(Color::Indexed(12))
        .bg(Color::Indexed(3));
    assert_eq!(sgr(s), "\x1b[0;94;43m");
    let s = Style::default()
        .fg(Color::Indexed(200))
        .bg(Color::Indexed(9));
    assert_eq!(sgr(s), "\x1b[0;38;5;200;101m");
    assert_eq!(sgr(Style::default().fg(Color::Reset)), "\x1b[0m");
}

/// The screen one frame leaves at `w` x `h`.
fn drawn(ctx: &Ctx, v: &View, w: u16, h: u16) -> Vec<String> {
    let mut s = Screen::new(w.into(), h.into());
    s.feed(&frame(ctx, v, at(NOW), (w, h)), |_| {});
    s.lines()
}

/// Four tasks, one for each thing the right edge can say.
fn harbor() -> Value {
    let task = |id: i64, title: &str, more: Value| {
        let mut t = json!({
            "short_id": id, "urgency": (50 - id) as f64, "priority": "H", "title": title,
            "project": "harbor", "tags": ["mobile"], "status": "pending"
        });
        t.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        t
    };
    let tasks = json!([
        task(
            38,
            "Correct Sunday departures at East Pier",
            json!({ "due": "2026-09-14T00:00:00Z" })
        ),
        task(
            41,
            "Recheck transfer times at North Quay",
            json!({ "status": "active", "active_since": "2026-09-16T08:48:00Z" })
        ),
        task(
            42,
            "Keep the last ferry timetable available offline when the harbor connection drops",
            json!({ "due": "2026-09-16T17:00:00Z" })
        ),
        task(
            47,
            "Check ferry fares against the ticket office",
            json!({ "blocked": true })
        ),
    ]);
    json!({ "count": 4, "total": 4, "next_offset": Value::Null, "tasks": tasks })
}

/// Task #73: the frame says what is watched, that it is live, and the order,
/// and each row keeps its ID and title and spends the right edge on the one
/// thing that is exceptional about it. No row carries a cursor.
#[test]
fn the_queue_says_its_scope_its_state_and_its_order() {
    for (w, h) in [(56, 16), (80, 24), (120, 36)] {
        let lines = drawn(&slate(), &view(harbor()), w, h);
        let all = lines.join("\n");
        assert!(lines[0].starts_with(" watch   @working   4 tasks"), "{all}");
        assert!(lines[0].ends_with(" live"), "{all}");
        assert_eq!(lines[1], "", "{all}");
        assert!(lines[2].starts_with(" TASKS "), "{all}");
        assert!(lines[2].ends_with(" by urgency"), "{all}");
        for (row, id, title, edge) in [
            (3, "#38 H ", "Correct Sunday departures", "! overdue"),
            (4, "#41 H ", "Recheck transfer times", "▶ 12m"),
            (5, "#42 H ", "Keep the last ferry time", "today 17:00"),
            (6, "#47 H ", "Check ferry fares", "blocked"),
        ] {
            let l = &lines[row];
            assert!(l.starts_with(&format!("   {id}{title}")), "{all}");
            assert!(l.ends_with(&format!("  {edge}")), "{all}");
        }
        assert!(
            !all.contains('▸'),
            "a cursor on a screen with no keys: {all}"
        );
        assert!(
            lines[usize::from(h) - 1].starts_with(" ctrl-c stop"),
            "{all}"
        );
        assert_eq!(lines[usize::from(h) - 2], "", "nothing is hidden: {all}");
    }
}

/// Task #73: a queue longer than the window says which part of it is on
/// screen, on a line of its own between the last row and the way out.
#[test]
fn a_queue_past_the_fold_says_how_much_of_it_shows() {
    for (w, h, last) in [(56u16, 16u16, 11), (80, 24, 19), (120, 36, 31)] {
        let lines = drawn(&slate(), &view(queue(44)), w, h);
        let all = lines.join("\n");
        let h = usize::from(h);
        assert!(lines[h - 3].contains(&format!("#{last} ")), "{all}");
        assert_eq!(lines[h - 2], format!(" 1–{last} of 44"), "{all}");
        assert!(lines[h - 1].starts_with(" ctrl-c stop"), "{all}");
        assert!(lines[0].contains("44 tasks"), "{all}");
    }
    // A page the engine cut (D110) is a part of the whole, not the whole.
    let mut cut = queue(100);
    cut["total"] = json!(192);
    let lines = drawn(&slate(), &view(cut), 80, 24);
    assert_eq!(lines[22], " 1–19 of 192");
}

/// A side pane is short: chrome goes before the last task does, and the way
/// out stays until there is one line left.
#[test]
fn a_short_pane_drops_chrome_before_tasks() {
    for h in 1..=8u16 {
        let lines = drawn(&slate(), &view(queue(44)), 56, h);
        let all = lines.join("\n");
        assert!(all.contains("#1 "), "{h} rows: {all}");
        assert_eq!(
            lines[usize::from(h) - 1].contains("ctrl-c stop"),
            h > 1,
            "{all}"
        );
        assert_eq!(all.contains(" of 44"), h > 1, "{h} rows: {all}");
    }
}

/// A lost daemon and a dropped push are said in words on the line above the
/// keys, the range stays, and the header stops claiming to be live.
#[test]
fn a_view_that_is_not_live_says_so_and_from_when_it_is() {
    let mut v = view(queue(44));
    v.lost = true;
    let lines = drawn(&slate(), &v, 80, 24);
    assert!(lines[0].ends_with(" reconnecting…"), "{}", lines[0]);
    assert_eq!(
        lines[22],
        " 1–19 of 44   connection lost; tasks as of 09:00 UTC"
    );
    let mut v = view(queue(3));
    v.note = Some("3 event(s) dropped while this view was not keeping up".into());
    let lines = drawn(&slate(), &v, 56, 16);
    assert_eq!(
        lines[14],
        " 3 event(s) dropped while this view was not keeping up"
    );
}

/// An empty answer names the question, so it is not read as an empty store.
#[test]
fn an_empty_queue_names_the_filter() {
    let mut v = view(queue(0));
    v.filter = "project:atlas".into();
    let all = drawn(&slate(), &v, 80, 24).join("\n");
    assert!(all.contains("No tasks match project:atlas."), "{all}");
    assert!(all.contains("ctrl-c stop"), "{all}");
}

/// Without Unicode every glyph has an ASCII spelling, and without colour the
/// words still carry the state.
#[test]
fn an_ascii_terminal_gets_ascii() {
    let mut ctx = slate();
    ctx.caps.unicode = false;
    ctx.caps.depth = ColorDepth::None;
    let mut v = view(harbor());
    v.lost = true;
    for v in [&v, &view(harbor())] {
        for line in drawn(&ctx, v, 56, 16) {
            assert!(line.is_ascii(), "{line}");
        }
    }
    let mut long = harbor();
    long["total"] = json!(9);
    assert!(drawn(&ctx, &view(long), 56, 16)[14].contains("1-4 of 9"));
}

/// The clock of a running task moves without a push, and that is the only
/// thing that makes a quiet pane write.
#[test]
fn a_running_clock_moves_without_a_push() {
    let (tx, rx) = mpsc::channel();
    let mut tx = Some(tx);
    let times = ["09:00:00", "09:00:30", "09:01:00"];
    let mut n = 0;
    let mut wrote = Vec::new();
    follow(
        &slate(),
        view(harbor()),
        &rx,
        || (80, 24),
        || {
            let t = at(&format!("2026-09-16T{}Z", times[n.min(2)]));
            n += 1;
            if n > 2 {
                tx = None;
            }
            t
        },
        |b| {
            wrote.push(b.to_string());
            true
        },
    )
    .unwrap();
    assert_eq!(wrote.len(), 2, "12m, then 13m");
    assert!(wrote[0].contains("▶ 12m") && wrote[1].contains("▶ 13m"));
}

/// The ground is the theme's from edge to edge, the strip on its own band.
#[test]
fn slate_paints_the_whole_window() {
    let mut s = Screen::new(56, 16);
    s.feed(&frame(&slate(), &view(harbor()), at(NOW), (56, 16)), |_| {});
    for (y, row) in s.cells.iter().enumerate() {
        let bg = if y == 15 {
            "48;2;29;44;55"
        } else {
            "48;2;16;27;34"
        };
        for (x, (_, sgr)) in row.iter().enumerate() {
            assert!(sgr.contains(bg), "({x},{y}) is drawn in {sgr:?}");
        }
    }
}
