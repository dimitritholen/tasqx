//! The interactive settings screen: `tasqx config edit` (DESIGN.md D26).
//!
//! [`App`] is a pure state machine — it owns the selection, the edit mode and
//! the pending value, and `on_key` touches neither the terminal nor the
//! filesystem. It answers a key press with an [`Action`] the caller performs.
//! [`render`] takes `&App` and a `Frame` and decides nothing.
//!
//! That split is what earns this screen its tests. It also buys the feature the
//! screen exists for: because `preview_theme` reports the theme the *current
//! state* implies — the candidate under the picker cursor, not the saved value —
//! the caller can reload the theme every frame and the user sees a theme before
//! committing to it. A config file can never do that.

use std::collections::BTreeMap;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::config::{self, Choices, Home, Kind, Setting};
use crate::tui::help;

mod keys;
mod list_page;
mod screen;
mod sync;
mod sync_page;

pub use screen::render;
pub use sync::{SyncForm, SyncInfo};

use list_page::{set_with, shown_value};
use sync::{Question, TYPED};

/// One editable line: a registry entry plus what it currently resolves to.
///
/// The `Setting` is borrowed from `config::SETTINGS` rather than copied field by
/// field, so the screen cannot drift from the registry: it has no name, default
/// or summary of its own to get wrong.
pub struct Row {
    pub setting: &'static Setting,
    pub value: String,
    /// The layer that supplied `value`, already labelled by `Source::label`.
    pub source: String,
    /// The acceptable values, when the registry declared a closed set. Supplied
    /// by the caller because the theme list is a filesystem question and `App`
    /// does no I/O.
    pub choices: Vec<String>,
}

/// What the screen is doing right now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    Browse,
    /// An inline picker is open over the selected row's `choices`.
    Pick {
        cursor: usize,
    },
    /// `c` (connect): choosing among the `tasqx-remote-*` connectors found on
    /// PATH.
    SyncPick {
        names: Vec<String>,
        cursor: usize,
    },
    /// The connector's own fields, followed by the sync passphrase twice —
    /// the same values `tasqx sync setup` collects off argv/env/prompt
    /// (D201), collected here off this form instead (D233).
    SyncForm(SyncForm),
    /// `d` (disconnect): confirm before removing `<store>.sync.json` and
    /// `<store>.sync.key`. The question says what goes, what stays and that
    /// the remote is not touched ([`confirm_body`]).
    SyncConfirmDisconnect,
}

/// An intent for the caller to carry out. `App` never writes anything itself.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Persist `value` for `key` through `config::write_value`, then report the
    /// re-resolved result back via [`App::refresh`].
    Save {
        key: &'static str,
        value: String,
    },
    Quit,
    /// `c`: list the `tasqx-remote-*` connectors on PATH.
    SyncListConnectors,
    /// A name chosen from that list: ask it to `describe` itself.
    SyncDescribe {
        name: String,
    },
    /// The form's last field, submitted: the SAME write `tasqx sync setup`
    /// performs (`sync::apply_setup`), never a second implementation of it.
    SyncSubmit {
        name: String,
        values: BTreeMap<String, String>,
        passphrase: String,
    },
    /// `s`: run the same `tasqx sync` the command runs.
    SyncNow,
    /// The disconnect confirm's `y`: remove `<store>.sync.json` and
    /// `<store>.sync.key`. The remote is untouched.
    SyncDisconnect,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Action::Save { key, value } => f
                .debug_struct("Save")
                .field("key", key)
                .field("value", value)
                .finish(),
            Action::Quit => f.write_str("Quit"),
            Action::SyncListConnectors => f.write_str("SyncListConnectors"),
            Action::SyncDescribe { name } => {
                f.debug_struct("SyncDescribe").field("name", name).finish()
            }
            Action::SyncSubmit { name, values, .. } => f
                .debug_struct("SyncSubmit")
                .field("name", name)
                .field("keys", &values.keys())
                .field("values", &TYPED)
                .field("passphrase", &TYPED)
                .finish(),
            Action::SyncNow => f.write_str("SyncNow"),
            Action::SyncDisconnect => f.write_str("SyncDisconnect"),
        }
    }
}

/// Whether `key` is Ctrl-C, which leaves from every mode. Not with Alt:
/// ctrl+alt is AltGr on Windows, and with it `c` is a character like any other.
pub(crate) fn interrupts(key: &KeyEvent) -> bool {
    key.kind == KeyEventKind::Press
        && key.code == KeyCode::Char('c')
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
}

/// Whether Ctrl or Alt is down, which makes a key another key than its letter.
fn chorded(key: &KeyEvent) -> bool {
    key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

pub struct App {
    pub rows: Vec<Row>,
    pub selected: usize,
    pub mode: Mode,
    /// The last thing that happened, shown above the Sync line. Empty at
    /// startup.
    pub status: String,
    /// Whether `status` reports something that did not work, for its colour.
    /// The words say it too.
    trouble: bool,
    /// The value of the `Save` the caller is performing. The row keeps what
    /// is in force until [`App::refresh`] reports the write, so a failed one
    /// never leaves a value on screen that is not on disk.
    saving: Option<String>,
    /// Index of the row whose values are themes, if any. Resolved once from
    /// `Choices::Themes` so neither `on_key` nor `preview_theme` has to test a
    /// setting key by name.
    theme_row: Option<usize>,
    /// The Sync section (#884). Separate from `rows`: it is not a registered
    /// setting, has no `config.toml` home, and its own three keys (`c`/`s`/
    /// `d`) act outside the row picker's Enter/toggle vocabulary.
    pub sync: SyncInfo,
    /// The help screen `?` opens (D302).
    help: help::State,
    question: Question,
    /// Why the theme under the cursor cannot be used, when it cannot.
    problem: Option<String>,
}

impl App {
    pub fn new(rows: Vec<Row>, sync: SyncInfo) -> Self {
        // The module's own invariant, owned HERE instead of asserted in
        // comments at three call sites: `row()` and the renderer index
        // `rows[selected]` unconditionally, so an empty screen must fail loud
        // at construction — before raw mode — not as an index panic mid-frame
        // inside the alt screen. Unreachable in practice: the rows come from
        // the SETTINGS registry, which is non-empty and gate-tested.
        assert!(
            !rows.is_empty(),
            "the settings screen needs at least one row to select"
        );
        let theme_row = rows
            .iter()
            .position(|r| r.setting.choices == Choices::Themes);
        App {
            rows,
            selected: 0,
            mode: Mode::Browse,
            status: String::new(),
            trouble: false,
            saving: None,
            theme_row,
            sync,
            help: help::State::default(),
            question: Question::default(),
            problem: None,
        }
    }

    /// The theme under the cursor of the open theme list.
    pub fn candidate_theme(&self) -> Option<&str> {
        match self.mode {
            Mode::Pick { cursor } if self.theme_row == Some(self.selected) => {
                self.row().choices.get(cursor).map(String::as_str)
            }
            _ => None,
        }
    }

    /// Why that theme cannot be used, or `None` when it can. The caller knows:
    /// it reads the file.
    pub fn candidate_problem(&mut self, why: Option<String>) {
        self.problem = why;
    }

    /// Whether `key` asks for something, so that holding it down must not ask
    /// again: it writes, answers, or starts a sync.
    pub fn acts_once(&self, key: &KeyEvent) -> bool {
        match key.code {
            KeyCode::Enter => true,
            KeyCode::Char(c) => {
                !self.is_typing() && matches!(c.to_ascii_lowercase(), 'y' | 's' | 'd' | 'c')
            }
            _ => false,
        }
    }

    #[cfg(test)]
    fn help_open(&self) -> bool {
        self.help.is_open()
    }

    fn say(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.trouble = false;
    }

    /// [`App::say`], for what did not work.
    pub fn warn(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.trouble = true;
    }

    /// The `Save` for the selected row, remembered until its result is in.
    fn save(&mut self, value: String) -> Action {
        self.saving = Some(value.clone());
        Action::Save {
            key: self.row().setting.key,
            value,
        }
    }

    fn row(&self) -> &Row {
        &self.rows[self.selected]
    }

    /// The theme the screen should be drawn in right now.
    ///
    /// While the picker is open over the theme row this is the candidate under
    /// the cursor, NOT the saved value — that is the live preview, and it is the
    /// reason this screen exists rather than a line in the manual telling people
    /// to edit `config.toml`.
    pub fn preview_theme(&self) -> Option<&str> {
        let i = self.theme_row?;
        match self.candidate_theme() {
            // One that cannot be drawn is not previewed: the loader's fallback
            // would pass for it.
            Some(name) if self.problem.is_none() => Some(name),
            _ => Some(self.rows[i].value.as_str()),
        }
    }

    /// The candidate list of the selected row (empty when it has none).
    fn candidates(&self) -> &[String] {
        &self.row().choices
    }

    /// Fold one key press into the state, returning what the caller must do.
    ///
    /// Pure: no terminal, no filesystem, no environment. Everything that needs
    /// the outside world comes back as an [`Action`].
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Windows sends a Release event for every Press. Without this filter
        // every keystroke is applied twice — Down skips a row, Enter opens the
        // picker and immediately commits. The filter lives here rather than in
        // the event loop so it is covered by a test instead of by a person on
        // Windows noticing the cursor jumping.
        if key.kind != KeyEventKind::Press {
            return None;
        }
        // Ctrl-C is an unconditional exit at every level, including mid-edit.
        if interrupts(&key) {
            return Some(Action::Quit);
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return None;
        }
        // Not in the form, where `?` is a character of a value, nor in the
        // disconnect confirm, where every key but `y` cancels.
        if key.code == KeyCode::Char('?')
            && matches!(
                self.mode,
                Mode::Browse | Mode::Pick { .. } | Mode::SyncPick { .. }
            )
        {
            self.help.open();
            return None;
        }
        // No binding outside the form has Ctrl or Alt in it, and Ctrl+S must
        // not sync because `s` does.
        if chorded(&key) && !self.is_typing() && !self.is_asking() {
            return None;
        }
        match &self.mode {
            Mode::Browse => self.on_key_browse(key.code),
            Mode::Pick { cursor } => {
                let cursor = *cursor;
                self.on_key_pick(key.code, cursor)
            }
            Mode::SyncPick { .. } => self.on_key_sync_pick(key.code),
            Mode::SyncForm(_) => self.on_key_sync_form(key),
            Mode::SyncConfirmDisconnect => self.on_key_sync_confirm(key),
        }
    }

    fn on_key_browse(&mut self, code: KeyCode) -> Option<Action> {
        match code {
            // #228.8: a move clears the status, or the OLD setting's result
            // would be read against the NEW one's row.
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.status.clear();
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                // saturating_sub on an empty rows vec would underflow; rows is
                // never empty in practice (SETTINGS is non-empty) but the
                // arithmetic must not depend on that.
                self.selected = (self.selected + 1).min(self.rows.len().saturating_sub(1));
                self.status.clear();
                None
            }
            KeyCode::Esc | KeyCode::Char('q') => Some(Action::Quit),
            KeyCode::Enter => self.begin_edit(),
            KeyCode::Char('c') => {
                self.status.clear();
                Some(Action::SyncListConnectors)
            }
            KeyCode::Char('s') => {
                // An unreadable state is still asked for: the sync itself
                // reports what is wrong with the file.
                if self.sync.connector.is_none() && self.sync.problem.is_none() {
                    self.warn("sync is not set up; press c to connect");
                    None
                } else {
                    self.say("syncing…");
                    Some(Action::SyncNow)
                }
            }
            KeyCode::Char('d') => {
                match (&self.sync.connector, &self.sync.problem) {
                    (None, Some(why)) => self.warn(why.clone()),
                    (None, None) if !self.sync.key_left => self.warn("sync is not set up"),
                    _ => {
                        // The question owns the screen: a result left over
                        // from before it is not part of it.
                        self.status.clear();
                        self.question = Question::default();
                        self.mode = Mode::SyncConfirmDisconnect;
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Enter on the selected row: toggle, open a picker, or explain why not.
    fn begin_edit(&mut self) -> Option<Action> {
        let s = self.row().setting;
        // A store-homed setting is shown because leaving it out would make the
        // screen disagree with `config list` about how many settings exist. It
        // is not editable here, and the explanation is the registry's one
        // wording, so it matches what `config set` says.
        if s.home == Home::Store {
            self.warn(config::store_home_message(s));
            return None;
        }
        if s.kind == Kind::Bool {
            let next = if self.row().value == "true" {
                "false"
            } else {
                "true"
            };
            return Some(self.save(next.to_string()));
        }
        if !self.candidates().is_empty() {
            // Open on the current value so the first thing the user sees is
            // where they already are, not the top of an unrelated list.
            let cursor = self
                .candidates()
                .iter()
                .position(|c| *c == self.row().value)
                .unwrap_or(0);
            self.mode = Mode::Pick { cursor };
            self.status.clear();
            return None;
        }
        // A row with no closed value set and nothing to toggle. `otlp.port`
        // (Toml + Uint + Free) and `daemon.idle_timeout` (Toml + Minutes + Free)
        // land here: reachability turns on an empty `choices` list, not on the
        // kind, which is what the earlier "`default_project` is the only
        // Str + Free entry" reasoning missed.
        // Say where to set it instead of doing nothing, because a silent no-op
        // on Enter reads as a broken screen.
        self.warn(format!("not changed here: {}", set_with(s)));
        None
    }

    fn on_key_pick(&mut self, code: KeyCode, cursor: usize) -> Option<Action> {
        let last = self.candidates().len().saturating_sub(1);
        // What was said was about the value left behind.
        self.status.clear();
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::Pick {
                    cursor: cursor.saturating_sub(1),
                };
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::Pick {
                    cursor: (cursor + 1).min(last),
                };
                None
            }
            // Esc and q close the PICKER, not the app. Quitting outright from a
            // picker would throw away a deliberate navigation and, worse, leave
            // the user unsure whether the theme they were previewing got saved.
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Browse;
                let row = self.row();
                let kept = format!("kept {} = {}", row.setting.key, shown_value(row));
                self.say(kept);
                None
            }
            KeyCode::Enter => {
                let value = self.candidates().get(cursor)?.clone();
                if self.problem.is_some() {
                    self.warn(format!("not saved: {value} cannot be used"));
                    return None;
                }
                self.mode = Mode::Browse;
                Some(self.save(value))
            }
            _ => None,
        }
    }

    /// Report the re-resolved value after the caller performed a `Save`.
    ///
    /// The caller re-runs `config::resolve`, so a `TASQX_THEME` that still
    /// outranks `config.toml` is reported honestly instead of the screen
    /// claiming a write took effect that the user will not see on their next
    /// command.
    pub fn refresh(&mut self, key: &str, value: String, source: String) {
        let Some(row) = self.rows.iter_mut().find(|r| r.setting.key == key) else {
            return;
        };
        row.value = value.clone();
        row.source = source.clone();
        let written = self.saving.take().unwrap_or_else(|| value.clone());
        if source == "config.toml" {
            self.say(format!("saved {key} = {value}"));
        } else {
            self.warn(format!(
                "saved {written} to config.toml, but {source} still wins: {key} = {value}"
            ));
        }
    }

    /// Report a failed `Save`. The write is the one part that can fail for
    /// reasons the state machine cannot see (an unparseable `config.toml`, a
    /// read-only directory). The row still shows what is in force.
    pub fn report_error(&mut self, message: String) {
        self.saving = None;
        self.warn(format!("not saved: {message}"));
    }
}

#[cfg(test)]
mod tests;
