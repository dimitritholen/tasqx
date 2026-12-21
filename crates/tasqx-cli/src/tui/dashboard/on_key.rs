//! What each key does.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Action, App, WINDOW_CHOICES};
use super::focus::panel_of_digit;
use super::model::{self, PanelId};

impl App {
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Windows crossterm sends a Release for every Press. Without this
        // filter every `j` scrolls two rows and every `?` toggles help back
        // shut — the bug `pick` and `settings` have each shipped once.
        if key.kind != KeyEventKind::Press {
            return None;
        }
        self.status.clear();

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            // Ctrl-C quits outright, help open or not: it is never "close the
            // overlay". Nothing else takes a modifier — unlike `pick` there is
            // no query line here, so plain printable keys are all commands.
            return match key.code {
                KeyCode::Char('c') => Some(Action::Quit),
                _ => None,
            };
        }

        // The overlay is MODAL, and it says so on its own last line: "any key
        // closes this". It used to be a lie in both directions — only `?`, `q`
        // and `esc` closed it, and every other key fell through and acted on
        // the screen behind it. `2` moved a focus nobody could see, `j` scrolled
        // a hidden panel, `p` opened the picker over the top of the help text,
        // and `l` left the dashboard from behind a modal the reader was still
        // looking at.
        //
        // Ctrl-C is the exception and is handled above: it is never "close the
        // overlay", it is always "close the program".
        //
        // The detail card is modal on exactly those terms, and is checked in
        // the same place so the two can never be open at once.
        if self.help.on_key(&key) {
            return None;
        }
        // #228.11: the detail overlay used to close on ANY key, which made it
        // impossible to scroll: `j` inside it closed the overlay instead of
        // moving down, and every annotation was truncated to one line with no
        // way to see the rest — usually the half of the answer to "why is
        // this blocked" that mattered. Scrolling keys now stay inside the
        // overlay; only esc, `q` and ctrl-c (handled above) leave it.
        if self.detail.is_some() {
            self.detail_scroll = self.detail_scroll.min(self.detail_max.get());
            return match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.detail_scroll = self
                        .detail_scroll
                        .saturating_add(1)
                        .min(self.detail_max.get());
                    None
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                    None
                }
                KeyCode::PageDown => {
                    self.detail_scroll = self
                        .detail_scroll
                        .saturating_add(10)
                        .min(self.detail_max.get());
                    None
                }
                KeyCode::PageUp => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(10);
                    None
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.detail = None;
                    None
                }
                // The help opens over the card, and closing it comes back to
                // the card where it was.
                KeyCode::Char('?') => {
                    self.help.open();
                    None
                }
                _ => None,
            };
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Some(Action::Quit),
            KeyCode::Char(c @ '1'..='8') => {
                let id = panel_of_digit(c as u8 - b'0')?;
                if self.reachable(id) {
                    self.aim(id);
                } else if self.order.contains(&id) {
                    self.status = format!("{} does not fit at this size", id.title());
                } else {
                    // A DIFFERENT refusal, and conflating the two sent readers
                    // off resizing a window that was never the problem: this
                    // panel is not in `dashboard.panels`, so no terminal is
                    // ever big enough to bring it back. Name the setting —
                    // it is the only thing that fixes this.
                    self.status = format!("{} is not in dashboard.panels", id.title());
                }
                None
            }
            KeyCode::Tab => {
                self.step(1);
                None
            }
            KeyCode::BackTab => {
                self.step(-1);
                None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                let max = self.rows_in(self.focus).saturating_sub(1);
                let cur = self.cursor_of(self.focus);
                self.set_cursor(self.focus, (cur + 1).min(max));
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                // Saturating, not `- 1`: an underflow here panics inside a raw
                // mode alt screen, where the message is wiped before it can be
                // read.
                let cur = self.cursor_of(self.focus);
                self.set_cursor(self.focus, cur.saturating_sub(1));
                None
            }
            KeyCode::Char('g') => {
                self.set_cursor(self.focus, 0);
                None
            }
            KeyCode::Char('G') => {
                let max = self.rows_in(self.focus).saturating_sub(1);
                self.set_cursor(self.focus, max);
                None
            }
            KeyCode::Char('r') => Some(Action::Refresh),
            // #228.10: `R` used to write its confirmation into the SAME
            // transient slot the key legend shares, so the legend — the only
            // always-visible discoverability the screen has — never came
            // back once the reader had used the toggle. The state now lives
            // in its own always-drawn corner (`draw_footer`'s right-aligned
            // cell) instead of displacing the legend.
            KeyCode::Char('R') => {
                self.auto_refresh = !self.auto_refresh;
                None
            }
            // PROJECTS first (#204): `row_at` is a `Task` reader and answers
            // `None` on every PROJECTS row on purpose, which used to fall
            // straight into "has no row to open" — silence from a panel that
            // draws a row cursor and a project plainly under it. D62's scope
            // strip is the fuller answer; until it lands, `⏎` here leaves and
            // prints the working set filtered to the row, the shape `l`
            // already uses unfiltered.
            KeyCode::Enter if self.focus == PanelId::Projects => {
                match model::project_at(&self.dash, self.focus, self.cursor_of(self.focus)) {
                    // `filter::quote` and not a raw `{name}`: a project name
                    // may hold a space or a quote (the same composition
                    // `chart burndown --project` does). The D62 scope strip
                    // is the eventual answer; until it lands `⏎` leaves and
                    // prints the working set filtered to the row (#204).
                    Some(Some(name)) => Some(Action::List(vec![format!(
                        "project:{}",
                        tasqx_core::filter::quote(name)
                    )])),
                    // The "(none)" bucket: a real row, but `project:VALUE`
                    // cannot select "no project", so there is nothing to
                    // filter to either.
                    Some(None) => {
                        self.status = "(none) has no project name to filter by".into();
                        None
                    }
                    None => {
                        self.status = format!("{} has no row to open", self.focus.title());
                        None
                    }
                }
            }
            KeyCode::Enter => {
                match model::row_at(&self.dash, self.focus, self.cursor_of(self.focus)) {
                    Some(t) => Some(Action::Detail(t.short_id)),
                    // Named, not silent. A key that advertises itself in the footer
                    // and then does nothing is this repository's recurring
                    // silent-drop shape, and the digit refusals already answer the
                    // same question the same way.
                    None => {
                        self.status = format!("{} has no row to open", self.focus.title());
                        None
                    }
                }
            }
            KeyCode::Char('p') => Some(Action::Pick(self.focused_scope())),
            KeyCode::Char('N') => Some(Action::Notes),
            KeyCode::Char('l') => Some(Action::List(self.focused_scope())),
            KeyCode::Char('?') => {
                self.help.open();
                None
            }
            // What RECENT was a panel for. Re-sorting is a rebuild of the
            // grouping as well as the rows — under `touched` there is no
            // grouping at all — so it goes through the model rather than
            // shuffling what is already drawn.
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.dash.tasks = model::group_tasks(
                    self.dash
                        .tasks
                        .groups
                        .iter()
                        .flat_map(|g| g.rows.iter().cloned())
                        .collect(),
                    self.dash.now,
                    self.sort,
                );
                self.status = format!("sorted by {}", self.sort.label());
                None
            }
            // The window changes which events are fetched (D59's `from`), so it
            // must re-read. A `w` that only relabelled the axis would lie.
            KeyCode::Char('w') => {
                self.window = (self.window + 1) % WINDOW_CHOICES.len();
                Some(Action::Refresh)
            }
            _ => None,
        }
    }
}
