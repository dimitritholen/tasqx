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
        // Half a wide glyph cannot stay: writing over one half blanks the
        // other, as a real terminal does.
        let (row, end) = (&mut self.cells[self.y], self.x + n);
        if row[self.x].0.is_empty() {
            row[self.x - 1].0 = " ".into();
        }
        if end < self.w && row[end].0.is_empty() {
            row[end].0 = " ".into();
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

/// [`super::frame`]'s bytes.
fn frame(ctx: &Ctx, v: &View, now: Timestamp, size: (u16, u16)) -> String {
    super::frame(ctx, v, now, size).0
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
        dropped: 0,
        told: false,
        read: Some(at(NOW)),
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
        // A window with no cell to spare fills its lines and clears nothing.
        let spare = size.0 >= 5;
        assert_eq!(f.matches("\x1b[J").count(), usize::from(spare), "{size:?}");
        let lines = 1 + f.matches(";1H").count();
        let clears = if spare { lines } else { 0 };
        assert_eq!(f.matches("\x1b[K").count(), clears, "{size:?}");
        assert!(lines <= size.1.into(), "{size:?}: {lines} lines");
    }
}

/// What a terminal that ignores synchronized output shows: played one glyph at
/// a time, a second frame only ever holds cells of the frame before it and of
/// the one it is drawing, with one exception. The half of a wide glyph that
/// was not written over yet is blank until the next glyph lands. Nothing
/// else is blanked, and no part of the screen is cleared first.
#[test]
fn between_two_frames_only_half_a_wide_glyph_is_ever_blanked() {
    let ctx = slate();
    let mut fewer = queue(44);
    fewer["tasks"].as_array_mut().unwrap().remove(1);
    let mut noted = view(queue(44));
    noted.dropped = 3;
    // The wide glyphs' cells taken over by narrow ones, and the other way
    // round.
    let renamed = |title: &str| {
        let mut q = queue(44);
        for t in q["tasks"].as_array_mut().unwrap() {
            t["title"] = json!(title);
        }
        view(q)
    };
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
        renamed("界Zee, 東京 berth"),
        renamed("abZee, Tokyo berth"),
        renamed("a界ee, 東京 berth"),
        renamed("界Zee, 東京 berth"),
    ];
    let mut halves = 0;
    for (w, h) in SIZES {
        let mut screen = Screen::new(w.into(), h.into());
        screen.feed(&frame(&ctx, &frames[0], at(NOW), (w, h)), |_| {});
        for (n, v) in frames.iter().enumerate().skip(1) {
            let bytes = frame(&ctx, v, at(NOW), (w, h));
            let old = screen.cells.clone();
            let mut done = Screen::new(w.into(), h.into());
            done.feed(&bytes, |_| {});
            let mut x_was = usize::MAX;
            screen.feed(&bytes, |s| {
                // A glyph moves the cursor and touches its own row only; a
                // sequence may touch them all.
                let glyph = s.x != x_was && s.x > 0;
                x_was = s.x;
                for (y, row) in s.cells.iter().enumerate() {
                    if glyph && y != s.y {
                        continue;
                    }
                    for (x, c) in row.iter().enumerate() {
                        let wide = old[y][x].0.is_empty()
                            || old[y].get(x + 1).is_some_and(|c| c.0.is_empty());
                        let half = c.0 == " " && wide;
                        halves += usize::from(half && *c != done.cells[y][x]);
                        assert!(
                            *c == old[y][x] || *c == done.cells[y][x] || half,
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
    assert!(halves > 0, "no wide glyph was split, so nothing was shown");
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
            (s, false)
        },
        || at(NOW),
        |bytes| {
            screen.borrow_mut().feed(bytes, |_| {});
            wrote.push(bytes.to_string());
            Ok(true)
        },
    );
    assert_eq!(end, Err(FEED_GONE.into()));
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

/// A window made smaller after its size was read, before the frame lands: no
/// line folds and nothing scrolls. The lines past the last row do land on it,
/// one over the other, and the frame of the next look leaves nothing of them.
#[test]
fn a_frame_for_a_larger_window_neither_folds_nor_scrolls() {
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
    assert!(
        screen.lines()[9].starts_with(" ctrl-c stop"),
        "the last line is the late frame's own last line: {}",
        screen.text()
    );
    let next = frame(&ctx, &view(queue(44)), at(NOW), (50, 10));
    screen.feed(&next, |_| {});
    let mut clean = Screen::new(50, 10);
    clean.feed(&next, |_| {});
    assert_eq!(screen.cells, clean.cells);
}

/// Task #32: a window that shrank and came back between two looks reads the
/// same size and has lost its right half. Being told it moved is enough to
/// draw it again; where nothing tells, a frame that has stood for a while is.
#[test]
fn a_window_that_moved_and_came_back_is_drawn_again() {
    let writes = |moved: [bool; 4], seconds: [i64; 4]| {
        let (tx, rx) = mpsc::channel();
        let (mut tx, mut n, mut wrote) = (Some(tx), 0, Vec::new());
        let _ = follow(
            &slate(),
            view(queue(5)),
            &rx,
            || {
                n += 1;
                if n == 4 {
                    tx = None;
                }
                ((80, 24), moved[n - 1])
            },
            {
                let mut i = 0;
                move || {
                    i += 1;
                    at(NOW) + jiff::SignedDuration::from_secs(seconds[i - 1])
                }
            },
            |b| {
                wrote.push(b.to_string());
                Ok(true)
            },
        );
        wrote.len()
    };
    assert_eq!(writes([false; 4], [0; 4]), 1);
    assert_eq!(writes([false, true, false, false], [0; 4]), 2);
    let n = STANDS;
    assert_eq!(n, if cfg!(windows) { 5 } else { 60 });
    assert_eq!(writes([false; 4], [0, 1, n - 1, n]), 2);
    assert_eq!(writes([false; 4], [0, n, n + 1, 2 * n - 1]), 2);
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
            dropped: 0,
        })
        .unwrap();
    }
    drop(tx);
    let mut wrote = Vec::new();
    let _ = follow(
        &slate(),
        view(queue(1)),
        &rx,
        || ((80, 24), false),
        || at(NOW),
        |b| {
            wrote.push(b.to_string());
            Ok(true)
        },
    );
    assert_eq!(wrote.len(), 2, "the first paint and the burst");
    assert!(wrote[1].contains("40 tasks"), "{}", wrote[1]);
}

/// The reader going away is a clean end. The daemon refusing, a terminal that
/// cannot be written to and a feed that died are errors, each with its own
/// words.
#[test]
fn the_loop_ends_with_its_terminal_its_feed_or_a_refusal() {
    let ends = |update: Option<Update>, write: fn() -> std::io::Result<bool>| {
        let (tx, rx) = mpsc::channel();
        if let Some(u) = update {
            tx.send(u).unwrap();
        }
        drop(tx);
        let look = || ((80, 24), false);
        follow(&slate(), view(queue(1)), &rx, look, || at(NOW), |_| write())
    };
    assert_eq!(ends(None, || Ok(false)), Ok(()));
    let full = ends(None, || Err(std::io::Error::other("disk full")));
    assert_eq!(full, Err("cannot write to stdout: disk full".into()));
    let refused = Update::Refused("daemon error: no".into());
    assert_eq!(
        ends(Some(refused), || Ok(true)),
        Err("daemon error: no".into())
    );
    assert_eq!(ends(None, || Ok(true)), Err(FEED_GONE.into()));
}

/// A push right behind the one that carried the gap took the count with it
/// before any frame had shown it (#249). It is kept, and added to, until one
/// has; a frame of a daemon that is lost does not count, nor does one with no
/// line for it.
#[test]
fn a_dropped_count_is_kept_until_a_frame_has_said_it() {
    // The first bursts arrive in a window of `w` columns, the rest and the
    // last frame in one of 120.
    let last_from = |w: u16, narrow: usize, bursts: Vec<Vec<Update>>| {
        let (tx, rx) = mpsc::channel();
        let (mut tx, mut bursts) = (Some(tx), bursts.into_iter());
        let screen = RefCell::new(Screen::new(w.into(), 24));
        let mut looks = 0;
        let _ = follow(
            &slate(),
            view(queue(3)),
            &rx,
            || {
                match bursts.next() {
                    Some(b) => b
                        .into_iter()
                        .for_each(|u| tx.as_ref().unwrap().send(u).unwrap()),
                    None => tx = None,
                }
                let w = if looks < narrow { w } else { 120 };
                looks += 1;
                screen.borrow_mut().resize(w.into(), 24);
                ((w, 24), false)
            },
            || at(NOW),
            |b| {
                screen.borrow_mut().feed(b, |_| {});
                Ok(true)
            },
        );
        screen.into_inner().text()
    };
    let last = |bursts| last_from(120, 0, bursts);
    let gap = |dropped| Update::Queue {
        result: queue(44),
        dropped,
    };
    let said = last(vec![vec![gap(3), gap(0), gap(2), gap(0)]]);
    assert!(said.contains(" 5 event(s) dropped"), "{said}");
    let lost = last(vec![vec![gap(3), Update::Lost], vec![gap(0)]]);
    assert!(lost.contains(" 3 event(s) dropped"), "{lost}");
    let over = last(vec![vec![gap(3)], vec![gap(0)]]);
    assert!(!over.contains("dropped"), "said once: {over}");
    // Too narrow for the notice beside the range, or for enough of it to
    // read: it is not said yet, and is once the window is wider.
    for w in [10, 24] {
        let wider = last_from(w, 3, vec![vec![gap(3)], vec![gap(0)], vec![gap(0)]]);
        assert!(wider.contains(" 3 event(s) dropped"), "{w}: {wider}");
    }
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

/// A window too narrow for the row's margins gives them up before the ID, and
/// then the `#` before the number: with a task to show, there is always
/// something of it to see.
#[test]
fn the_smallest_window_still_names_a_task() {
    for (w, h, first) in [
        (1, 1, "3"),
        (2, 1, "38"),
        (3, 1, "#38"),
        (4, 2, "#38"),
        (6, 2, "#38"),
        (7, 2, "   #38"),
    ] {
        let lines = drawn(&slate(), &view(harbor()), w, h);
        assert_eq!(lines[0], first, "{w}x{h}");
    }
}

/// A queue over several projects says whose each task is: always at 120
/// columns, and in a narrower window only when no title pays for it. The edge
/// keeps its place, the order stays by urgency, and one project is not
/// repeated on every row.
#[test]
fn a_mixed_queue_names_each_tasks_project_where_there_is_room() {
    let mut mixed = harbor();
    mixed["tasks"][1]["project"] = json!("atlas");
    mixed["tasks"][3]["project"] = Value::Null;
    let wide = drawn(&slate(), &view(mixed.clone()), 120, 36);
    let all = wide.join("\n");
    let col = |l: &str, word: &str| {
        let at = l.rfind(word).unwrap_or_else(|| panic!("{word}: {all}"));
        render::width(&l[..at])
    };
    assert_eq!(col(&wide[3], "harbor"), col(&wide[4], "atlas"), "{all}");
    assert!(wide[3].ends_with("  harbor    ! overdue"), "{all}");
    assert!(wide[4].ends_with("  atlas         ▶ 12m"), "{all}");
    assert!(wide[6].ends_with(&format!("{:14}blocked", "")), "{all}");
    assert!(wide[5].contains("harbor connection drops  "), "{all}");

    // One title needs the whole 80 columns, so nobody's is cut for a label.
    let one = drawn(&slate(), &view(harbor()), 80, 24);
    assert_eq!(drawn(&slate(), &view(mixed.clone()), 80, 24), one);
    mixed["tasks"][2]["title"] = json!("Keep the timetable available offline");
    let short = drawn(&slate(), &view(mixed.clone()), 80, 24);
    assert!(short[4].ends_with("  atlas         ▶ 12m"), "{}", short[4]);
    assert!(!drawn(&slate(), &view(mixed), 56, 16)[4].contains("atlas"));

    assert!(!drawn(&slate(), &view(harbor()), 120, 36)[3].contains("harbor"));
}

/// The project is drawn in the project colour and is a word, so it reads
/// without one. A long name is cut, not the title.
#[test]
fn a_project_label_has_the_project_colour_and_a_bound() {
    let mut mixed = harbor();
    mixed["tasks"][1]["project"] = json!("winter-timetable-2026-north");
    let ctx = slate();
    let mut s = Screen::new(120, 36);
    s.feed(&frame(&ctx, &view(mixed), at(NOW), (120, 36)), |_| {});
    let line = &s.lines()[4];
    assert!(line.contains("  winter-timetabl…  "), "{line}");
    let x = render::width(&line[..line.find("winter").unwrap()]);
    let ground = Surface::of(&ctx.theme, &ctx.caps).canvas;
    let want = sgr(ground.patch(tui::rt_style(ctx.theme.role("project"), &ctx.caps)));
    assert_eq!(format!("\x1b[{}m", s.cells[4][x].1), want);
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
    v.dropped = 3;
    let lines = drawn(&slate(), &v, 100, 16);
    assert_eq!(
        lines[14],
        " 3 event(s) dropped while this view was not keeping up; the repaint is current"
    );
    // Lost before the first answer: nothing was read, so nothing is counted
    // and the store is not called empty.
    let mut v = view(Value::Null);
    (v.lost, v.read) = (true, None);
    let all = drawn(&slate(), &v, 80, 24).join("\n");
    assert!(all.starts_with(" watch   @working "), "{all}");
    assert!(all.contains("reconnecting…"), "{all}");
    assert!(all.contains(" connection lost; no tasks read yet"), "{all}");
    assert!(
        !all.contains("No tasks") && !all.contains("0 tasks"),
        "{all}"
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
        for (w, h) in crate::tui::testing::SIZES {
            assert!(drawn(&ctx, v, w, h).concat().is_ascii(), "{w}x{h}");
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
    let times = ["09:00:56", "09:00:59", "09:01:00"];
    let mut n = 0;
    let mut wrote = Vec::new();
    let _ = follow(
        &slate(),
        view(harbor()),
        &rx,
        || ((80, 24), false),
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
            Ok(true)
        },
    );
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
