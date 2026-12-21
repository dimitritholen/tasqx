//! The memory browser (D121): `tasqx memory list` on a terminal.
//!
//! A list of docs, one line each, with a preview of the one under the cursor:
//! under its title, or in a pane beside the list on a wide screen (D322). `/`
//! filters as you type, with the same ranking `pick` uses; Enter opens the doc
//! full-screen, its source, ID and creation date after its body. The key bar on the bottom row is generated from
//! the table for the mode the screen is in, so it cannot advertise a key the
//! screen does not answer, or hide one it does.
//!
//! Same shape as every screen on the `tui` foundation (D26): a pure [`App`]
//! that folds keys into state and returns whether the key quits, for the caller to
//! carry out, and a [`render`] that decides nothing. The one thing the screen
//! cannot do for itself is read a body from the store, so it asks:
//! [`App::wanted`] names the doc it needs and the caller answers with
//! [`App::set_body`].

use std::collections::HashMap;
use std::rc::Rc;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_segmentation::UnicodeSegmentation;

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::list::{ListState, Mode};
use crate::tui::notes::{fit_units, range, window, Cols, Row, RowInk, Unit};
use crate::tui::task_row::{self, cells};
use crate::tui::{self, fuzzy, line_at, rt_style, Hint, Key};
use tasqx_core::frontmatter;

/// Below this the screen is not drawn and `memory list` prints its table.
pub const MIN_WIDTH: u16 = 48;
pub const MIN_HEIGHT: u16 = 10;
/// Below this width there is no preview pane and the preview opens under the
/// selected title: the list needs about forty cells to tell docs apart, and a
/// pane narrower than that wraps every sentence into a column of fragments.
pub const PREVIEW_MIN_WIDTH: u16 = 96;

/// The bonus a query term earns in each field: the title is what a doc is
/// found by, the project and source say where it belongs, and the start of
/// the body counts at all because memory titles are often slugs.
const TITLE_WEIGHT: i64 = 250;
const PROJECT_WEIGHT: i64 = 50;
const SOURCE_WEIGHT: i64 = 50;
/// A contiguous hit in the source or body scores from this, not from the 1000
/// a subsequence starts at, so any reasonable title hit outranks it. The
/// whole-term bonus a title or project earns is `fuzzy::WHOLE_BONUS`, the one
/// `pick` uses too (D124).
const PROSE_BASE: i64 = 600;

/// One memory doc as the list shows it, sanitised at construction (D19): a
/// title or a body is text an agent wrote, and none of its bytes may reach the
/// terminal as anything but text.
pub struct Doc {
    pub id: String,
    title: String,
    project: String,
    source: String,
    updated: String,
    created: String,
    /// What the doc says first: from the listed preview, then from the whole
    /// body once it is read.
    lead: String,
    /// Lowercased copies of title, project, source and preview, derived from
    /// the sanitised text so a query cannot match bytes the screen never draws.
    fields: [String; 4],
}

impl Doc {
    /// How well this doc matches every one of `terms` (lowercased), or `None`.
    ///
    /// Title and project match as subsequences, `pick`'s rule (D100), so `wac`
    /// still finds "Write API conformance", and a run found whole scores
    /// above the same letters scattered. Source and body match only as a
    /// contiguous run: across 160 characters of prose almost any three
    /// letters occur in order, and on a real store `tui` matched 88 of 90
    /// docs that way.
    fn score(&self, terms: &[&str]) -> Option<i64> {
        let prose = |field: &str, t: &str, weight: i64| {
            field
                .find(t)
                .map(|at| PROSE_BASE - (at as i64).min(PROSE_BASE / 2) + weight)
        };
        let name =
            |field: &str, t: &str, weight: i64| fuzzy::score_name(field, t).map(|s| s + weight);
        let mut total = 0;
        for t in terms {
            let best = [
                name(&self.fields[0], t, TITLE_WEIGHT),
                name(&self.fields[1], t, PROJECT_WEIGHT),
                prose(&self.fields[2], t, SOURCE_WEIGHT),
                prose(&self.fields[3], t, 0),
            ]
            .into_iter()
            .flatten()
            .max()?;
            total += best;
        }
        Some(total)
    }

    /// `updated` (`2d ago`) and `created` (a whole date) arrive spelled: the screen
    /// has no clock of its own, so a redraw cannot disagree with the list the
    /// caller measured.
    pub fn new(
        id: &str,
        title: &str,
        project: Option<&str>,
        source: Option<&str>,
        updated: String,
        created: String,
        preview: &str,
    ) -> Self {
        let title = render::san(title);
        let project = render::san(project.unwrap_or(""));
        let source = render::san(source.unwrap_or(""));
        let lead = lead_of(&render::san_multiline(preview));
        let preview = render::san(preview);
        let fields = [
            title.to_lowercase(),
            project.to_lowercase(),
            source.to_lowercase(),
            preview.to_lowercase(),
        ];
        Doc {
            id: render::san(id),
            title,
            project,
            source,
            updated,
            created,
            lead,
            fields,
        }
    }
}

/// The state of the screen.
pub struct App {
    docs: Vec<Doc>,
    /// Cursor, query, mode and scroll (the first body line shown in the
    /// detail view); `matches` is in the store's newest-first order while
    /// there is no query.
    ls: ListState,
    bodies: HashMap<String, String>,
    /// The one project the list was asked for (`--project`), which the header
    /// names.
    scope: Option<String>,
    unicode: bool,
    /// The last body laid out, by (doc id, width) (#36): a frame wrapped the
    /// same body two or three times (the scroll limit, the position on the key
    /// bar, the draw), and a long doc on every j. One for the pane and one for
    /// the reader, so going from one to the other and back wraps nothing.
    wrapped: [tui::memo::Memo<(String, usize), Vec<DocLine>>; 2],
    /// The help screen `?` opens (D302).
    help: tui::help::State,
}

impl App {
    pub fn new(docs: Vec<Doc>, unicode: bool) -> Self {
        App {
            ls: ListState::new(docs.len()),
            docs,
            bodies: HashMap::new(),
            scope: None,
            unicode,
            wrapped: Default::default(),
            help: tui::help::State::default(),
        }
    }

    /// The list holds only `project`'s docs, so the header says so.
    pub fn scoped(mut self, project: Option<&str>) -> Self {
        self.scope = project.map(render::san);
        self
    }

    /// The terminal's size, re-read before every frame so paging and the
    /// detail view's scroll limit follow a resize.
    pub fn observe(&mut self, width: u16, height: u16) {
        self.ls.size = (width, height);
        self.ls.scroll = self.ls.scroll.min(self.max_scroll());
    }

    pub fn selected(&self) -> Option<&Doc> {
        self.ls.matches.get(self.ls.cursor).map(|&i| &self.docs[i])
    }

    /// The doc whose body the screen needs and does not have: the one under
    /// the cursor, whether the preview or the detail view is showing it.
    pub fn wanted(&self) -> Option<&str> {
        let d = self.selected()?;
        (!self.bodies.contains_key(&d.id)).then_some(d.id.as_str())
    }

    /// The body of `id`, sanitised on the way in and kept for the rest of the
    /// session, so moving back over a doc does not read it again.
    pub fn set_body(&mut self, id: &str, body: &str) {
        let body = render::san_multiline(body);
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.lead = lead_of(&body);
        }
        self.bodies.insert(id.to_string(), body);
        for w in &self.wrapped {
            w.clear();
        }
    }

    /// Fold one key into the state.
    ///
    /// Only presses count. Windows reports a release for every key, and
    /// folding both in moved the cursor twice per press (the same guard
    /// `pick` and the dashboard carry).
    /// Whether the key quits the screen.
    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return true;
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return false;
        }
        if key.code == KeyCode::Char('?') && !ctrl && self.ls.mode != Mode::Search {
            self.help.open();
            return false;
        }
        let docs = &self.docs;
        let score = |i: usize, terms: &[&str]| docs[i].score(terms);
        match self.ls.mode {
            Mode::List => {
                let handled = self.ls.list_key(key, ctrl, self.page(), docs.len(), score);
                return !handled && matches!(key.code, KeyCode::Esc | KeyCode::Char('q'));
            }
            Mode::Search => self.ls.search_key(key, ctrl, docs.len(), score),
            Mode::Detail => {
                self.ls
                    .detail_key(key, self.detail_rows(), self.max_scroll());
            }
        }
        false
    }

    /// Rows the list gets: the frame less the header (which carries the
    /// query), the blank line under it, the list's label, the row that says
    /// which docs are shown, and the key bar.
    fn list_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(5).max(1)
    }

    /// Whether the preview has a pane beside the list.
    fn has_pane(&self) -> bool {
        self.ls.size.0 >= PREVIEW_MIN_WIDTH
    }

    /// The columns of the list: the whole width, or what the pane leaves.
    fn cols(&self) -> Cols {
        let w = self.ls.size.0 as usize;
        Cols {
            width: if self.has_pane() {
                (w * 45 / 100).clamp(40, 72)
            } else {
                w
            },
            id_w: 0,
            edge_w: self
                .docs
                .iter()
                .map(|d| cells(&d.updated))
                .max()
                .unwrap_or(0),
        }
    }

    /// The selected title: whole, unless it takes more than three lines.
    fn title_lines(&self, d: &Doc) -> Vec<String> {
        task_row::title_lines(&d.title, self.cols().text_w(), 3, self.unicode)
    }

    /// The lines under the selected title where there is no pane: what the
    /// doc says first, then the project it belongs to.
    fn preview(&self, d: &Doc) -> Vec<Vec<Unit>> {
        if self.has_pane() {
            return Vec::new();
        }
        let room = self.cols().under_w();
        // One line on a short list, so the neighbours keep most of it.
        let most = if self.list_rows() < 14 { 1 } else { 2 };
        let mut out: Vec<Vec<Unit>> = Vec::new();
        if !d.lead.is_empty() {
            let lead = task_row::title_lines(&d.lead, room, most, self.unicode);
            out.extend(lead.into_iter().map(|l| vec![(l, "muted")]));
        }
        let project = if d.project.is_empty() {
            ("no project".to_string(), "muted")
        } else {
            (d.project.clone(), "project")
        };
        out.push(fit_units(vec![project], room, self.unicode));
        out
    }

    /// The first doc shown.
    fn first(&self) -> usize {
        let extra = self
            .selected()
            .map_or(0, |d| self.title_lines(d).len() + self.preview(d).len() - 1);
        window(
            self.ls.cursor,
            self.ls.matches.len(),
            self.list_rows(),
            extra,
        )
    }

    /// How far a page key moves: the docs shown beside the tallest
    /// selection, so none is skipped between one page and the next.
    fn page(&self) -> usize {
        self.list_rows().saturating_sub(5).max(1)
    }

    /// How many projects the docs belong to.
    fn projects(&self) -> usize {
        let named = self.docs.iter().map(|d| d.project.as_str());
        named
            .filter(|p| !p.is_empty())
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// The title over an open doc, whole unless it takes more than three lines.
    fn detail_title(&self) -> Vec<String> {
        self.selected().map_or_else(Vec::new, |d| {
            task_row::title_lines(&d.title, self.detail_width(), 3, self.unicode)
        })
    }

    /// Rows the open doc gets: the frame less the title, the facts line, a
    /// blank line, and the blank line and key bar at the bottom.
    fn detail_rows(&self) -> usize {
        (self.ls.size.1 as usize)
            .saturating_sub(self.detail_title().len() + 4)
            .max(1)
    }

    fn detail_width(&self) -> usize {
        (self.ls.size.0 as usize).saturating_sub(2).max(8)
    }

    fn body_lines(&self, width: usize) -> Rc<Vec<DocLine>> {
        let Some(d) = self.selected() else {
            return Rc::default();
        };
        self.doc_body(&d.id, width).unwrap_or_default()
    }

    /// `id`'s body laid out at `width`, or `None` when it has not been read:
    /// wrapped once per (doc, width), however often a frame asks (#36).
    fn doc_body(&self, id: &str, width: usize) -> Option<Rc<Vec<DocLine>>> {
        let body = self.bodies.get(id)?;
        let which = usize::from(width == self.detail_width());
        Some(self.wrapped[which].get((id.to_string(), width), || {
            doc_lines(body, width, self.unicode)
        }))
    }

    /// The body lines left out at `width`: a first heading that says the title
    /// again right beside or under the title, and the blank after it.
    fn opening(&self, width: usize) -> usize {
        let Some(d) = self.selected() else { return 0 };
        let body = self.body_lines(width);
        let mut said = String::new();
        let mut n = 0;
        for line in body.iter() {
            if !line.iter().any(|(i, _)| *i == Ink::Heading(1)) {
                break;
            }
            let text: String = line.iter().map(|(_, t)| t.as_str()).collect();
            join(&mut said, &text);
            n += 1;
            // No longer the title, however far the heading goes on.
            if said.len() > d.title.len() {
                break;
            }
        }
        if n == 0 || !said.eq_ignore_ascii_case(d.title.trim()) {
            return 0;
        }
        n + usize::from(body.get(n).is_some_and(Vec::is_empty))
    }

    /// What is known about the open doc, after its body: where it came from,
    /// its whole ID and when it was created. Nothing here is cut.
    fn about(&self) -> Vec<DocLine> {
        let Some(d) = self.selected() else {
            return Vec::new();
        };
        let width = self.detail_width();
        let rule = if self.unicode { "─" } else { "-" };
        let mut out = vec![Vec::new(), vec![(Ink::Quiet, rule.repeat(width))]];
        for (key, value) in [
            ("source", &d.source),
            ("id", &d.id),
            ("created", &d.created),
        ] {
            if value.is_empty() {
                continue;
            }
            let words = words_of(&[(Ink::Quiet, value.as_str())]);
            let lead = (Ink::Label, render::pad(key, 9));
            wrap(&mut out, &words, width, lead, &" ".repeat(9));
        }
        out
    }

    /// The lines the reader scrolls over: the body and what follows it.
    fn detail_len(&self) -> usize {
        self.body_lines(self.detail_width()).len() - self.opening(self.detail_width())
            + self.about().len()
    }

    fn max_scroll(&self) -> usize {
        if self.ls.mode != Mode::Detail {
            return 0;
        }
        self.detail_len().saturating_sub(self.detail_rows())
    }
}

// ============================================================================
// The key tables
// ============================================================================

/// The list's keys. The footer is drawn from this, lowest rank first.
pub const LIST_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search titles, projects, sources and the start of each body",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 0,
        }),
    },
    Key {
        keys: "enter",
        help: "open the doc under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 0,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last doc",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 3,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "a page down / up",
        footer: None,
    },
    Key {
        keys: "ctrl-d / ctrl-u",
        help: "half a page down / up",
        footer: None,
    },
    Key {
        keys: "esc",
        help: "clear the search; with none, leave",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 2,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave",
        footer: Some(Hint {
            keys: "q",
            word: "quit",
            rank: 0,
        }),
    },
];

/// The search line's keys: every other character is part of the query.
pub const SEARCH_KEYS: &[Key] = &[
    Key {
        keys: "enter / esc",
        help: "keep the filter and go back to moving",
        footer: Some(Hint {
            keys: "enter",
            word: "done",
            rank: 0,
        }),
    },
    Key {
        keys: "up / down",
        help: "move while typing",
        footer: Some(Hint {
            keys: "↑↓",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "ctrl-p / ctrl-n",
        help: "move while typing",
        footer: None,
    },
    Key {
        keys: "ctrl-u",
        help: "clear the query",
        footer: Some(Hint {
            keys: "ctrl-u",
            word: "clear",
            rank: 2,
        }),
    },
    Key {
        keys: "backspace",
        help: "delete the last character",
        footer: None,
    },
    Key {
        keys: "ctrl-w",
        help: "delete the word behind the cursor",
        footer: None,
    },
    Key {
        keys: "ctrl-c",
        help: "leave",
        footer: None,
    },
];

/// The detail view's keys.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 1,
        }),
    },
    Key {
        keys: "space / b / pgdn / pgup",
        help: "a page down / up",
        footer: Some(Hint {
            keys: "space",
            word: "page",
            rank: 2,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 3,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "esc / q / backspace / left",
        help: "back to the list",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    Key {
        keys: "ctrl-c",
        help: "leave",
        footer: None,
    },
];

/// What `?` shows in the memory browser (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "memory",
    sections: &[
        tui::help::Section {
            title: "In the list",
            keys: LIST_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "Reading a doc",
            keys: DETAIL_KEYS,
            only: &[],
        },
    ],
    notes: &[(
        "enter",
        "opens the doc under the cursor to read; this screen changes nothing \
         in the store.",
    )],
};

/// The keys of the mode on screen, less `esc clear` with no search to clear,
/// `enter` with no doc to open, and the movement keys with nowhere to go: a
/// doc that fits, or a list of one.
fn keys_for(app: &App) -> Vec<Key> {
    let table = match app.ls.mode {
        Mode::List => LIST_KEYS,
        Mode::Search => SEARCH_KEYS,
        Mode::Detail => DETAIL_KEYS,
    };
    let moves = match app.ls.mode {
        Mode::Detail => app.max_scroll() > 0,
        _ => app.ls.matches.len() > 1,
    };
    table
        .iter()
        .filter(|k| match k.keys {
            "j / k / down / up"
            | "space / b / pgdn / pgup"
            | "g / G / home / end"
            | "up / down" => moves,
            "esc" => !app.ls.query.is_empty(),
            "enter" => app.selected().is_some(),
            _ => true,
        })
        .map(|k| Key {
            keys: k.keys,
            help: k.help,
            footer: k.footer.as_ref().map(|h| Hint { ..*h }),
        })
        .collect()
}

// ============================================================================
// A doc body, as lines
// ============================================================================

/// What a run of body text is, so `render` can give it a role.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Text,
    /// A heading and its level, 1 to 6.
    Heading(u8),
    /// A list marker, or a frontmatter key.
    Label,
    /// Words about the doc rather than in it, and a quote's bar.
    Quiet,
    Code,
    Strong,
    Emph,
}

pub type DocLine = Vec<(Ink, String)>;

/// A block being read: its lines joined, the marker its first line opens
/// with, and the cells its other lines hang under.
struct Block {
    lead: (Ink, String),
    hang: String,
    text: String,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Para,
    Item,
    Quote,
}

/// A body laid out in lines of at most `width` cells: markdown read lightly,
/// never printed as its own syntax, and never cut.
///
/// Frontmatter becomes `key  value` lines, which is how imported agent
/// memories read instead of opening on `---` and `name:`. Heading levels look
/// different from each other, a step keeps its number, an item its nesting
/// and its checkbox, and wrapped lines hang under the text they belong to
/// (D322). Fenced and indented code and tables keep their lines, `code`,
/// `**strong**` and `*emphasis*` lose their markers and keep their emphasis.
/// Anything else is shown as it stands. It is deliberately not a markdown
/// parser: a memory doc is notes, and the goal is that its syntax stops being
/// noise, not that every construct renders. What it must hold to is that no
/// word is lost or run off the edge, and that it reads the body once however
/// long it is.
pub fn doc_lines(body: &str, width: usize, unicode: bool) -> Vec<DocLine> {
    let width = width.max(20);
    // Nesting and keys are indentation, and at 40 columns they may not eat
    // the line.
    let deepest = width / 3;
    let mut out: Vec<DocLine> = Vec::new();

    // The block-finding and `key: value` splitting is `frontmatter::split`'s
    // job (task #12/D135), shared with `render::doc_summary` and
    // `memory import`'s own cut so there is one parser, not several reading
    // the same fence by hand. `docs.body` is never rewritten (D135's second
    // cut), so every doc that ever opened with a fence still does here.
    let (pairs, rest) = frontmatter::split(body);
    if !pairs.is_empty() {
        let keys = pairs.iter().filter_map(|(k, _)| k.map(cells));
        let key_w = keys.max().unwrap_or(0).min(deepest);
        let indent = " ".repeat(key_w + 2);
        for (k, v) in &pairs {
            // A key: `key  value`, labelled and aligned. A colonless line —
            // a YAML list item, a folded block scalar's continuation — has
            // no key to label, so it reads as plain text at the same indent
            // rather than being dropped (the bug a review finding caught in
            // `flatten`'s own first cut).
            let mut lead = (Ink::Text, indent.clone());
            match k {
                Some(k) if cells(k) <= key_w => {
                    lead = (Ink::Label, task_row::fill(k, key_w + 2, unicode));
                }
                // Too long for the column: on lines of its own.
                Some(k) => {
                    let key = words_of(&[(Ink::Label, *k)]);
                    wrap(&mut out, &key, width, (Ink::Label, String::new()), "");
                }
                None => {}
            }
            wrap(
                &mut out,
                &words_of(&[(Ink::Text, *v)]),
                width,
                lead,
                &indent,
            );
        }
        out.push(Vec::new());
    }

    // Consecutive lines are one block, as in markdown: a note wrapped at 80
    // columns in its source is still one paragraph, and a bullet's second
    // source line continues the bullet. Rendered line by line, the second
    // line of every bullet sat flush against the margin.
    let flush = |out: &mut Vec<DocLine>, block: &mut Option<Block>| {
        if let Some(b) = block.take() {
            if !b.text.is_empty() || b.kind != Kind::Para {
                wrap(out, &words_of(&inline(&b.text)), width, b.lead, &b.hang);
            }
        }
    };
    let title = |out: &mut Vec<DocLine>, level: u8, text: &str| {
        let ink = Ink::Heading(level);
        let mut spans = inline(text);
        for (i, _) in &mut spans {
            if *i != Ink::Code {
                *i = ink;
            }
        }
        wrap(out, &words_of(&spans), width, (ink, String::new()), "");
    };
    // Lines that keep their own breaks and spaces: code and table rows.
    let literal = |out: &mut Vec<DocLine>, ink: Ink, line: &str| {
        let lines = tui::notes::wrap_body(line, width);
        out.extend(lines.into_iter().map(|l| vec![(ink, l)]));
    };
    let mut block: Option<Block> = None;
    // The mark and length of the fence that is open, and the list items that
    // are: the column each one's text starts at in the source, and the column
    // it is drawn at.
    let mut fence: Option<(char, usize)> = None;
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut blank = true;
    for raw in rest.lines() {
        let raw = tui::notes::expand_tabs(raw);
        let trimmed = raw.trim();
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        if let Some((mark, n)) = fence {
            let run = fence_of(trimmed).filter(|(_, len, info)| *len >= n && info.is_empty());
            if run.is_some_and(|(m, ..)| m == mark) {
                fence = None;
            } else if trimmed.is_empty() {
                out.push(Vec::new());
            } else {
                literal(&mut out, Ink::Code, raw.trim_end());
            }
            blank = false;
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut out, &mut block);
            if !blank {
                out.push(Vec::new());
                blank = true;
            }
            continue;
        }
        blank = false;
        let marker = list_marker(trimmed, unicode);
        // Four cells past the text it stands under is code, whatever it says.
        // Under a paragraph that is still going on it is more of that, and an
        // item may be nested that deep.
        let under = items.iter().rev().find(|(col, _)| *col <= indent);
        let going_on = match &block {
            Some(b) => marker.is_some() || b.kind != Kind::Item,
            None => false,
        };
        if indent >= under.map_or(0, |(col, _)| *col) + 4 && !going_on {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Code, raw.trim_end());
            continue;
        }
        if let Some((mark, n, info)) = fence_of(trimmed) {
            flush(&mut out, &mut block);
            fence = Some((mark, n));
            if !info.is_empty() {
                literal(&mut out, Ink::Quiet, info);
            }
            continue;
        }
        let only = |c: char| trimmed.chars().all(|t| t == c);
        if let Some(b) = &block {
            // A paragraph underlined is a heading.
            let level = match (only('='), only('-') && trimmed.len() > 1) {
                (true, _) => 1,
                (_, true) => 2,
                _ => 0,
            };
            if level > 0 && b.kind == Kind::Para && !b.text.is_empty() {
                title(&mut out, level, &b.text);
                block = None;
                items.clear();
                continue;
            }
        }
        if trimmed.len() > 2 && (only('-') || only('*') || only('_')) {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Quiet, trimmed);
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush(&mut out, &mut block);
            items.clear();
            title(&mut out, level, text);
            continue;
        }
        if trimmed.starts_with('|') {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Text, raw.trim_end());
            continue;
        }
        if let Some((marker, text)) = marker {
            flush(&mut out, &mut block);
            let lead = format!("{}{marker}", " ".repeat(indent.min(deepest)));
            let hang = cells(&lead);
            items.retain(|&(col, _)| col <= indent);
            items.push((indent + trimmed.len() - text.len(), hang));
            block = Some(Block {
                lead: (Ink::Label, lead),
                hang: " ".repeat(hang),
                text: text.to_string(),
                kind: Kind::Item,
            });
        } else if let Some(text) = trimmed.strip_prefix('>') {
            let text = text.trim_start();
            // A quoted line that is more than prose stays a line.
            let own = text.is_empty()
                || list_marker(text, unicode).is_some()
                || heading(text).is_some()
                || fence_of(text).is_some();
            match &mut block {
                Some(b) if b.kind == Kind::Quote && !own => join(&mut b.text, text),
                _ => {
                    flush(&mut out, &mut block);
                    let bar = if unicode { "│ " } else { "| " };
                    block = Some(Block {
                        lead: (Ink::Quiet, bar.to_string()),
                        hang: bar.to_string(),
                        text: text.to_string(),
                        kind: Kind::Quote,
                    });
                }
            }
        } else {
            // A bullet continues only on an indented line; a line back at
            // the margin ends it and opens a paragraph.
            match &mut block {
                Some(b) if b.kind != Kind::Item || indent > 0 => join(&mut b.text, trimmed),
                _ => {
                    flush(&mut out, &mut block);
                    // It belongs to the item whose text it stands under.
                    items.retain(|&(col, _)| col <= indent);
                    let drawn = items.last().map_or(indent, |&(_, drawn)| drawn);
                    let hang = " ".repeat(drawn);
                    block = Some(Block {
                        lead: (Ink::Text, hang.clone()),
                        hang,
                        text: trimmed.to_string(),
                        kind: Kind::Para,
                    });
                }
            }
        }
        // Two spaces or a backslash at the end of a line break it there. The
        // backslash stays: it may be the end of a path.
        if raw.ends_with("  ") || raw.ends_with('\\') {
            if let Some(b) = block.take() {
                let hang = b.hang.clone();
                let ink = match b.kind {
                    Kind::Quote => Ink::Quiet,
                    _ => Ink::Text,
                };
                flush(&mut out, &mut Some(b));
                block = Some(Block {
                    lead: (ink, hang.clone()),
                    hang,
                    text: String::new(),
                    kind: Kind::Para,
                });
            }
        }
    }
    flush(&mut out, &mut block);
    while out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

fn join(text: &mut String, more: &str) {
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

/// The fence a line opens or closes: its mark, its length, and the words
/// after it. Three marks at least, and no backtick after backticks: that is
/// `code` on a line of its own.
fn fence_of(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let n = line.len() - info.len();
    (n >= 3 && !(mark == '`' && info.contains('`'))).then(|| (mark, n, info.trim()))
}

/// A heading's level and text: one to six `#`, a space and some words. `#42`
/// is a task. Marks that close it are left out when a space sets them apart,
/// so `C#` keeps its own.
fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.chars().take_while(|&c| c == '#').count();
    let text = line[level..].strip_prefix(' ')?.trim();
    let open = text.trim_end_matches('#');
    let text = if open.ends_with(' ') {
        open.trim_end()
    } else {
        text
    };
    ((1..=6).contains(&level) && !text.is_empty()).then_some((level as u8, text))
}

/// A list item's marker as it is drawn, and the text after it: a number as it
/// was written, a checkbox, or a bullet. More than nine digits is no step.
fn list_marker(line: &str, unicode: bool) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        let rest = rest.trim_start();
        for (typed, drawn) in [("[ ] ", "[ ] "), ("[x] ", "[x] "), ("[X] ", "[x] ")] {
            if let Some(text) = rest.strip_prefix(typed) {
                return Some((drawn.to_string(), text.trim_start()));
            }
        }
        return Some(((if unicode { "• " } else { "- " }).to_string(), rest));
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let after = &line[digits..];
    ((1..=9).contains(&digits) && (after.starts_with(". ") || after.starts_with(") ")))
        .then(|| (line[..digits + 2].to_string(), after[2..].trim_start()))
}

/// `code`, `**strong**` and `*emphasis*` spans, without their markers. A
/// marker with no partner is text, and so is a `*` between two words or
/// numbers.
///
/// Where the last closer of each kind stands is found first, so an opener with
/// none after it is known to be text without another look at the rest.
fn inline(text: &str) -> Vec<(Ink, &str)> {
    let mut last = Closers::default();
    let mut at = 0;
    while let Some((i, run)) = next_run(text, at) {
        at = i + run.len();
        if run.starts_with('`') {
            last.ticks.insert(run.len(), i);
        } else if closes(text, i, run) {
            last.stars.insert(run.len().min(3), i);
        }
    }
    let mut out: Vec<(Ink, &str)> = Vec::new();
    // Where the plain text not yet passed on begins, and where to look next.
    let (mut plain, mut at) = (0, 0);
    while let Some((i, run)) = next_run(text, at) {
        at = i + run.len();
        let Some((ink, inner, end)) = span(text, i, run, &last) else {
            continue;
        };
        if plain < i {
            out.push((Ink::Text, &text[plain..i]));
        }
        if ink == Ink::Code {
            out.push((ink, inner));
        } else {
            out.extend(inline(inner).into_iter().map(|(i, t)| match i {
                Ink::Text => (ink, t),
                i => (i, t),
            }));
        }
        (plain, at) = (end, end);
    }
    if plain < text.len() {
        out.push((Ink::Text, &text[plain..]));
    }
    out
}

/// The start of the last run of each length that can close a span: ticks by
/// their exact number, stars as one, two, or three and more.
#[derive(Default)]
struct Closers {
    ticks: HashMap<usize, usize>,
    stars: HashMap<usize, usize>,
}

/// The next run of one marker from byte `at`, and where it starts.
fn next_run(text: &str, at: usize) -> Option<(usize, &str)> {
    let i = at + text[at..].find(['`', '*'])?;
    let rest = &text[i..];
    let after = rest.trim_start_matches(char::from(rest.as_bytes()[0]));
    Some((i, &rest[..rest.len() - after.len()]))
}

/// Whether a run of stars at `i` can end a span: text right before it, and no
/// word right after.
fn closes(text: &str, i: usize, run: &str) -> bool {
    let before = text[..i].chars().next_back();
    let after = text[i + run.len()..].chars().next();
    before.is_some_and(|c| !c.is_whitespace()) && !after.is_some_and(char::is_alphanumeric)
}

/// The span the run at `i` opens: its ink, the text inside, and where it
/// ends.
fn span<'a>(text: &'a str, i: usize, run: &str, last: &Closers) -> Option<(Ink, &'a str, usize)> {
    let n = run.len();
    let from = i + n;
    let mut at = from;
    if run.starts_with('`') {
        last.ticks.get(&n).filter(|&&l| l > i)?;
        loop {
            let (end, close) = next_run(text, at)?;
            at = end + close.len();
            if close == run {
                return Some((Ink::Code, &text[from..end], at));
            }
        }
    }
    // Three open strong text around emphasis.
    let (n, ink) = if n >= 2 {
        (2, Ink::Strong)
    } else {
        (1, Ink::Emph)
    };
    let word = text[..i].chars().next_back();
    let opens = text[from..].chars().next();
    let closed = [n, 3]
        .iter()
        .any(|k| last.stars.get(k).is_some_and(|&l| l > i));
    if word.is_some_and(char::is_alphanumeric) || opens.is_none_or(char::is_whitespace) || !closed {
        return None;
    }
    loop {
        let (end, close) = next_run(text, at)?;
        at = end + close.len();
        let long_enough = close.len() == n || close.len() >= 3;
        if close.starts_with('*') && long_enough && closes(text, end, close) {
            // The marks nearest the edge are this span's.
            return Some((ink, &text[i + n..at - n], at));
        }
    }
}

/// A run of one ink inside a word, and whether a word starts with it. Runs
/// that follow without white space belong to one word, so `` `d9a534c`. ``
/// stays `d9a534c.` rather than gaining a space before the full stop where the
/// code span ends.
struct Piece<'a> {
    starts: bool,
    ink: Ink,
    text: &'a str,
}

fn words_of<'a>(spans: &[(Ink, &'a str)]) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    // Whether the previous span ended mid-word, so this one continues it.
    let mut glued = false;
    for &(ink, text) in spans {
        let mut starts = !glued || text.starts_with(char::is_whitespace);
        for text in text.split_whitespace() {
            out.push(Piece { starts, ink, text });
            starts = true;
        }
        if !text.is_empty() {
            glued = !text.ends_with(char::is_whitespace);
        }
    }
    out
}

/// `text` at the end of `line`, in the run of the same ink when there is one.
fn put(line: &mut DocLine, ink: Ink, text: &str) {
    match line.last_mut() {
        Some((i, t)) if *i == ink => t.push_str(text),
        _ => line.push((ink, text.to_string())),
    }
}

/// Greedy word wrap of styled words, the first line opened by `lead` and the
/// rest by `hang`, so a bullet's continuation lines hang under its text. A
/// word longer than a line, a link more often than not, goes on over as many
/// lines as it needs, broken between clusters and measured as the frame draws
/// them.
fn wrap(
    out: &mut Vec<DocLine>,
    words: &[Piece<'_>],
    width: usize,
    lead: (Ink, String),
    hang: &str,
) {
    // A quote's bar runs down every line; an indent is only cells.
    let hang_ink = if hang.trim().is_empty() {
        Ink::Text
    } else {
        lead.0
    };
    let hang_w = cells(hang);
    let next = |out: &mut Vec<DocLine>, line: &mut DocLine| {
        out.push(std::mem::replace(line, vec![(hang_ink, hang.to_string())]));
        hang_w
    };
    let mut used = cells(&lead.1);
    let mut line: DocLine = vec![lead];
    let mut empty = true;
    let mut rest = words;
    while let Some(first) = rest.first() {
        let len = 1 + rest[1..].iter().take_while(|p| !p.starts).count();
        let (word, tail) = rest.split_at(len);
        rest = tail;
        let w: usize = word.iter().map(|p| cells(p.text)).sum();
        if !empty && used + 1 + w > width {
            used = next(out, &mut line);
            empty = true;
        }
        if !empty {
            // The space inside a span is the span's, or a heading's underline
            // would stop at every word.
            let same = line.last().is_some_and(|(i, _)| *i == first.ink);
            put(&mut line, if same { first.ink } else { Ink::Text }, " ");
            used += 1;
        }
        empty = false;
        if used + w <= width {
            used += w;
            for p in word {
                put(&mut line, p.ink, p.text);
            }
            continue;
        }
        for p in word {
            for g in p.text.graphemes(true) {
                let gw = cells(g);
                if used + gw > width && used > hang_w {
                    used = next(out, &mut line);
                }
                put(&mut line, p.ink, g);
                used += gw;
            }
        }
    }
    out.push(line);
}

/// What a doc says first, for the preview under its title: its frontmatter's
/// description, else its first paragraph. A heading is passed over: more often
/// than not it repeats the title.
fn lead_of(body: &str) -> String {
    const ENOUGH: usize = 400;
    let (pairs, rest) = frontmatter::split(body);
    let described = pairs.iter().find(|(k, _)| *k == Some("description"));
    if let Some((_, d)) = described.filter(|(_, d)| !d.is_empty()) {
        return render::san(d);
    }
    let mut out = String::new();
    // Enough of the body for the preview, cut on a line: the list redraws on
    // every key and a doc may be long.
    let head = rest.char_indices().nth(4 * ENOUGH).map_or(rest, |(i, _)| {
        let cut = &rest[..i];
        cut.rfind('\n').map_or(cut, |n| &cut[..n])
    });
    for line in doc_lines(head, 1000, true) {
        if line.is_empty() && !out.is_empty() {
            break;
        }
        // A rule and a fence's language say nothing either.
        let quiet = line.len() == 1 && line[0].0 == Ink::Quiet;
        if quiet || line.iter().any(|(i, _)| matches!(i, Ink::Heading(_))) {
            continue;
        }
        let text: String = line.into_iter().map(|(_, t)| t).collect();
        if !text.trim().is_empty() {
            join(&mut out, text.trim());
        }
    }
    if out.is_empty() {
        out = render::doc_summary(rest);
    }
    out
}

// ============================================================================
// Rendering
// ============================================================================

/// Draw the screen. Decides nothing: `App` made every choice.
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let area = frame.area();
    let surface = tui::Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if tui::too_small(
        frame,
        tui::FLOOR,
        rt_style(theme.role("warn"), caps),
        caps.unicode,
    ) {
        return;
    }
    if area.height == 0 || area.width == 0 {
        return;
    }
    if app.help.is_open() {
        tui::help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    match app.ls.mode {
        Mode::Detail => draw_detail(app, &sty, frame, area),
        Mode::List | Mode::Search => {
            let ink = RowInk {
                theme,
                caps,
                surface: &surface,
            };
            draw_list(app, &ink, frame, area)
        }
    }

    // The key bar: always the bottom row, always the table for the mode on
    // screen. A bar that said `j/k move` while j was typing into the query
    // would be describing a different screen.
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    // Where the reader is in a long doc: `tui::key_bar` measures it first,
    // so the hints give way to it (the one bar `pick`'s card uses too).
    let position =
        (app.ls.mode == Mode::Detail).then(|| (app.ls.scroll, app.detail_rows(), app.detail_len()));
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        &keys_for(app),
        area.width,
        position,
        surface.key,
        surface.keys,
        app.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

fn ink_style(ink: Ink, sty: &dyn Fn(&str) -> RtStyle) -> RtStyle {
    let plain = RtStyle::default();
    match ink {
        Ink::Text => plain,
        // Four looks that stay apart without colour: bold and underlined,
        // bold, underlined, italic.
        Ink::Heading(1) => sty("header").add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        Ink::Heading(2) => sty("header").add_modifier(Modifier::BOLD),
        Ink::Heading(3) => plain.add_modifier(Modifier::UNDERLINED),
        Ink::Heading(_) => plain.add_modifier(Modifier::ITALIC),
        Ink::Strong => plain.add_modifier(Modifier::BOLD),
        Ink::Emph => plain.add_modifier(Modifier::ITALIC),
        Ink::Label => sty("table.label"),
        Ink::Quiet => sty("muted"),
        Ink::Code => sty("accent"),
    }
}

fn doc_spans(line: &DocLine, sty: &dyn Fn(&str) -> RtStyle) -> Vec<Span<'static>> {
    line.iter()
        .map(|(ink, text)| Span::styled(text.clone(), ink_style(*ink, sty)))
        .collect()
}

/// The facts line over a body: the project, when it has one, and when the doc
/// was updated.
fn facts(
    doc: &Doc,
    room: usize,
    unicode: bool,
    sty: &dyn Fn(&str) -> RtStyle,
) -> Vec<Span<'static>> {
    let mut units = vec![(format!("updated {}", doc.updated), "table.label")];
    if !doc.project.is_empty() {
        units.insert(0, (doc.project.clone(), "project"));
    }
    let sep = if unicode { "  ·  " } else { "  -  " };
    let mut spans = Vec::new();
    for (text, role) in fit_units(units, room, unicode) {
        if !spans.is_empty() {
            spans.push(Span::styled(sep, sty("muted")));
        }
        spans.push(Span::styled(text, sty(role)));
    }
    spans
}

fn draw_head(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    // One line: the name of the screen, then either what the list holds or
    // the query and how much of the list it kept (rule 8: say what the reader
    // cannot count, and only the facts that are there). The query lives here
    // rather than on a line of its own, so the list does not move when a
    // search opens and does not sit under empty rows when none is open.
    let total = app.docs.len();
    let room = (area.width as usize).saturating_sub(1 + 6 + 3);
    let scope = app.scope.as_ref().map(|p| format!("project {p}"));
    let mut head = vec![
        Span::raw(" "),
        Span::styled("memory".to_string(), sty("header")),
        Span::raw("   "),
    ];
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        // `pick`'s search line too: one function fits both, and the count
        // never gives way (D124).
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: scope.as_deref().unwrap_or(""),
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total,
            },
            room,
            sty("accent"),
            sty("muted"),
            app.unicode,
        ));
    } else {
        let mut facts = vec![format!(
            "{total} {}",
            if total == 1 { "doc" } else { "docs" }
        )];
        match (scope, app.projects()) {
            (Some(p), _) => facts.push(p),
            (None, 0) => {}
            (None, 1) => facts.push("1 project".to_string()),
            (None, n) => facts.push(format!("{n} projects")),
        }
        if let Some(first) = app.docs.first() {
            facts.push(format!("newest {}", first.updated));
        }
        let facts = facts.join(if app.unicode { " · " } else { " - " });
        head.push(Span::styled(
            render::truncate(&facts, room, app.unicode),
            sty("table.label"),
        ));
    }
    line_at(frame, area, area.y, area.x, head);
}

/// The docs, one line each, and the one under the cursor opened: its whole
/// title, and what it says first, under the title or, on a wide screen, in a
/// pane beside the list.
fn draw_list(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect) {
    let sty = |role: &str| ink.sty(role);
    draw_head(app, &sty, frame, area);
    let top = area.y + 2;
    if app.ls.matches.is_empty() {
        let msg = if app.docs.is_empty() {
            "No memory docs yet. `tasqx memory add <title> <body>` stores one.".to_string()
        } else if app.ls.mode == Mode::Search {
            format!(
                "Nothing matches {:?}. Backspace or ctrl-u edits the search.",
                app.ls.query
            )
        } else {
            format!("Nothing matches {:?}. Esc clears the search.", app.ls.query)
        };
        let msg = render::truncate(&msg, (area.width as usize).saturating_sub(4), app.unicode);
        let spans = vec![Span::raw("   "), Span::styled(msg, sty("muted"))];
        line_at(frame, area, top, area.x, spans);
        return;
    }

    let c = app.cols();
    let list = Rect {
        width: c.width as u16,
        ..area
    };
    let order = if app.ls.query.is_empty() {
        "newest first"
    } else {
        "by match"
    };
    ink.label(frame, list, top, "DOCS", order);
    let bottom = top + 1 + app.list_rows() as u16;
    let first = app.first();
    let mut y = top + 1;
    let mut shown = 0;
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let doc = &app.docs[i];
        let on = n == app.ls.cursor;
        shown += 1;
        let text = if on {
            app.title_lines(doc)
        } else {
            vec![task_row::cut(&doc.title, c.text_w(), app.unicode)]
        };
        let row = Row {
            id: "",
            mark: "",
            text: &text,
            edge: &doc.updated,
            on,
            quiet: false,
        };
        y = ink.row(frame, list, y, &c, &row);
        if on {
            for units in app.preview(doc) {
                ink.context(frame, list, y, c.indent(), units);
                y += 1;
            }
        }
    }
    if let Some(text) = range(first, shown, app.ls.matches.len(), app.unicode) {
        let spans = vec![Span::raw(" "), Span::styled(text, sty("table.label"))];
        line_at(frame, area, area.bottom() - 2, area.x, spans);
    }
    if app.has_pane() {
        draw_pane(app, &sty, frame, area, c.width as u16 + 1);
    }
}

/// The body of the doc under the cursor beside the list. The title is not
/// repeated: it stands whole on the row the pane belongs to.
fn draw_pane(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect, x: u16) {
    let Some(doc) = app.selected() else { return };
    let (top, rows) = (area.y + 2, app.list_rows() + 1);
    let rule = if app.unicode { "│" } else { "|" };
    for r in 0..rows as u16 {
        let spans = vec![Span::styled(rule, sty("card.frame"))];
        line_at(frame, area, top + r, area.x + x, spans);
    }
    let w = (area.width as usize).saturating_sub(x as usize + 4);
    let mut lines = vec![facts(doc, w, app.unicode, sty), Vec::new()];
    let room = rows - lines.len();
    match app.doc_body(&doc.id, w) {
        Some(body) => {
            let body = &body[app.opening(w)..];
            let fits = body.len() <= room;
            let shown = if fits { room } else { room - 1 };
            lines.extend(body.iter().take(shown).map(|l| doc_spans(l, sty)));
            if !fits {
                let more = format!("{} more lines", body.len() - shown);
                lines.push(vec![Span::styled(more, sty("muted"))]);
            }
        }
        None => lines.push(vec![Span::styled(
            render::truncate(&doc.lead, w, app.unicode),
            sty("muted"),
        )]),
    }
    for (r, spans) in lines.into_iter().enumerate() {
        line_at(frame, area, top + r as u16, area.x + x + 3, spans);
    }
}

fn draw_detail(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    let Some(doc) = app.selected() else { return };
    let mut y = area.y;
    for line in app.detail_title() {
        let spans = vec![Span::raw(" "), Span::styled(line, sty("header"))];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    let mut spans = vec![Span::raw(" ")];
    spans.extend(facts(doc, app.detail_width(), app.unicode, sty));
    line_at(frame, area, y, area.x, spans);
    y += 2;
    let body = app.body_lines(app.detail_width());
    let about = app.about();
    let lines = body
        .iter()
        .skip(app.opening(app.detail_width()))
        .chain(about.iter());
    for line in lines.skip(app.ls.scroll).take(app.detail_rows()) {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(doc_spans(line, sty));
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;

    fn doc(id: &str, title: &str, project: Option<&str>, preview: &str) -> Doc {
        Doc::new(
            id,
            title,
            project,
            Some("docs/notes.md"),
            "2d ago".to_string(),
            "9 Sep".to_string(),
            preview,
        )
    }

    fn app() -> App {
        let mut a = App::new(
            vec![
                doc(
                    "a",
                    "Deploy checklist",
                    Some("infra"),
                    "Run the smoke tests first.",
                ),
                doc(
                    "b",
                    "Release notes style",
                    Some("website"),
                    "Write them for users.",
                ),
                doc(
                    "c",
                    "qore-subscription-create",
                    None,
                    "How to create a webhook deploy.",
                ),
                doc(
                    "d",
                    "Oncall handbook",
                    Some("infra"),
                    "Who to page, and when.",
                ),
            ],
            true,
        );
        a.observe(120, 30);
        a
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(a: &mut App, text: &str) {
        for c in text.chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
    }

    fn draw(a: &App, w: u16, h: u16) -> Buffer {
        crate::tui::list::draw(w, h, |th, caps, f| render(a, th, caps, f))
    }

    fn row(buf: &Buffer, y: u16) -> String {
        (0..buf.area().width)
            .map(|x| buf[(x, y)].symbol())
            .collect()
    }

    fn all(buf: &Buffer) -> String {
        (0..buf.area().height)
            .map(|y| row(buf, y))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The count on the search line is a number and never gives way (rule 2),
    /// on this screen as on `pick`: one function fits both (D124).
    #[test]
    fn the_search_count_stays_whole_on_a_narrow_terminal() {
        let mut a = app();
        a.observe(MIN_WIDTH, 12);
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "deploy checklist smoke tests");
        let head = row(&draw(&a, MIN_WIDTH, 12), 0);
        let n = a.ls.matches.len();
        assert!(head.contains(&format!("{n} of 4 match")), "{head}");
    }

    /// The body's position is a number too, and the hints give way to it.
    #[test]
    fn the_body_position_stays_whole_on_a_narrow_terminal() {
        let mut a = app();
        let long: String = (0..40).map(|n| format!("paragraph {n}\n\n")).collect();
        a.set_body("a", &long);
        a.on_key(press(KeyCode::Enter));
        // 44 columns: narrow enough that the doc's four hints and its
        // position cannot both fit, which is the competition this is about.
        a.observe(44, 12);
        let bar = row(&draw(&a, 44, 12), 11);
        let total = a.detail_len();
        assert!(bar.trim_end().ends_with(&format!("of {total}")), "{bar}");
    }

    /// Under `tui::FLOOR` the screen draws the "window too small" lines and
    /// nothing else (owner ruling 2026-12-20).
    #[test]
    fn under_the_floor_the_screen_says_the_window_is_too_small() {
        let mut a = app();
        a.observe(39, 11);
        let text = all(&draw(&a, 39, 11));
        assert!(
            text.contains("window too small") && text.contains("39x11 · needs 40x12"),
            "{text}"
        );
        assert!(!all(&draw(&a, 40, 12)).contains("too small"));
    }

    /// #36: a body is wrapped once per (doc, width), not on every ask: the
    /// same `Rc` back across frames, a fresh layout for a new width, and a
    /// body read again through `set_body` is the one drawn.
    #[test]
    fn a_body_is_wrapped_once_per_doc_and_width() {
        let mut a = app();
        a.set_body("a", "first body");
        a.on_key(press(KeyCode::Enter));
        a.observe(80, 20);
        let w = a.detail_width();
        let first = a.body_lines(w);
        draw(&a, 80, 20);
        assert!(
            Rc::ptr_eq(&first, &a.body_lines(w)),
            "a redraw re-wrapped the body"
        );
        assert!(
            !Rc::ptr_eq(&first, &a.body_lines(w - 10)),
            "a new width reused the old wrap"
        );
        a.set_body("a", "second body");
        assert!(
            all(&draw(&a, 80, 20)).contains("second body"),
            "a re-read was not drawn"
        );
    }

    #[test]
    fn j_k_and_the_arrows_move_and_stop_at_the_ends() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(a.selected().unwrap().id, "a", "k at the top stays put");
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.selected().unwrap().id, "c");
        a.on_key(press(KeyCode::Char('G')));
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.selected().unwrap().id, "d", "j at the bottom stays put");
        a.on_key(press(KeyCode::Up));
        assert_eq!(a.selected().unwrap().id, "c");
    }

    /// `/` is the only way into the query, and once there every letter is a
    /// letter: `j` types j and `q` types q rather than moving or quitting.
    #[test]
    fn slash_opens_the_search_where_j_and_q_are_letters() {
        let mut a = app();
        assert!(!a.on_key(press(KeyCode::Char('/'))));
        assert_eq!(a.ls.mode, Mode::Search);
        typed(&mut a, "jq");
        assert_eq!(a.ls.query, "jq");
        assert_eq!(a.ls.mode, Mode::Search, "q must not leave the search");
    }

    #[test]
    fn enter_or_esc_leaves_the_search_with_the_filter_kept_and_esc_again_clears_it() {
        for leave in [KeyCode::Enter, KeyCode::Esc] {
            let mut a = app();
            a.on_key(press(KeyCode::Char('/')));
            typed(&mut a, "deploy");
            a.on_key(press(leave));
            assert_eq!(a.ls.mode, Mode::List);
            assert_eq!(a.ls.query, "deploy", "{leave:?} dropped the filter");
            assert_eq!(a.ls.matches.len(), 2);
            assert!(!a.on_key(press(KeyCode::Esc)), "the first esc clears");
            assert_eq!(a.ls.query, "");
            assert_eq!(a.ls.matches.len(), 4);
            assert!(a.on_key(press(KeyCode::Esc)), "the next leaves");
        }
    }

    /// The same failure `pick` shipped once: a re-filter under a cursor index
    /// leaves the index on whatever doc now sits there.
    ///
    /// The doc under the cursor must land somewhere other than the top of the
    /// new ranking, or a cursor that simply resets to 0 passes too. The first
    /// fixture had that flaw: once a whole-word hit earned a bonus, the doc
    /// under the cursor also ranked first, and the guard went silent.
    #[test]
    fn the_cursor_keeps_its_doc_through_a_refilter() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('G')));
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(a.selected().unwrap().id, "c");
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "s");
        assert_ne!(
            a.ls.matches[0], 2,
            "the fixture no longer moves the doc off the top"
        );
        assert_eq!(
            a.selected().unwrap().id,
            "c",
            "the cursor jumped to another doc"
        );
    }

    /// A doc named by the query outranks one that merely mentions it: the
    /// title's weight is what `pick` gives the thing with a name.
    #[test]
    fn a_title_hit_outranks_a_preview_hit() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "deploy");
        let ids: Vec<&str> =
            a.ls.matches
                .iter()
                .map(|&i| a.docs[i].id.as_str())
                .collect();
        assert_eq!(ids, ["a", "c"], "the title hit must come first");
    }

    #[test]
    fn enter_opens_the_doc_under_the_cursor_and_esc_returns_to_it() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.ls.mode, Mode::Detail);
        assert_eq!(a.selected().unwrap().id, "b");
        a.on_key(press(KeyCode::Char('q')));
        assert_eq!(a.ls.mode, Mode::List, "q in the detail goes back, not out");
        assert_eq!(a.selected().unwrap().id, "b");
    }

    #[test]
    fn the_body_under_the_cursor_is_asked_for_once() {
        let mut a = app();
        assert_eq!(a.wanted(), Some("a"));
        a.set_body("a", "Run the smoke tests first.");
        assert_eq!(a.wanted(), None);
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.wanted(), Some("b"));
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(a.wanted(), None, "a body already read is not read again");
    }

    /// Every key each table advertises changes something, so the bar cannot
    /// promise a key the screen ignores. The docs-drift idiom again, applied
    /// to a key table.
    #[test]
    fn every_key_in_the_tables_does_something() {
        let long: String = (0..80).map(|n| format!("paragraph {n}\n\n")).collect();
        let setup = |mode: Mode| {
            let mut a = app();
            a.set_body("b", &long);
            a.on_key(press(KeyCode::Char('j')));
            a.on_key(press(KeyCode::Char('j')));
            a.on_key(press(KeyCode::Char('k')));
            match mode {
                Mode::List => {}
                Mode::Search => {
                    a.on_key(press(KeyCode::Char('/')));
                    typed(&mut a, "e");
                }
                Mode::Detail => {
                    a.on_key(press(KeyCode::Enter));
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
                a.ls.mode,
                a.ls.cursor,
                a.ls.query.clone(),
                a.ls.scroll,
                a.help.is_open(),
            )
        };
        for (mode, table) in [
            (Mode::List, LIST_KEYS),
            (Mode::Search, SEARCH_KEYS),
            (Mode::Detail, DETAIL_KEYS),
        ] {
            let name = format!("{mode:?}");
            tui::testing::assert_table_agrees(
                &name,
                table,
                if mode == Mode::Search {
                    tui::testing::Input::Text
                } else {
                    tui::testing::Input::Keys
                },
                &|ev| {
                    let mut a = setup(mode);
                    let before = state(&a);
                    let quit = a.on_key(ev);
                    quit || state(&a) != before
                },
            );
        }
    }

    #[test]
    fn the_key_bar_is_the_bottom_row_in_every_mode() {
        let mut a = app();
        let last = |a: &App| row(&draw(a, 120, 30), 29);
        assert!(last(&a).contains("quit"), "{}", last(&a));
        a.on_key(press(KeyCode::Char('/')));
        assert!(last(&a).contains("done"), "{}", last(&a));
        assert!(
            !last(&a).contains("quit"),
            "the search bar advertised the list's q"
        );
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        assert!(last(&a).contains("back"), "{}", last(&a));
    }

    #[test]
    fn the_preview_shows_the_body_under_the_cursor_and_follows_it() {
        let mut a = app();
        a.set_body("a", "Run the smoke tests first.");
        a.set_body("b", "Write them for users.");
        assert!(all(&draw(&a, 120, 30)).contains("Run the smoke tests"));
        a.on_key(press(KeyCode::Char('j')));
        let screen = all(&draw(&a, 120, 30));
        assert!(screen.contains("Write them for users"), "{screen}");
        assert!(!screen.contains("Run the smoke tests"), "{screen}");
    }

    /// Under the pane's width the list keeps the terminal, and the selected
    /// doc says its project under its title.
    #[test]
    fn a_narrow_terminal_has_no_pane() {
        let mut a = app();
        a.set_body("a", "Run the smoke tests first.");
        a.observe(80, 24);
        let screen = all(&draw(&a, 80, 24));
        assert!(
            !screen.contains('│'),
            "a preview rule at 80 columns:\n{screen}"
        );
        assert!(screen.contains("Run the smoke tests"), "{screen}");
        assert_eq!(screen.matches("infra").count(), 1, "{screen}");
    }

    #[test]
    fn frontmatter_is_read_as_fields_not_printed_as_dashes() {
        let lines = doc_lines(
            "---\nname: vh-mcp\ndescription: \"The MCP server standard\"\n---\n# Why\nBecause.",
            60,
            true,
        );
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
            .collect();
        assert!(!text.iter().any(|l| l.trim() == "---"), "{text:?}");
        assert!(
            text[0].starts_with("name") && text[0].contains("vh-mcp"),
            "{text:?}"
        );
        assert!(
            text[1].contains("The MCP server standard") && !text[1].contains('"'),
            "{text:?}"
        );
        assert!(lines.iter().any(|l| l
            .iter()
            .any(|(ink, t)| *ink == Ink::Heading(1) && t == "Why")));
    }

    /// CRLF regression: a Windows-authored doc's fence lines end `\r\n`
    /// (CI runs on Windows), and must read exactly like a Unix one rather
    /// than being missed as a fence at all and printed with its dashes.
    #[test]
    fn a_crlf_frontmatter_fence_is_read_as_fields_too() {
        let lines = doc_lines("---\r\nname: deploy\r\n---\r\nBody.", 60, true);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
            .collect();
        assert!(!text.iter().any(|l| l.trim() == "---"), "{text:?}");
        assert!(
            text[0].starts_with("name") && text[0].contains("deploy"),
            "{text:?}"
        );
    }

    /// A colonless line inside the fence (a YAML list item, a folded block
    /// scalar's continuation) is a value with no key — read as plain text at
    /// the same indent, not dropped (the review finding that caught
    /// `flatten`'s own first cut silently discarding these).
    #[test]
    fn a_colonless_frontmatter_line_reads_as_text_not_a_dropped_line() {
        let lines = doc_lines("---\ntags:\n  - kubernetes\n---\nBody.", 60, true);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
            .collect();
        assert!(
            text.iter().any(|l| l.contains("kubernetes")),
            "a colonless frontmatter line must still be rendered: {text:?}"
        );
    }

    #[test]
    fn a_bullet_hangs_and_its_markers_are_read_not_printed() {
        let lines = doc_lines(
            "- a **strong** point with `code` that runs long enough to wrap onto a second line",
            32,
            true,
        );
        assert!(lines.len() >= 2, "{lines:?}");
        assert_eq!(lines[0][0], (Ink::Label, "• ".to_string()));
        assert!(
            lines[1][0].1.starts_with("  ") && !lines[1][0].1.starts_with("   "),
            "the second line does not hang: {lines:?}"
        );
        let flat: String = lines.iter().flatten().map(|(_, t)| t.as_str()).collect();
        assert!(!flat.contains("**") && !flat.contains('`'), "{flat}");
        assert!(lines
            .iter()
            .flatten()
            .any(|(ink, t)| *ink == Ink::Strong && t == "strong"));
        assert!(lines
            .iter()
            .flatten()
            .any(|(ink, t)| *ink == Ink::Code && t == "code"));
    }

    /// Letters scattered through a body are not a match. Subsequence matching
    /// is right for a title, where `wac` should find "Write API conformance",
    /// and wrong for 160 characters of prose, where almost any three letters
    /// appear in order somewhere: rendered on a real store, `tui` matched 88
    /// of 90 docs and put unrelated slugs first.
    #[test]
    fn letters_scattered_through_a_body_are_not_a_match() {
        let mut a = App::new(
            vec![
                doc("x", "Quarterly numbers", None, "the quick uncle is right"),
                doc("y", "Oncall", None, "tui screens, mostly"),
                doc("z", "tasqx-tui-restyle", None, "nothing here"),
            ],
            true,
        );
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "tui");
        let ids: Vec<&str> =
            a.ls.matches
                .iter()
                .map(|&i| a.docs[i].id.as_str())
                .collect();
        assert_eq!(
            ids,
            ["z", "y"],
            "a scattered body hit matched, or outranked a title"
        );
    }

    /// The query as a word beats the query as scattered letters. Rendered on a
    /// real store, `tui` put "feedback-punctuation-variety" (t…u…i inside
    /// "punctuation") above the doc filed under `tasqx-tui-restyle`, where
    /// the three letters are the word the reader typed.
    #[test]
    fn a_query_found_whole_outranks_its_letters_scattered() {
        let mut a = App::new(
            vec![
                doc(
                    "x",
                    "feedback-punctuation-variety",
                    None,
                    "Vary the punctuation.",
                ),
                doc(
                    "y",
                    "House style",
                    Some("tasqx-tui-restyle"),
                    "Rules for screens.",
                ),
            ],
            true,
        );
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "tui");
        let ids: Vec<&str> =
            a.ls.matches
                .iter()
                .map(|&i| a.docs[i].id.as_str())
                .collect();
        assert_eq!(
            ids.first(),
            Some(&"y"),
            "scattered letters outranked the word: {ids:?}"
        );
    }

    /// Markdown wrapped at 80 columns in its source is still one bullet, one
    /// paragraph. Rendered on a real handoff doc, every source line started a
    /// new paragraph, so a bullet's second line sat flush against the margin.
    #[test]
    fn a_soft_wrapped_bullet_is_one_bullet_and_hangs() {
        let lines = doc_lines(
            "- first half of a point
  and the rest of it
Next para.",
            80,
            true,
        );
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
            .collect();
        assert_eq!(
            text[0], "• first half of a point and the rest of it",
            "{text:?}"
        );
        assert!(text.len() >= 2 && text[1].contains("Next para"), "{text:?}");
    }

    /// Code next to punctuation keeps no space: `` `d9a534c`. `` is
    /// `d9a534c.`, not `d9a534c .`.
    #[test]
    fn code_next_to_punctuation_gains_no_space() {
        let lines = doc_lines("the binary is `d9a534c`. Run `list`: done", 80, true);
        let flat: String = lines[0].iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(flat, "the binary is d9a534c. Run list: done");
    }

    /// The query sits on the header line, so the list starts one blank row
    /// under it whether or not a search is open. With its own line the list
    /// sat under three blank rows whenever there was no search.
    #[test]
    fn the_list_starts_under_the_header_and_the_query_sits_on_it() {
        let mut a = app();
        let buf = draw(&a, 120, 30);
        assert!(row(&buf, 3).contains("Deploy checklist"), "{}", all(&buf));
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "dep");
        let buf = draw(&a, 120, 30);
        assert!(row(&buf, 0).contains("/ dep"), "{}", row(&buf, 0));
        assert!(row(&buf, 3).contains("Deploy checklist"), "{}", all(&buf));
    }

    /// A body is text an agent wrote, and D19's rule holds on this screen as
    /// on every other: it is sanitised on the way in.
    ///
    /// Asserted on the stored body, not on the frame. The first version
    /// checked the drawn buffer for ESC and stayed green with the sanitiser
    /// removed: ratatui's buffer drops control characters itself, so the frame
    /// could not tell the two apart. The guard has to read what this code
    /// keeps.
    #[test]
    fn a_body_is_sanitised_on_the_way_in() {
        let mut a = app();
        a.set_body("a", "before\x1b]0;owned\x07after\x1b[2J");
        let kept = &a.bodies["a"];
        assert!(!kept.contains('\x1b') && !kept.contains('\x07'), "{kept:?}");
        assert!(
            kept.contains("before") && kept.contains("after"),
            "{kept:?}"
        );
    }

    /// The row the cursor glyph is on.
    fn marked(buf: &Buffer) -> u16 {
        (0..buf.area().height)
            .find(|&y| (0..buf.area().width).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
            .expect("a cursor row")
    }

    /// D301: under slate the list sits on the canvas, the cursor row on the
    /// mint band, and the key bar on its strip.
    #[test]
    fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
        let a = app();
        let th = crate::theme::load("slate", None);
        let caps = crate::theme::Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        term.draw(|f| render(&a, &th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        crate::tui::testing::assert_slate_ground(&buf, marked(&buf), 0..40, 23);
    }

    fn text_of(lines: &[DocLine]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
            .collect()
    }

    /// Task #76: numbers, nesting and checkboxes are what a runbook says, so
    /// they are read as they were written. Every step used to be a flat `•`.
    #[test]
    fn steps_keep_their_numbers_their_nesting_and_their_boxes() {
        let body = "1. Freeze the branch.\n2. Export:\n   - pick the season\n     - not XLSX\n\n   and check it\n3) Compare\n- [x] done\n- [ ] not yet\n";
        assert_eq!(
            text_of(&doc_lines(body, 60, true)),
            [
                "1. Freeze the branch.",
                "2. Export:",
                "   • pick the season",
                "     • not XLSX",
                "",
                "   and check it",
                "3) Compare",
                "[x] done",
                "[ ] not yet",
            ]
        );
    }

    /// A step's second line hangs under its text, whatever its number's width.
    #[test]
    fn a_wrapped_step_hangs_under_its_text() {
        let lines = doc_lines("10. Tag the release and tell the ticket office", 24, true);
        assert_eq!(
            text_of(&lines),
            [
                "10. Tag the release and",
                "    tell the ticket",
                "    office"
            ]
        );
    }

    /// Heading levels look different from each other without any colour.
    #[test]
    fn heading_levels_differ_without_colour() {
        let mut a = app();
        a.set_body("a", "# One\n\n## Two\n\n### Three\n\n#### Four\n\nplain");
        a.on_key(press(KeyCode::Enter));
        a.observe(80, 24);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        let caps = crate::theme::Caps {
            depth: crate::theme::ColorDepth::None,
            ansi: true,
            unicode: true,
        };
        let th = crate::theme::load("mono", None);
        term.draw(|f| render(&a, &th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let looks: Vec<Modifier> = ["One", "Two", "Three", "Four", "plain"]
            .iter()
            .map(|w| {
                let y = (0..24).find(|&y| row(&buf, y).trim() == *w);
                buf[(1, y.unwrap_or_else(|| panic!("no {w}:\n{}", all(&buf))))].modifier
            })
            .collect();
        for (i, x) in looks.iter().enumerate() {
            assert!(!looks[..i].contains(x), "two levels look alike: {looks:?}");
        }
    }

    /// A doc that fits has nothing to scroll, so its strip names no scroll key.
    #[test]
    fn a_doc_that_fits_offers_no_scroll_keys() {
        let mut a = app();
        a.set_body("a", "Short.");
        a.on_key(press(KeyCode::Enter));
        a.observe(80, 24);
        let bar = row(&draw(&a, 80, 24), 23);
        assert!(bar.contains("esc back") && !bar.contains("j/k"), "{bar}");
        a.observe(80, 12);
        a.set_body("a", &"Long.\n\n".repeat(30));
        a.observe(80, 12);
        assert!(row(&draw(&a, 80, 12), 11).contains("j/k scroll"));
    }

    /// Bodies with something in them the light reader has to pass on as it
    /// stands, or would once cut, drop or misread.
    fn awkward() -> Vec<String> {
        [
            // A key and a number wider than the screen.
            format!(
                "---\n{}: canary\nkind: note\n---\n\nprose",
                "field".repeat(13)
            ),
            format!("{}. first\nsecond", "1".repeat(80)),
            // A fence inside a longer fence, and words after a closing one.
            "````python\n# comment\n```\n# C#\n```python\nraw\n````\nOutside".into(),
            "```\ncode\n``` tail\nmore\n```\nout".into(),
            "~~~ruby\n# unclosed\nputs :canary\n".into(),
            "## C#\n### Trailing ###\n##\n#42 is a task\n".into(),
            "Setext A\n========\nSetext B\n--------\ntext\n\n---\n\n===\n".into(),
            "1. Outer\n   - Inner\n         code    with columns\n\n    - not a list\n".into(),
            "<div class=\"x\">HTML</div>\n\n[Link](https://example.com/a_b_c)\n".into(),
            "a ` b `` c ** d * e ***f*** *g **h** i* 2*3*4 C:\\dir\\\nnext\n".into(),
            "> quoted\n> - one\n> - two\n>\n> ```\n> code\n".into(),
            format!("{} tail", "\u{644}\u{627}".repeat(60)),
            format!("{}\n", "\u{1f469}\u{200d}\u{1f4bb}".repeat(40)),
            format!("| a | {} |\n", "V".repeat(200)),
        ]
        .into()
    }

    /// Nothing in a body is lost and nothing runs past the edge: every letter
    /// and digit comes back in order, at every width a screen gives a doc.
    #[test]
    fn every_word_of_an_awkward_body_is_on_a_line_that_fits() {
        let words = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        for body in awkward() {
            for width in [38, 48, 78, 118] {
                let lines = text_of(&doc_lines(&body, width, true));
                assert_eq!(words(&lines.concat()), words(&body), "{width}: {lines:#?}");
                for l in &lines {
                    assert!(task_row::cells(l) <= width, "{width}: {l:?}");
                }
            }
        }
    }

    /// A fence closes only on its own kind, as long and bare.
    #[test]
    fn a_fence_closes_on_one_as_long() {
        let lines = doc_lines(&awkward()[2], 60, true);
        let code: Vec<&str> = lines
            .iter()
            .filter(|l| l[0].0 == Ink::Code)
            .map(|l| l[0].1.as_str())
            .collect();
        assert_eq!(code, ["# comment", "```", "# C#", "```python", "raw"]);
        assert!(text_of(&lines).contains(&"Outside".to_string()));
    }

    /// Both spellings of a heading, and a name that ends in the mark.
    #[test]
    fn headings_keep_their_words_and_an_underlined_line_is_one() {
        let of = |body: &str| doc_lines(body, 60, true)[0].clone();
        assert_eq!(of("## C#"), [(Ink::Heading(2), "C#".to_string())]);
        assert_eq!(of("## Done ##"), [(Ink::Heading(2), "Done".to_string())]);
        assert_eq!(of("Title\n====="), [(Ink::Heading(1), "Title".to_string())]);
        assert_eq!(of("Part\n-----"), [(Ink::Heading(2), "Part".to_string())]);
        assert_eq!(of("=====\n"), [(Ink::Text, "=====".to_string())]);
    }

    /// Code indented under a step keeps its columns, and so does a line that
    /// only looks like a list item.
    #[test]
    fn indented_code_is_read_before_a_list_marker() {
        let lines = doc_lines(&awkward()[7], 60, true);
        let code: Vec<String> = lines
            .iter()
            .filter(|l| l.first().is_some_and(|(i, _)| *i == Ink::Code))
            .map(|l| l[0].1.clone())
            .collect();
        assert_eq!(code, ["         code    with columns"]);
        let lines = doc_lines("Run:\n\n    - not  a list\n", 60, true);
        assert_eq!(lines[2], [(Ink::Code, "    - not  a list".to_string())]);
    }

    /// A megabyte of markers with no partner, of tabs, and of steps. Reading
    /// one of these took time in the square of its length, minutes for the
    /// first: a test run that seems to hang here is this test failing.
    #[test]
    fn a_large_body_is_laid_out_in_one_pass() {
        const MB: usize = 1_000_000;
        for unit in [
            "*word ",
            "**word ",
            "` a `` b ``` c ",
            "\tab",
            "1. Check the ferry.\n",
        ] {
            let body = unit.repeat(MB / unit.len());
            assert!(doc_lines(&body, 54, true).len() > MB / 200, "{unit:?}");
        }
    }

    /// The underline of a heading runs on between its words.
    #[test]
    fn a_heading_is_one_run() {
        let lines = doc_lines("### Check the offline copy", 60, true);
        assert!(
            lines[0].iter().all(|(i, _)| *i == Ink::Heading(3)),
            "{lines:?}"
        );
    }

    /// The preview is the first paragraph, not the steps after it, and a body
    /// that opens with its own title does not say it twice.
    #[test]
    fn the_preview_is_the_first_paragraph_and_never_the_title_again() {
        let body = "# Deploy checklist\n\nRun this first.\n\n1. Tag it.\n";
        assert_eq!(lead_of(body), "Run this first.");
        assert_eq!(lead_of("# Only a heading\n"), "Only a heading");
        let mut a = app();
        a.set_body("a", body);
        for enter in [false, true] {
            if enter {
                a.on_key(press(KeyCode::Enter));
            }
            a.observe(120, 24);
            let screen = all(&draw(&a, 120, 24));
            assert_eq!(screen.matches("Deploy checklist").count(), 1, "{screen}");
        }
    }

    /// `#42` at the start of a line is a task, not a heading.
    #[test]
    fn a_hash_without_a_space_is_not_a_heading() {
        assert_eq!(
            text_of(&doc_lines("#42 is late", 60, true)),
            ["#42 is late"]
        );
    }

    /// The reader shows a doc whole: a code line or a link longer than the
    /// screen goes on under itself. Both used to end in an ellipsis.
    #[test]
    fn nothing_in_a_body_is_cut() {
        let url = format!("https://example.com/{}", "a".repeat(80));
        let code = format!("    --out {}", "b".repeat(60));
        let body = format!(
            "See {url} first.\n\n```sh\n{code}\n```\n\n| a | {} |\n",
            "c".repeat(60)
        );
        let lines = text_of(&doc_lines(&body, 40, true));
        let flat: String = lines.iter().map(|l| l.trim()).collect();
        assert!(flat.contains(&url), "{lines:?}");
        assert!(flat.contains(&"b".repeat(60)), "{lines:?}");
        assert!(flat.contains(&"c".repeat(60)), "{lines:?}");
        assert!(lines.iter().all(|l| render::width(l) <= 40), "{lines:?}");
        assert!(
            lines.iter().any(|l| l.starts_with("    --out")),
            "{lines:?}"
        );
    }

    /// Indented code, a table and a quote keep their lines apart.
    #[test]
    fn a_table_a_quote_and_indented_code_keep_their_shape() {
        let body = "Intro\n\n    let a = 1;\n\tlet b = 2;\n\n| Pier | Who |\n|---|---|\n| East | Noor |\n\n> Roll back\n> first.\n";
        assert_eq!(
            text_of(&doc_lines(body, 60, true)),
            [
                "Intro",
                "",
                "    let a = 1;",
                "    let b = 2;",
                "",
                "| Pier | Who |",
                "|---|---|",
                "| East | Noor |",
                "",
                "│ Roll back first.",
            ]
        );
    }

    /// Markers go only where they are markers: arithmetic and a lone `**`
    /// stay as typed.
    #[test]
    fn only_paired_markers_are_taken_out() {
        let read = |s: &str| text_of(&doc_lines(s, 80, true)).join("");
        assert_eq!(read("the *release* shift"), "the release shift");
        assert_eq!(read("2*3*4 and 2**3 and `a*b`"), "2*3*4 and 2**3 and a*b");
        assert_eq!(read("**`tasqx`** runs"), "tasqx runs");
        assert_eq!(read("an `open tick"), "an `open tick");
    }

    const LONG: &str = "# Deploy checklist\n\nRun the smoke tests first, and only then tell the harbor office that the winter timetable is on its way to every display.\n\n1. one\n";

    /// Task #76: only the selected doc is previewed, and neither its source
    /// nor its ID is in the list at any size.
    #[test]
    fn only_the_selected_doc_is_previewed_and_the_list_names_no_source() {
        for (w, h) in [(56, 16), (80, 24), (120, 36)] {
            let mut a = app();
            a.set_body("a", LONG);
            a.observe(w, h);
            let screen = all(&draw(&a, w, h));
            assert!(screen.contains("Run the smoke tests first"), "{screen}");
            assert!(!screen.contains("Write them for users"), "{screen}");
            assert!(!screen.contains("docs/notes.md"), "{screen}");
            assert!(
                screen.contains("4 docs") && screen.contains("2d ago"),
                "{screen}"
            );
        }
        // Under the preview pane's width the preview opens under the title.
        let mut a = app();
        a.set_body("a", LONG);
        a.observe(56, 16);
        let buf = draw(&a, 56, 16);
        let y = (0..16).find(|&y| row(&buf, y).contains("▸ Deploy checklist"));
        assert!(
            row(&buf, y.unwrap() + 1).contains("Run the smoke"),
            "{}",
            all(&buf)
        );
    }

    /// The selected title is read whole, on the band, where its neighbours
    /// are cut to a line.
    #[test]
    fn the_selected_title_wraps() {
        let long = "Owner ruling: the offline timetable keeps the last update time on screen";
        let mut a = App::new(
            vec![doc("a", long, None, "x"), doc("b", long, None, "y")],
            true,
        );
        a.observe(56, 16);
        let screen = all(&draw(&a, 56, 16));
        assert_eq!(screen.matches("on screen").count(), 1, "{screen}");
        assert_eq!(screen.matches('…').count(), 1, "{screen}");
    }

    /// Source, whole ID and creation date come after the body, not before it.
    #[test]
    fn the_facts_about_a_doc_follow_its_body() {
        let id = "db5b5fab-8f4d-4e27-9da1-494c73cf256d";
        let source = "docs/operations/releases/ferry-release-checklist-winter-season-2026-2027.md";
        for (w, h) in [(40, 12), (56, 16), (80, 24), (120, 36)] {
            let mut d = doc(id, "Ferry release checklist", Some("harbor"), "x");
            d.source = source.to_string();
            let mut a = App::new(vec![d], true);
            let steps: String = (1..=60).map(|n| format!("{n}. step {n}\n")).collect();
            a.set_body(id, &format!("# Ferry release checklist\n\n{steps}"));
            a.observe(w, h);
            a.on_key(press(KeyCode::Enter));
            a.observe(w, h);
            let top = all(&draw(&a, w, h));
            assert!(top.contains("1. step 1"), "{top}");
            assert!(
                !top.contains("db5b5fab") && !top.contains("operations"),
                "{top}"
            );
            assert_eq!(top.matches("Ferry release checklist").count(), 1, "{top}");
            // Every step is on some page on the way down.
            let mut seen = top.clone();
            for _ in 0..80 {
                a.on_key(press(KeyCode::Char(' ')));
                a.observe(w, h);
                seen.push_str(&all(&draw(&a, w, h)));
            }
            for n in 1..=60 {
                assert!(
                    seen.contains(&format!("{n}. step {n} ")),
                    "{w}x{h}: step {n}"
                );
            }
            let end = draw(&a, w, h);
            let joined: String = (0..h).map(|y| row(&end, y).trim().to_string()).collect();
            assert!(joined.contains(id), "{}", all(&end));
            assert!(joined.contains(source), "{}", all(&end));
            assert!(joined.contains("9 Sep"), "{}", all(&end));
        }
    }

    /// A list of one project says which: the rows do not.
    #[test]
    fn a_scoped_list_names_its_project() {
        for (w, h) in [(56, 16), (120, 36)] {
            let mut a = app().scoped(Some("infra"));
            a.observe(w, h);
            let head = row(&draw(&a, w, h), 0);
            assert!(head.contains("4 docs · project infra"), "{head}");
        }
    }

    /// Esc comes back to the same rows under the same search.
    #[test]
    fn esc_restores_the_filtered_list() {
        for (w, h) in [(56, 16), (120, 36)] {
            let mut a = app();
            a.observe(w, h);
            a.on_key(press(KeyCode::Char('/')));
            typed(&mut a, "infra");
            a.on_key(press(KeyCode::Enter));
            a.on_key(press(KeyCode::Char('j')));
            let id = a.selected().unwrap().id.clone();
            a.set_body(&id, LONG);
            let before = all(&draw(&a, w, h));
            a.on_key(press(KeyCode::Enter));
            a.observe(w, h);
            a.on_key(press(KeyCode::Char('G')));
            a.on_key(press(KeyCode::Esc));
            assert_eq!(all(&draw(&a, w, h)), before);
        }
    }
}
