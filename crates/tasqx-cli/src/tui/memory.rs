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

pub(crate) mod body;
pub(crate) mod draw;
mod keys;

use std::collections::HashMap;
use std::rc::Rc;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::render;
use crate::tui::browser::{fit_units, window, Cols, Unit};
use crate::tui::list::{ListState, Mode};
use crate::tui::task_row::{self, cells};
use crate::tui::{self, fuzzy};
use body::{doc_lines, join, lead_of, words_of, wrap, DocLine, Ink};
pub use draw::render;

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
        // Typing, AltGr's Ctrl+Alt is how a character arrives (task #168).
        let ctrl = if self.ls.mode == Mode::Search {
            tui::ctrl_chord(&key)
        } else {
            key.modifiers.contains(KeyModifiers::CONTROL)
        };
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
            let lead = task_row::title_lines(&draw::lead(self, d), room, most, self.unicode);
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

#[cfg(test)]
mod tests;
