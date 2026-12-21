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

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Range;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::columns::{self, Column};
use crate::config::{self, Choices, Home, Kind, Setting};
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::help::{self, Section};
use crate::tui::notes::wrap_body;
use crate::tui::task_row::Ground;
use crate::tui::{first_visible, key_bar, rt_style, Hint, Key, Surface};
use tasqx_core::remote;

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

/// What stands for a typed value in `Debug` output. A form holds secrets, and
/// a panic message or a stray debug print must not carry them (D323).
const TYPED: &str = "<typed>";

/// One connector field, plus what the user has typed into it.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncField {
    pub key: String,
    pub label: String,
    pub secret: bool,
    pub help: String,
    pub help_url: Option<String>,
    pub value: String,
}

impl std::fmt::Debug for SyncField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncField")
            .field("key", &self.key)
            .field("secret", &self.secret)
            .field("value", &TYPED)
            .finish_non_exhaustive()
    }
}

/// The connect form's state: the connector's own fields (from `describe`),
/// then the sync passphrase, asked twice exactly as the terminal prompt
/// asks it (D202, D233) — so a typo is caught here before it is ever sent anywhere.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncForm {
    pub connector: String,
    pub fields: Vec<SyncField>,
    pub cursor: usize,
    pub passphrase: String,
    pub passphrase_again: String,
    /// The connector's own `ok: false` error, or a local check (empty/
    /// mismatched passphrase) — shown inline, with the form kept open.
    pub error: Option<String>,
    /// The field `error` is about, when that is known: it is said there.
    pub error_at: Option<usize>,
}

impl std::fmt::Debug for SyncForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncForm")
            .field("connector", &self.connector)
            .field("fields", &self.fields)
            .field("cursor", &self.cursor)
            .field("passphrase", &TYPED)
            .field("passphrase_again", &TYPED)
            .field("error", &self.error)
            .field("error_at", &self.error_at)
            .finish()
    }
}

impl SyncForm {
    fn new(connector: String, fields: Vec<remote::Field>) -> Self {
        SyncForm {
            connector,
            fields: fields
                .into_iter()
                .map(|f| SyncField {
                    key: f.key,
                    label: f.label,
                    secret: f.secret,
                    help: f.help,
                    help_url: f.help_url,
                    value: String::new(),
                })
                .collect(),
            cursor: 0,
            passphrase: String::new(),
            passphrase_again: String::new(),
            error: None,
            error_at: None,
        }
    }

    /// Say what is wrong with field `at`, there, with the cursor on it.
    fn refuse(&mut self, at: usize, message: impl Into<String>) {
        self.cursor = at;
        self.error = Some(message.into());
        self.error_at = Some(at);
    }

    /// `text` at the end of the focused field, whole or not at all.
    fn enter(&mut self, text: &str) {
        if text.chars().any(char::is_control) {
            self.refuse(
                self.cursor,
                "Not entered: the text holds a line break, a tab or another control character.",
            );
            return;
        }
        let i = self.cursor;
        self.value_mut(i).push_str(text);
        self.error = None;
        self.error_at = None;
    }

    /// The field a connector's refusal is about. The protocol answers with a
    /// sentence (D198), so it is known when there is one field to be wrong,
    /// or the sentence names exactly one, by its key or else by its label.
    fn blamed(&self, message: &str) -> Option<usize> {
        if self.fields.len() == 1 {
            return Some(0);
        }
        let said = message.to_lowercase();
        let names = |word: &str| {
            let word = word.to_lowercase();
            let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            !word.is_empty()
                && said.match_indices(&word).any(|(at, _)| {
                    !part(said[..at].chars().next_back())
                        && !part(said[at + word.len()..].chars().next())
                })
        };
        let only = |named: &dyn Fn(&SyncField) -> bool| {
            let mut hits = (0..self.fields.len()).filter(|&i| named(&self.fields[i]));
            hits.next().filter(|_| hits.next().is_none())
        };
        only(&|f| names(&f.key)).or_else(|| only(&|f| names(&f.label)))
    }

    /// Drop every secret typed, keeping the rest for another try.
    fn forget_secrets(&mut self) {
        for i in 0..self.len() {
            if self.is_secret(i) {
                self.value_mut(i).clear();
            }
        }
    }

    /// The connector's own fields, plus the passphrase asked for twice.
    fn len(&self) -> usize {
        self.fields.len() + 2
    }

    fn is_secret(&self, i: usize) -> bool {
        self.fields.get(i).is_none_or(|f| f.secret)
    }

    fn label(&self, i: usize) -> &str {
        match self.fields.get(i) {
            Some(f) => &f.label,
            None if i == self.fields.len() => "Sync passphrase",
            None => "Confirm passphrase",
        }
    }

    fn value(&self, i: usize) -> &str {
        let n = self.fields.len();
        if let Some(f) = self.fields.get(i) {
            &f.value
        } else if i == n {
            &self.passphrase
        } else {
            &self.passphrase_again
        }
    }

    fn value_mut(&mut self, i: usize) -> &mut String {
        let n = self.fields.len();
        if i < n {
            &mut self.fields[i].value
        } else if i == n {
            &mut self.passphrase
        } else {
            &mut self.passphrase_again
        }
    }
}

/// This store's sync setup, as the Sync section shows it (#884). `App` does
/// no I/O, so every field here is supplied by the caller: it comes from
/// `<store>.sync.json` (and whether `<store>.sync.key` exists), the same
/// files `tasqx sync --status` reads.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct SyncInfo {
    pub connector: Option<String>,
    /// Where that connector keeps the snapshots, when tasqx can tell: the
    /// folder, or the bucket and object key. Never a secret.
    pub target: Option<String>,
    /// [`crate::sync::short_version`]'s eight characters, never the whole
    /// thing — this is a screen a person reads, not a script.
    pub version: Option<String>,
    /// A day, relative to now (`crate::render::day_ago`), not a timestamp —
    /// the same rule `sync --status` follows.
    pub synced_relative: Option<String>,
    pub encrypted: bool,
    /// Why the state or the passphrase could not be read. A file that is
    /// there and unreadable is not "not set up": saying so would send the
    /// reader to connect again over a setup that may only need its file fixed.
    pub problem: Option<String>,
    /// A saved passphrase with no connection beside it: a disconnect or a
    /// connect stopped halfway. `d` removes it.
    pub key_left: bool,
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

/// How much of the disconnect question has been on screen. The frame fills it
/// in, as it does the help's scroll bound, because only the frame knows how
/// the words wrapped; until one was drawn nothing has been read, and `y` has
/// nothing to answer.
#[derive(Default)]
struct Question {
    scroll: Cell<usize>,
    /// The width the lines were wrapped at, how many there are, how many of
    /// them from the top have been shown, and the furthest scroll.
    width: Cell<u16>,
    total: Cell<usize>,
    read: Cell<usize>,
    max: Cell<usize>,
}

impl Question {
    /// The question was laid out in `total` lines of `width`. Laid out anew, it
    /// starts at its top and is read again: other lines are off screen now.
    fn laid_out(&self, width: u16, total: usize) {
        let before = (self.width.replace(width), self.total.replace(total));
        if before != (width, total) {
            self.scroll.set(0);
            self.read.set(0);
        }
    }

    /// `height` lines from `start` were on screen.
    fn saw(&self, start: usize, height: usize) {
        let total = self.total.get();
        // Only what follows on from what was read: a jump has skipped lines.
        if start <= self.read.get() {
            self.read
                .set(self.read.get().max((start + height).min(total)));
        }
        self.max.set(total.saturating_sub(height));
    }

    fn is_read(&self) -> bool {
        self.total.get() > 0 && self.read.get() >= self.total.get()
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

    /// Whether the disconnect question is open.
    pub fn is_asking(&self) -> bool {
        self.mode == Mode::SyncConfirmDisconnect
    }

    /// Whether keys type into a field.
    pub fn is_typing(&self) -> bool {
        matches!(self.mode, Mode::SyncForm(_))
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

    /// Pasted text goes into the focused field of the form, and nowhere else:
    /// it is never read as keys.
    pub fn paste(&mut self, text: &str) {
        if let Mode::SyncForm(form) = &mut self.mode {
            form.enter(text);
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

    fn on_key_sync_pick(&mut self, code: KeyCode) -> Option<Action> {
        let Mode::SyncPick { names, cursor } = &mut self.mode else {
            return None;
        };
        let last = names.len().saturating_sub(1);
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                *cursor = cursor.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                *cursor = (*cursor + 1).min(last);
                None
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Browse;
                self.say("nothing connected");
                None
            }
            KeyCode::Enter => {
                let name = names.get(*cursor)?.clone();
                self.say(format!("asking {name} what it needs…"));
                Some(Action::SyncDescribe { name })
            }
            _ => None,
        }
    }

    /// Esc is handled before the form is even borrowed, so cancelling from
    /// any field never fights the borrow checker over `self.mode` — every
    /// other key needs the form itself.
    fn on_key_sync_form(&mut self, key: KeyEvent) -> Option<Action> {
        if key.code == KeyCode::Esc {
            self.mode = Mode::Browse;
            self.say("nothing connected; what you typed is gone");
            return None;
        }
        let Mode::SyncForm(form) = &mut self.mode else {
            return None;
        };
        let last = form.len().saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::BackTab => {
                form.cursor = form.cursor.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Tab => {
                form.cursor = (form.cursor + 1).min(last);
                None
            }
            KeyCode::Backspace => {
                let i = form.cursor;
                form.value_mut(i).pop();
                form.error = None;
                form.error_at = None;
                None
            }
            // Windows reports AltGr as ctrl+alt, and on a German or Belgian
            // keyboard that is how the backslash of a path is typed.
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    || key.modifiers.contains(KeyModifiers::ALT) =>
            {
                form.enter(c.encode_utf8(&mut [0; 4]));
                None
            }
            KeyCode::Enter if !chorded(&key) => {
                if form.cursor < last {
                    form.cursor += 1;
                    return None;
                }
                // The last field: submitting the whole form. Checked here,
                // before a single byte reaches a connector, exactly like the
                // terminal prompt's own two checks (`collect_passphrase`).
                if form.passphrase.is_empty() {
                    form.refuse(
                        last - 1,
                        "The sync passphrase must have at least one character.",
                    );
                    return None;
                }
                if form.passphrase != form.passphrase_again {
                    form.refuse(last, "The two passphrases differ.");
                    return None;
                }
                form.error = None;
                form.error_at = None;
                let values: BTreeMap<String, String> = form
                    .fields
                    .iter()
                    .map(|f| (f.key.clone(), f.value.clone()))
                    .collect();
                let (name, passphrase) = (form.connector.clone(), form.passphrase.clone());
                self.say(format!("connecting to {name}…"));
                Some(Action::SyncSubmit {
                    name,
                    values,
                    passphrase,
                })
            }
            _ => None,
        }
    }

    /// `y` answers only what has been on screen to its end. Every key that is
    /// not `y`, or not only `y`, keeps sync.
    fn on_key_sync_confirm(&mut self, key: KeyEvent) -> Option<Action> {
        let max = self.question.max.get();
        let at = self.question.scroll.get().min(max);
        match key.code {
            KeyCode::Char('y' | 'Y') if !chorded(&key) => {
                if self.question.is_read() {
                    self.say("disconnecting…");
                    return Some(Action::SyncDisconnect);
                }
                self.warn("read to the end first: j shows more");
            }
            KeyCode::Char('j') | KeyCode::Down if max > 0 && !chorded(&key) => {
                self.question.scroll.set((at + 1).min(max));
                self.status.clear();
            }
            KeyCode::Char('k') | KeyCode::Up if max > 0 && !chorded(&key) => {
                self.question.scroll.set(at.saturating_sub(1));
                self.status.clear();
            }
            _ => {
                self.mode = Mode::Browse;
                let kept = match &self.sync.connector {
                    Some(name) => format!("kept sync through {name}"),
                    None => "kept the saved passphrase".to_string(),
                };
                self.say(kept);
            }
        }
        None
    }

    /// The connector names found on PATH, or the explanation why there are
    /// none — said explicitly rather than opening an empty picker a user
    /// could not act on.
    pub fn sync_names_found(&mut self, names: Vec<String>) {
        if names.is_empty() {
            self.warn("no tasqx-remote-* connector found on PATH (install one first)");
            return;
        }
        self.mode = Mode::SyncPick { names, cursor: 0 };
    }

    /// The chosen connector's own fields, ready for the form.
    pub fn sync_form_ready(&mut self, name: String, fields: Vec<remote::Field>) {
        self.status.clear();
        self.mode = Mode::SyncForm(SyncForm::new(name, fields));
    }

    /// `describe` itself failed (not found, refused, timed out): back to
    /// Browse, the same as any other failed action on this screen.
    pub fn sync_describe_failed(&mut self, message: String) {
        self.mode = Mode::Browse;
        self.warn(format!("not connected: {message}"));
    }

    /// The connector accepted the form and the write landed: the new Sync
    /// section replaces the old one and the form closes.
    pub fn sync_setup_ok(&mut self, info: SyncInfo) {
        let name = info.connector.clone().unwrap_or_default();
        self.sync = info;
        self.mode = Mode::Browse;
        self.say(format!("connected to {name}; s syncs now"));
    }

    /// The connector's own `ok: false` (`refused`), or a failure reaching it:
    /// shown INLINE, with the form kept open and its public fields as typed —
    /// the one thing this screen must not do is throw a half-filled form away
    /// over a rejection the user can probably fix. The secrets are cleared:
    /// they have been handed over, and are not kept for a second try. A
    /// refusal stands at the field it is about, when it says which.
    pub fn sync_setup_failed(&mut self, message: String, refused: bool) {
        self.status.clear();
        if let Mode::SyncForm(form) = &mut self.mode {
            form.forget_secrets();
            match form.blamed(&message).filter(|_| refused) {
                Some(at) => form.refuse(at, message),
                None => {
                    // The first thing to type again.
                    form.cursor = (0..form.len()).find(|&i| form.is_secret(i)).unwrap_or(0);
                    form.error = Some(message);
                    form.error_at = None;
                }
            }
        }
    }

    /// `tasqx sync` ran and something happened either way: the Sync section
    /// is refreshed from what actually landed, and the one-line result sits
    /// in the same footer status every other action on this screen reports
    /// through.
    pub fn sync_now_done(&mut self, info: SyncInfo, one_line: String) {
        self.sync = info;
        self.say(one_line);
    }

    /// `tasqx sync` itself failed: the Sync section is untouched (nothing
    /// landed), and the failure is the status.
    pub fn sync_now_failed(&mut self, message: String) {
        self.warn(format!("sync failed: {message}"));
    }

    /// Both files are gone (or never existed) and the Sync section reports
    /// "not set up" again, the same as a store that was never connected.
    pub fn sync_disconnected(&mut self) {
        self.sync = SyncInfo::default();
        self.mode = Mode::Browse;
        self.say("disconnected; the remote itself is untouched");
    }

    /// The disconnect could not remove a file. `info` is what the store says
    /// now: the first file may be gone while the second is not.
    pub fn sync_disconnect_failed(&mut self, info: SyncInfo, message: String) {
        let left = match (&info.connector, info.key_left) {
            (Some(_), _) if has_key(&info) => "nothing was removed",
            (Some(_), _) => "this store's sync record is still there",
            (None, _) => "the saved passphrase is still there",
        };
        self.warn(format!(
            "not disconnected: {left}, d tries again. {message}"
        ));
        self.sync = info;
        self.mode = Mode::Browse;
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

// ============================================================================
// Rendering
// ============================================================================

/// From this many rows the screen spends blank lines between its parts;
/// below it they go to the list.
const ROOMY: u16 = 20;

/// The styles one frame draws in, resolved once.
struct Look<'a> {
    sty: &'a dyn Fn(&str) -> Style,
    surface: &'a Surface,
    /// The words under the selected line: the context band's own, or `muted`
    /// under a theme that paints no ground.
    context: Style,
    /// The selected line's words: accent and bold, so it is marked by more
    /// than the glyph where colour is gone.
    chosen: Style,
    unicode: bool,
    /// Whether the window has lines to spare ([`ROOMY`]).
    roomy: bool,
}

impl Look<'_> {
    fn marker(&self, on: bool) -> &'static str {
        match (on, self.unicode) {
            (false, _) => "  ",
            (true, true) => "▸ ",
            (true, false) => "> ",
        }
    }

    fn mid(&self) -> &'static str {
        if self.unicode {
            "  ·  "
        } else {
            "  -  "
        }
    }

    /// Our own sentences on a terminal that has no Unicode.
    fn spell(&self, text: &str) -> String {
        if self.unicode {
            text.to_string()
        } else {
            text.replace('…', "...").replace('—', "-")
        }
    }
}

/// A list as lines, each with the ground it takes, and where the reader is in
/// it. Tracked in LINES because the entries are not one line each: the
/// selected one says more under itself, and an open list of values stands
/// under its setting.
struct Listing {
    lines: Vec<(Line<'static>, Ground)>,
    /// The entry being read, from its first line to its last.
    entry: Range<usize>,
    /// The line with the marker, inside `entry`.
    mark: usize,
    /// The line each entry starts at.
    at: Vec<usize>,
    /// The first line to draw, where no marker decides it.
    from: Option<usize>,
}

impl Listing {
    fn new() -> Self {
        Listing {
            lines: Vec::new(),
            entry: 0..0,
            mark: 0,
            at: Vec::new(),
            from: None,
        }
    }

    /// The next line pushed starts an entry.
    fn begin(&mut self) -> usize {
        self.at.push(self.lines.len());
        self.lines.len()
    }

    /// Which entries `height` lines show, when that is not all of them.
    fn range(&self, height: usize, unicode: bool) -> Option<String> {
        let start = self.start(height);
        let first = self.at.iter().filter(|&&l| l < start).count();
        let end = self.at.iter().filter(|&&l| l < start + height).count();
        let dash = if unicode { "–" } else { "-" };
        (end - first < self.at.len()).then(|| {
            let from = if first + 1 < end {
                format!("{}{dash}", first + 1)
            } else {
                String::new()
            };
            format!("{from}{end} of {}", self.at.len())
        })
    }

    fn push(&mut self, spans: Vec<Span<'static>>, ground: Ground) {
        self.lines.push((Line::from(spans), ground));
    }

    /// `text` under the line just pushed, wrapped into `width` cells from
    /// `indent`.
    fn explain(&mut self, text: &str, indent: usize, width: u16, look: &Look) {
        self.explain_in(look.context, text, indent, width, look);
    }

    fn explain_in(&mut self, style: Style, text: &str, indent: usize, width: u16, look: &Look) {
        let room = (width as usize).saturating_sub(indent + 1);
        for line in wrap_body(&look.spell(text), room) {
            self.push(
                vec![Span::raw(" ".repeat(indent)), Span::styled(line, style)],
                Ground::Context,
            );
        }
    }

    /// The first line to draw in `height`: the marked line is always inside,
    /// and so is the whole of its entry when that fits.
    fn start(&self, height: usize) -> usize {
        if let Some(from) = self.from {
            return from.min(self.lines.len().saturating_sub(height));
        }
        let start = first_visible(self.mark, self.lines.len(), height)
            .max(self.entry.end.saturating_sub(height));
        if self.entry.len() <= height {
            start.min(self.entry.start)
        } else {
            start.min(self.mark)
        }
    }

    fn draw(self, frame: &mut Frame, area: Rect, look: &Look) {
        let start = self.start(area.height as usize);
        let shown = self.lines.into_iter().skip(start);
        for (y, (line, ground)) in (area.y..area.bottom()).zip(shown) {
            let row = Rect {
                y,
                height: 1,
                ..area
            };
            frame.render_widget(Paragraph::new(line), row);
            match ground {
                Ground::Selected => look.surface.paint_selected(frame, row),
                Ground::Context => look.surface.paint_context(frame, row),
                Ground::Plain => {}
            }
        }
    }
}

/// Draw the whole screen. Decides nothing: every choice was already made in
/// `App`, and every colour comes from `theme` at `caps`' real depth.
///
/// The mode owns the screen: its title, its list or question, what is said
/// under the selected line, and its keys. The settings' help used to stay in
/// the footer whatever was open, so the connector list and the disconnect
/// question stood over a sentence about the terminal theme (#78).
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let surface = Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if crate::tui::too_small(frame, crate::tui::FLOOR, sty("warn"), caps.unicode) {
        return;
    }
    if app.help.is_open() {
        help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    let look = Look {
        sty: &sty,
        surface: &surface,
        context: if theme.role("surface.context").bg.is_some() {
            surface.context
        } else {
            sty("muted")
        },
        chosen: if caps.ansi {
            sty("accent").add_modifier(Modifier::BOLD)
        } else {
            sty("accent")
        },
        unicode: caps.unicode,
        roomy: frame.area().height >= ROOMY,
    };
    let area = frame.area();
    let settings = matches!(app.mode, Mode::Browse | Mode::Pick { .. });
    let gap = u16::from(look.roomy);

    // What just happened, or what went wrong: whole, above the Sync line. A
    // half-drawn "set it with `tas" is worse than no message.
    let (said, trouble) = match &app.mode {
        // An error that is about a field is said at the field.
        Mode::SyncForm(SyncForm {
            error: Some(e),
            error_at: None,
            ..
        }) => (e.as_str(), true),
        _ => (app.status.as_str(), app.trouble),
    };
    let mut said = wrap_body(&look.spell(said), (area.width as usize).saturating_sub(4));
    said.truncate(area.height as usize / 2);

    // The row above the keys says which part of a list is on screen, as the
    // approved design and `watch` have it. A window with room keeps it blank
    // when everything fits, so nothing moves; a short one gives it to the list.
    let areas = |range: u16| -> [Rect; 8] {
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(gap),
            Constraint::Min(1),
            Constraint::Length(gap),
            Constraint::Length(said.len() as u16),
            // The Sync line belongs to the settings list. Connecting and
            // disconnecting say how sync stands in their own words.
            Constraint::Length(u16::from(settings)),
            Constraint::Length(range),
            Constraint::Length(1),
        ])
        .areas(area)
    };
    let mut at = areas(gap);
    let mut page = page_of(app, &look, at[2]);
    if gap == 0 && page.range.is_some() {
        at = areas(1);
        page = page_of(app, &look, at[2]);
    }
    let [head, _, body, _, said_area, sync_area, range_area, strip] = at;

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" tasqx settings", sty("header")),
            Span::raw("   "),
            Span::styled(screen_fact(app), sty("accent")),
        ])),
        head,
    );

    let [top, list] = Layout::vertical([
        Constraint::Length(page.top.len() as u16),
        Constraint::Min(1),
    ])
    .areas(body);
    frame.render_widget(Paragraph::new(page.top), top);
    if app.is_asking() {
        let height = list.height as usize;
        let start = page.list.start(height);
        app.question.saw(start, height);
    }
    page.list.draw(frame, list, &look);
    if let Some(range) = page.range {
        draw_words(frame, range_area, vec![range], sty("muted"));
    }

    draw_words(
        frame,
        said_area,
        said,
        sty(if trouble { "warn" } else { "accent" }),
    );
    if settings {
        let room = (area.width as usize).saturating_sub(SYNC_LABEL.len() + 4);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("   {SYNC_LABEL}"), sty("table.label")),
                Span::raw(sync_facts(&app.sync, room, look.mid(), caps.unicode)),
            ])),
            sync_area,
        );
    }
    // The strip: the table for the mode on screen, as every other screen
    // draws it (D62, D302). Chosen after the page is drawn, which is what
    // tells whether the question has been read.
    surface.paint_strip(frame, strip);
    frame.render_widget(
        Paragraph::new(Line::from(key_bar(
            keys_for(app),
            area.width,
            None,
            surface.key,
            surface.keys,
            caps.unicode,
        ))),
        strip,
    );
}

/// What the mode puts between the title and the footer: lines that stay, the
/// list that scrolls under them, and which part of it is on screen.
struct Page {
    top: Vec<Line<'static>>,
    list: Listing,
    range: Option<String>,
}

/// The mode's page, laid out for `area`.
fn page_of(app: &App, look: &Look, area: Rect) -> Page {
    let height = area.height as usize;
    let page = |list: Listing, top: Vec<Line<'static>>| Page {
        range: list.range(height.saturating_sub(top.len()).max(1), look.unicode),
        top,
        list,
    };
    match &app.mode {
        Mode::Browse | Mode::Pick { .. } => settings_page(app, look, area),
        Mode::SyncPick { names, cursor } => page(
            connector_list(&app.sync, names, *cursor, area.width, look),
            Vec::new(),
        ),
        Mode::SyncForm(form) => {
            let mut top = Vec::new();
            if look.roomy {
                let what = replaces(&app.sync, &form.connector)
                    .unwrap_or_else(|| connector_purpose(&form.connector).0);
                let room = (area.width as usize).saturating_sub(4);
                top = words(wrap_body(&what, room), (look.sty)("muted"));
                top.push(Line::raw(""));
            }
            page(form_list(form, area.width, look), top)
        }
        Mode::SyncConfirmDisconnect => {
            let mut list = question_list(&app.sync, area.width, height, look);
            app.question.laid_out(area.width, list.lines.len());
            list.from = Some(app.question.scroll.get());
            page(list, Vec::new())
        }
    }
}

/// Lines of plain words from the column the list's own words start in.
fn words(lines: Vec<String>, style: Style) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .map(|l| Line::from(vec![Span::raw("   "), Span::styled(l, style)]))
        .collect()
}

fn draw_words(frame: &mut Frame, area: Rect, lines: Vec<String>, style: Style) {
    frame.render_widget(Paragraph::new(words(lines, style)), area);
}

/// What the title line says after the screen's name: what is being done, and
/// for a theme being tried, which one the screen is drawn in.
fn screen_fact(app: &App) -> String {
    match &app.mode {
        Mode::Browse => String::new(),
        Mode::Pick { .. } => {
            let row = app.row();
            match app.preview_theme() {
                _ if app.problem.is_some() => {
                    format!("cannot use {}", app.candidate_theme().unwrap_or_default())
                }
                Some(name) if app.theme_row == Some(app.selected) && !held_by_flag(row) => {
                    format!("previewing {name}")
                }
                _ => format!("choosing {}", row.setting.key),
            }
        }
        Mode::SyncPick { .. } => "connect sync".to_string(),
        Mode::SyncForm(form) => format!("connect {}", form.connector),
        Mode::SyncConfirmDisconnect => "disconnect sync".to_string(),
    }
}

/// Whether the row's value came off this run's command line. `--theme` also
/// outranks a preview, so with it the screen does not change under the cursor.
fn held_by_flag(row: &Row) -> bool {
    row.setting.flag == Some(row.source.as_str())
}

fn shown_value(row: &Row) -> &str {
    if row.value.is_empty() {
        "(unset)"
    } else {
        &row.value
    }
}

/// Where to set a setting this screen has no editor for.
fn set_with(s: &Setting) -> String {
    format!("set it with `tasqx config set {} <value>`", s.key)
}

/// Whether Enter does something to the row: a yes/no to flip, or a closed set
/// of values to choose from.
fn editable(row: &Row) -> bool {
    row.setting.home != Home::Store && (row.setting.kind == Kind::Bool || !row.choices.is_empty())
}

/// The settings, their values and the layer each came from.
///
/// The columns are fitted by [`columns::fit`] to the rows about to be drawn.
/// The value column was a fixed 22 cells that `render::pad` never cut, so a
/// panel list ran into its own source: `effortconfig.toml` (#132). A value is
/// cut only when the window cannot hold it, and a source is whole or absent;
/// the selected row then says both in full underneath.
fn settings_page(app: &App, look: &Look, area: Rect) -> Page {
    // The labels take the first line.
    let height = (area.height as usize).saturating_sub(1).max(1);
    let sty = look.sty;
    const HEADS: [&str; 3] = ["SETTING", "VALUE", "SOURCE"];
    let widest = |head: &str, cell: fn(&Row) -> &str| {
        app.rows
            .iter()
            .map(|r| render::width(cell(r)))
            .chain([render::width(head)])
            .max()
            .unwrap_or(0)
    };
    let source_w = widest(HEADS[2], |r| &r.source);
    let cols = columns::fit(
        &[
            Column::fixed(widest(HEADS[0], |r| r.setting.key)),
            Column::shrinks(widest(HEADS[1], shown_value), 12),
            Column::drops(source_w, source_w),
        ],
        // A margin and the marker on the left, a margin on the right.
        (area.width as usize).saturating_sub(4),
    );
    let cells = |texts: [&str; 3], styles: [Style; 3]| {
        let mut spans = Vec::new();
        for ((text, w), style) in texts.iter().zip(&cols).zip(styles) {
            if *w > 0 {
                let cut = render::truncate(text, *w, look.unicode);
                spans.push(Span::styled(render::pad(&cut, *w), style));
                spans.push(Span::raw(" ".repeat(columns::GAP)));
            }
        }
        spans
    };

    let label = sty("table.label");
    let mut head = vec![Span::raw("   ")];
    head.extend(cells(HEADS, [label; 3]));

    let mut list = Listing::new();
    let mut picked = None;
    for (i, row) in app.rows.iter().enumerate() {
        let first = list.begin();
        let selected = i == app.selected;
        // One marker on the screen: with the values open it is on a value,
        // and the setting they belong to is only bold.
        let marked = selected && app.mode == Mode::Browse;
        let key = if marked {
            look.chosen
        } else if selected {
            sty("header")
        } else {
            sty("project")
        };
        // Dimmed where Enter changes nothing, so it reads before the press.
        let value = match (marked, editable(row)) {
            (true, _) => look.chosen,
            (false, true) => Style::default(),
            (false, false) => sty("muted"),
        };
        let mut spans = vec![
            Span::raw(" "),
            Span::styled(look.marker(marked), sty("accent")),
        ];
        spans.extend(cells(
            [row.setting.key, shown_value(row), &row.source],
            [key, value, sty("muted")],
        ));
        list.push(
            spans,
            if marked {
                Ground::Selected
            } else {
                Ground::Plain
            },
        );
        if !selected {
            continue;
        }
        list.mark = first;
        if render::width(shown_value(row)) > cols[1] {
            // A list breaks after a comma, never inside a name.
            let whole = format!("Value: {}", row.value);
            let room = (area.width as usize).saturating_sub(6);
            let pieces = whole.split_inclusive(',').map(|p| ("", p));
            for line in render::wrap_pieces(pieces, room) {
                list.explain(&line, 5, area.width, look);
            }
        }
        if cols[2] == 0 {
            list.explain(&format!("Source: {}", row.source), 5, area.width, look);
        }
        match app.mode {
            Mode::Pick { cursor } => {
                list.explain(&pick_help(app), 5, area.width, look);
                // The setting's own line, with the value in force, and two
                // values stay on screen however much is said above them.
                let most = first + height.saturating_sub(2).max(1);
                if list.lines.len() > most {
                    list.lines.truncate(most);
                    if let Some((last, _)) = list.lines.last_mut() {
                        last.push_span(Span::raw(if look.unicode { "…" } else { "..." }));
                    }
                }
                let current = row.choices.iter().position(|c| *c == row.value);
                let room = height.saturating_sub(list.lines.len() - first);
                let shown = values_shown(cursor, current, row.choices.len(), room);
                if shown.len() < row.choices.len() {
                    picked = Some(format!("{} of {}", cursor + 1, row.choices.len()));
                }
                const CURRENT: &str = "current";
                let longest = row.choices.iter().map(|c| render::width(c)).max();
                // The label never gives way to a long name.
                let taken = 7 + columns::GAP + CURRENT.len() + 1;
                let name_w = longest
                    .unwrap_or(0)
                    .min((area.width as usize).saturating_sub(taken));
                for j in shown {
                    let on = j == cursor;
                    if on {
                        list.mark = list.lines.len();
                    }
                    let name = render::truncate(&row.choices[j], name_w, look.unicode);
                    // The value in force keeps its label wherever the cursor
                    // goes, so a preview is never read as the saved one.
                    let label = if Some(j) == current { CURRENT } else { "" };
                    list.push(
                        vec![
                            Span::raw("     "),
                            Span::styled(look.marker(on), sty("accent")),
                            Span::styled(
                                render::pad(&name, name_w + columns::GAP),
                                if on { look.chosen } else { Style::default() },
                            ),
                            Span::styled(label, sty("muted")),
                        ],
                        if on { Ground::Selected } else { Ground::Plain },
                    );
                }
            }
            _ => {
                let s = row.setting;
                let mut text = s.summary.to_string();
                if !editable(row) && s.home != Home::Store {
                    text.push_str(&format!(" Not changed here: {}.", set_with(s)));
                }
                list.explain(&text, 5, area.width, look);
            }
        }
        list.entry = first..list.lines.len();
    }
    Page {
        top: vec![Line::from(head)],
        range: if app.mode == Mode::Browse {
            list.range(height, look.unicode)
        } else {
            picked
        },
        list,
    }
}

/// Which of `len` values an open list draws in `room` lines: those around the
/// cursor, and always the one in force, at the end it lies beyond.
fn values_shown(cursor: usize, current: Option<usize>, len: usize, room: usize) -> Vec<usize> {
    let window = |room: usize| {
        let start = first_visible(cursor, len, room);
        start..(start + room).min(len)
    };
    let room = room.max(1);
    match current {
        Some(c) if room > 1 && !window(room).contains(&c) => {
            let near = window(room - 1);
            if near.contains(&c) {
                return near.collect();
            }
            let mut shown: Vec<usize> = near.chain([c]).collect();
            shown.sort_unstable();
            shown
        }
        _ => window(room).collect(),
    }
}

/// What is said over an open list of values: what Enter and Esc come to.
fn pick_help(app: &App) -> String {
    let row = app.row();
    let saved = shown_value(row);
    if let (Some(why), Some(name)) = (&app.problem, app.candidate_theme()) {
        return format!("{name} cannot be used: {why}. {saved} stays.");
    }
    if app.theme_row != Some(app.selected) {
        return row.setting.summary.to_string();
    }
    if held_by_flag(row) {
        return format!(
            "No preview: {} holds this run in {saved}. Enter saves to config.toml, for later runs.",
            row.source
        );
    }
    if row.setting.env.is_some() && row.source.starts_with('$') {
        return format!(
            "Nothing is saved until Enter, and {} still wins after it. Esc goes back to {saved}.",
            row.source
        );
    }
    format!("Nothing is saved until Enter. Esc goes back to {saved}.")
}

/// The keys the strip names: those that do something in the mode, and in the
/// state sync is in, on screen.
fn keys_for(app: &App) -> &'static [Key] {
    match &app.mode {
        Mode::Browse => match (&app.sync.connector, &app.sync.problem) {
            (Some(_), _) => CONNECTED_KEYS,
            (None, Some(_)) => UNREADABLE_KEYS,
            (None, None) if app.sync.key_left => KEY_LEFT_KEYS,
            (None, None) => NOT_CONNECTED_KEYS,
        },
        Mode::Pick { .. } if app.problem.is_some() => PICK_BROKEN_KEYS,
        Mode::Pick { .. } => PICK_KEYS,
        Mode::SyncPick { .. } => SYNC_PICK_KEYS,
        // On the last field Enter submits, and the strip says so before the
        // keystroke.
        Mode::SyncForm(form) if form.cursor + 1 == form.len() => FORM_LAST_KEYS,
        Mode::SyncForm(_) => FORM_KEYS,
        Mode::SyncConfirmDisconnect if app.question.is_read() => CONFIRM_KEYS,
        Mode::SyncConfirmDisconnect => CONFIRM_UNREAD_KEYS,
    }
}

/// Ctrl-C leaves the settings from every mode, mid-edit and mid-question too.
const LEAVE_NOW: Key = Key {
    keys: "ctrl-c",
    help: "leave the settings at once, saving nothing more",
    footer: None,
};

const MOVE: Key = Key {
    keys: "j / k / down / up",
    help: "move down / up",
    footer: Some(Hint {
        keys: "j/k",
        word: "move",
        rank: 4,
    }),
};

const EDIT: Key = Key {
    keys: "enter",
    help: "change the setting under the cursor: flip a yes/no, or open its values",
    footer: Some(Hint {
        keys: "enter",
        word: "edit",
        rank: 0,
    }),
};

const CONNECT: Key = Key {
    keys: "c",
    help: "connect sync: choose a connector found on PATH",
    footer: Some(Hint {
        keys: "c",
        word: "connect",
        rank: 2,
    }),
};

/// [`CONNECT`] on a store that is connected, where it is the rarer wish.
const CONNECT_ANEW: Key = Key {
    keys: "c",
    help: "connect sync anew, in place of the connection there is",
    footer: Some(Hint {
        keys: "c",
        word: "connect",
        rank: 5,
    }),
};

const SYNC: Key = Key {
    keys: "s",
    help: "sync now, the same as `tasqx sync`",
    footer: Some(Hint {
        keys: "s",
        word: "sync",
        rank: 2,
    }),
};

const DISCONNECT: Key = Key {
    keys: "d",
    help: "disconnect sync, after asking",
    footer: Some(Hint {
        keys: "d",
        word: "disconnect",
        rank: 3,
    }),
};

const QUIT: Key = Key {
    keys: "q / esc / ctrl-c",
    help: "leave",
    footer: Some(Hint {
        keys: "q",
        word: "quit",
        rank: 0,
    }),
};

/// The settings list's keys, all of them, for the help. The strip names the
/// ones the state of sync leaves something to do ([`keys_for`]).
pub const BROWSE_KEYS: &[Key] = &[MOVE, EDIT, CONNECT, SYNC, DISCONNECT, help::HELP_KEY, QUIT];

const NOT_CONNECTED_KEYS: &[Key] = &[MOVE, EDIT, CONNECT, help::HELP_KEY, QUIT];
const CONNECTED_KEYS: &[Key] = &[
    MOVE,
    EDIT,
    SYNC,
    DISCONNECT,
    CONNECT_ANEW,
    help::HELP_KEY,
    QUIT,
];
const KEY_LEFT_KEYS: &[Key] = &[MOVE, EDIT, DISCONNECT, CONNECT, help::HELP_KEY, QUIT];
/// A sync record that cannot be read: a sync, a connect and a disconnect all
/// need it first, and say so when they are asked for.
const UNREADABLE_KEYS: &[Key] = &[MOVE, EDIT, help::HELP_KEY, QUIT];

const PICK_MOVE: Key = Key {
    keys: "j / k / down / up",
    help: "move through the values; a theme previews as you move",
    footer: Some(Hint {
        keys: "j/k",
        word: "preview",
        rank: 1,
    }),
};

const PICK_CLOSE: Key = Key {
    keys: "q / esc",
    help: "close the list, saving nothing",
    footer: Some(Hint {
        keys: "esc",
        word: "cancel",
        rank: 0,
    }),
};

/// The keys of a setting's open list of values.
pub const PICK_KEYS: &[Key] = &[
    PICK_MOVE,
    Key {
        keys: "enter",
        help: "save the value under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "save",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    PICK_CLOSE,
    LEAVE_NOW,
];

/// [`PICK_KEYS`] on a theme that cannot be saved.
const PICK_BROKEN_KEYS: &[Key] = &[PICK_MOVE, help::HELP_KEY, PICK_CLOSE, LEAVE_NOW];

/// The keys of the connector list `c` opens.
pub const SYNC_PICK_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move through the connectors",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "enter",
        help: "choose the connector under the cursor and open its form",
        footer: Some(Hint {
            keys: "enter",
            word: "choose",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    Key {
        keys: "q / esc",
        help: "close the list, connecting nothing",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

const FORM_NEXT: Key = Key {
    keys: "tab / down",
    help: "the next field",
    footer: Some(Hint {
        keys: "tab",
        word: "next",
        rank: 1,
    }),
};

const FORM_BACK: Key = Key {
    keys: "S-tab / up",
    help: "the previous field",
    footer: Some(Hint {
        keys: "S-tab",
        word: "back",
        rank: 3,
    }),
};

const FORM_ERASE: Key = Key {
    keys: "backspace",
    help: "delete the last character of the field",
    footer: None,
};

const FORM_CLOSE: Key = Key {
    keys: "esc",
    help: "close the form, connecting nothing and dropping what was typed",
    footer: Some(Hint {
        keys: "esc",
        word: "cancel",
        rank: 0,
    }),
};

/// The connector form's keys: every other character types into the field.
pub const FORM_KEYS: &[Key] = &[
    FORM_NEXT,
    FORM_BACK,
    Key {
        keys: "enter",
        help: "the next field; on the last one, connect",
        footer: Some(Hint {
            keys: "enter",
            word: "next",
            rank: 0,
        }),
    },
    FORM_ERASE,
    FORM_CLOSE,
    LEAVE_NOW,
];

/// [`FORM_KEYS`] on the last field, where Enter submits and Tab has nowhere
/// to go.
pub const FORM_LAST_KEYS: &[Key] = &[
    FORM_BACK,
    Key {
        keys: "enter",
        help: "connect with what the form holds",
        footer: Some(Hint {
            keys: "enter",
            word: "connect",
            rank: 0,
        }),
    },
    FORM_ERASE,
    FORM_CLOSE,
    LEAVE_NOW,
];

/// The disconnect question's keys: `y` disconnects, any other key keeps sync.
pub const CONFIRM_KEYS: &[Key] = &[
    Key {
        keys: "y / Y",
        help: "disconnect: remove this store's sync record and saved passphrase",
        footer: Some(Hint {
            keys: "y/Y",
            word: "disconnect",
            rank: 0,
        }),
    },
    Key {
        keys: "esc / n",
        help: "cancel and keep sync as it is (any key but y or Y does)",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

/// [`CONFIRM_KEYS`] while part of the question has not been on screen yet: `y`
/// is not named because it does not answer.
pub const CONFIRM_UNREAD_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "read the rest of the question; y answers once all of it was shown",
        footer: Some(Hint {
            keys: "j/k",
            word: "read on",
            rank: 0,
        }),
    },
    Key {
        keys: "esc / n",
        help: "cancel and keep sync as it is",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

/// What `?` shows on the settings screen (D302).
pub(crate) const HELP: help::Help = help::Help {
    screen: "settings",
    sections: &[
        Section {
            title: "In the list",
            keys: BROWSE_KEYS,
            only: &[],
        },
        Section {
            title: "In a list of values",
            keys: PICK_KEYS,
            only: &[],
        },
        Section {
            title: "Choosing a connector",
            keys: SYNC_PICK_KEYS,
            only: &[],
        },
        Section {
            title: "In the connector form",
            keys: FORM_KEYS,
            only: &[],
        },
        Section {
            title: "Disconnecting",
            keys: CONFIRM_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "flips a yes/no setting and saves it; on a setting with a fixed set \
             of values it opens the list, where enter saves. A dimmed row has no \
             editor here, and says how to set it when it is selected.",
        ),
        (
            "sync",
            "the SYNC line says how sync stands. c connects, s syncs now, d \
             disconnects after asking; disconnecting never touches the remote. \
             In a window too small for the whole question, j reads on, and y \
             answers once its end was shown.",
        ),
    ],
};

const SYNC_LABEL: &str = "SYNC  ";

/// The Sync line's words: the connector, when this store last synced through
/// it, what is wrong with the setup, and the version — the facts `tasqx sync
/// --status` reports. It carries its own label and stands apart from the
/// list, because it is not a setting and has keys of its own (`c`, `s`, `d`).
/// Facts go from the right until the line fits in `room`.
fn sync_facts(sync: &SyncInfo, room: usize, mid: &str, unicode: bool) -> String {
    let mut facts: Vec<String> = Vec::new();
    match (&sync.connector, &sync.problem) {
        (None, None) if sync.key_left => facts.extend([
            "saved passphrase left".to_string(),
            "d removes it".to_string(),
        ]),
        (None, None) => facts.extend(["not set up".to_string(), "c connects".to_string()]),
        (None, Some(why)) => facts.push(format!("unreadable: {why}")),
        (Some(name), problem) => {
            facts.push(name.clone());
            // Before the date: it is what keeps the next sync from working.
            if problem.is_some() {
                facts.push("passphrase unreadable".to_string());
            } else if !sync.encrypted {
                facts.push("no passphrase saved".to_string());
            }
            facts.push(last_sync(sync));
            if let Some(v) = &sync.version {
                facts.push(format!("version {v}"));
            }
            if let Some(why) = problem {
                facts.push(why.clone());
            }
        }
    }
    while facts.len() > 1 && render::width(&facts.join(mid)) > room {
        facts.pop();
    }
    render::truncate(&facts.join(mid), room, unicode)
}

fn last_sync(sync: &SyncInfo) -> String {
    match &sync.synced_relative {
        Some(when) => format!("synced {when}"),
        None => "never synced".to_string(),
    }
}

/// What a connector is for and what it will ask, before it is asked: the
/// protocol's `describe` names a connector's fields and not its purpose
/// (D198), so the two tasqx ships are described here and any other says only
/// what is known about it.
fn connector_purpose(name: &str) -> (String, String) {
    match name {
        "dir" => (
            "Keeps encrypted snapshots in a folder every machine can reach: a network share, \
             or one that Dropbox, iCloud Drive or Syncthing keeps in step."
                .to_string(),
            "Asks for the folder, then a sync passphrase, twice.".to_string(),
        ),
        "r2" => (
            "Keeps encrypted snapshots in a Cloudflare R2 bucket you have created.".to_string(),
            "Asks for the account, the bucket and an R2 API token, then a sync passphrase, twice."
                .to_string(),
        ),
        _ => (
            format!("tasqx-remote-{name}, a connector that does not come with tasqx."),
            "Enter asks it what it needs; nothing is saved yet.".to_string(),
        ),
    }
}

/// What connecting `name` does to a store that already syncs (one remote per
/// store, D201).
fn replaces(sync: &SyncInfo, name: &str) -> Option<String> {
    let now = sync.connector.as_deref()?;
    Some(if now == name {
        format!(
            "This store already syncs through {name}. Connecting again replaces its settings \
             and the saved passphrase."
        )
    } else {
        format!("This store syncs through {now} now. Connecting {name} takes its place.")
    })
}

/// The connectors found on PATH, the highlighted one saying what it is for.
fn connector_list(
    sync: &SyncInfo,
    names: &[String],
    cursor: usize,
    width: u16,
    look: &Look,
) -> Listing {
    let mut list = Listing::new();
    list.push(
        vec![Span::styled(
            "   CONNECTORS ON PATH",
            (look.sty)("table.label"),
        )],
        Ground::Plain,
    );
    for (i, name) in names.iter().enumerate() {
        let on = i == cursor;
        let first = list.begin();
        list.push(
            vec![
                Span::raw(" "),
                Span::styled(look.marker(on), (look.sty)("accent")),
                Span::styled(
                    name.clone(),
                    if on { look.chosen } else { Style::default() },
                ),
            ],
            if on { Ground::Selected } else { Ground::Plain },
        );
        if on {
            let (what, asks) = connector_purpose(name);
            list.explain(&what, 5, width, look);
            list.explain(&asks, 5, width, look);
            if let Some(note) = replaces(sync, name) {
                list.explain(&note, 5, width, look);
            }
            list.mark = first;
            list.entry = first..list.lines.len();
        }
    }
    list
}

/// The help for the field under the cursor, and where to read more: what the
/// terminal prompt (`sync setup`'s own `ask`) prints ahead of the label.
fn field_help(form: &SyncForm) -> String {
    match form.fields.get(form.cursor) {
        Some(SyncField {
            help,
            help_url: Some(url),
            ..
        }) => format!("{help}\nRead more: {url}"),
        Some(f) => f.help.clone(),
        None if form.cursor == form.fields.len() => {
            "Encrypts every snapshot before it leaves this machine. Every machine on this \
             remote needs the same one; it is saved beside the store."
                .to_string()
        }
        None => "The same passphrase once more, so a typo is caught here.".to_string(),
    }
}

/// The connect form: every field in one column, a caret in the focused one
/// and its help underneath.
fn form_list(form: &SyncForm, width: u16, look: &Look) -> Listing {
    let mask = if look.unicode { "•" } else { "*" };
    let caret = if look.unicode { "▏" } else { "_" };
    let label_w = (0..form.len())
        .map(|i| render::width(form.label(i)))
        .max()
        .unwrap_or(0)
        // A connector names its own fields; one long name must not push the
        // values off the screen.
        .min(width as usize / 2);
    // Margin, marker, label, gap; then the value, a caret and a margin.
    let room = (width as usize).saturating_sub(3 + label_w + columns::GAP + 2);
    let mut list = Listing::new();
    for i in 0..form.len() {
        let on = i == form.cursor;
        let first = list.begin();
        let typed = if form.is_secret(i) {
            mask.repeat(form.value(i).chars().count())
        } else {
            form.value(i).to_string()
        };
        // The end of a long value: where the typing is, and the folder a path
        // names.
        let mut value = render::tail_fit(&typed, room, look.unicode);
        if on {
            value.push_str(caret);
        }
        let label = render::truncate(form.label(i), label_w, look.unicode);
        list.push(
            vec![
                Span::raw(" "),
                Span::styled(look.marker(on), (look.sty)("accent")),
                Span::styled(
                    render::pad(&label, label_w + columns::GAP),
                    if on {
                        look.chosen
                    } else {
                        (look.sty)("project")
                    },
                ),
                Span::styled(value, if on { look.chosen } else { Style::default() }),
            ],
            if on { Ground::Selected } else { Ground::Plain },
        );
        if let Some(e) = form.error.as_deref().filter(|_| form.error_at == Some(i)) {
            list.explain_in((look.sty)("warn"), e, 5, width, look);
        }
        if on {
            if !form.is_secret(i) && render::width(&typed) > room {
                list.explain(&format!("Value: {typed}"), 5, width, look);
            }
            list.explain(&field_help(form), 5, width, look);
            list.mark = first;
            list.entry = first..list.lines.len();
        }
    }
    list
}

/// What disconnecting does, as `config_cmd::disconnect_sync` does it: it
/// removes `<store>.sync.json` and `<store>.sync.key` and resolves no
/// connector. So the remote keeps its snapshots, and the connector keeps what
/// `configure` had it save: its state directory (`remotes/<name>/`) and, for
/// `r2`, the secret in the OS keyring. What that is, and where the snapshots
/// are, tasqx knows of the two connectors it ships. The protocol (D198) has no
/// verb that says either, so of any other connector the question says that.
fn confirm_body(sync: &SyncInfo) -> Vec<(&'static str, String)> {
    let remote = (
        "Remote",
        "not touched: every snapshot in it stays".to_string(),
    );
    let Some(name) = sync.connector.as_deref() else {
        return vec![
            (
                "Removes",
                "the saved passphrase of a connection that is gone, and nothing else".to_string(),
            ),
            remote,
            ("Keeps", "your tasks".to_string()),
        ];
    };
    let mut connected = format!("{name}, {}", last_sync(sync));
    if let Some(v) = &sync.version {
        connected.push_str(&format!(" (version {v})"));
    }
    let target = match (&sync.target, name) {
        (Some(target), _) => target.clone(),
        (None, "dir" | "r2") => format!("not known: the settings of {name} cannot be read"),
        (None, _) => format!("not known: the {name} connector does not tell tasqx"),
    };
    let removes = if has_key(sync) {
        "this store's sync record and its saved passphrase"
    } else {
        "this store's sync record; no passphrase is saved"
    };
    let keeps = match name {
        "dir" => "your tasks, and on this machine the folder setting of the dir connector".into(),
        "r2" => "your tasks, and on this machine the settings of the r2 connector and, if it \
                 saved one, the Secret Access Key in the OS keyring"
            .into(),
        _ => format!(
            "your tasks, and what the {name} connector saved on this machine, which can \
             include a credential"
        ),
    };
    vec![
        ("Connected", connected),
        ("Target", target),
        ("Removes", removes.to_string()),
        remote,
        ("Keeps", keeps),
    ]
}

/// Whether there is a passphrase to remove: one that is there and cannot be
/// read is one.
fn has_key(sync: &SyncInfo) -> bool {
    sync.encrypted || sync.problem.is_some() || sync.key_left
}

/// The disconnect question, line by line. Its blank lines go when the window
/// is short; what still does not fit is scrolled, and answered only once all
/// of it was on screen ([`Question`]).
fn question_list(sync: &SyncInfo, width: u16, height: usize, look: &Look) -> Listing {
    const LABEL_W: usize = 9 + columns::GAP;
    let room = (width as usize).saturating_sub(4);
    let plain = Style::default();
    let warn = (look.sty)("warn").patch(if look.chosen.add_modifier.contains(Modifier::BOLD) {
        plain.add_modifier(Modifier::BOLD)
    } else {
        plain
    });
    let asked = match &sync.connector {
        Some(name) => format!("Disconnect this store from {name}?"),
        None => "Remove the saved passphrase?".to_string(),
    };
    let mut lines = words(wrap_body(&asked, room), warn);
    lines.push(Line::raw(""));
    for (label, text) in confirm_body(sync) {
        for (n, text) in wrap_body(&text, room.saturating_sub(LABEL_W))
            .into_iter()
            .enumerate()
        {
            let label = if n == 0 { label } else { "" };
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(render::pad(label, LABEL_W), (look.sty)("table.label")),
                Span::styled(text, plain),
            ]));
        }
    }
    if has_key(sync) {
        lines.push(Line::raw(""));
        lines.extend(words(
            wrap_body(
                "The snapshots open only with this passphrase. Be sure you know it before it is \
                 removed here.",
                room,
            ),
            plain,
        ));
    }
    if lines.len() > height {
        lines.retain(|l| l.width() > 0);
    }
    let mut list = Listing::new();
    for line in lines {
        list.begin();
        list.lines.push((line, Ground::Plain));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::Terminal;

    use crate::theme::{self, ColorDepth};

    fn caps() -> Caps {
        Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        }
    }

    /// Rows built the way the real command builds them: straight out of the
    /// registry, with the theme candidates supplied from outside.
    fn app() -> App {
        let rows = config::SETTINGS
            .iter()
            .map(|s| Row {
                setting: s,
                // Every row starts at its DEFAULT, which is what `resolve`
                // returns for a store with no config file — the state this
                // screen is most often opened in. Naming two settings and
                // leaving the rest empty made the fixture disagree with the
                // real screen for every setting added afterwards, and left a
                // Bool row showing `""`, which the screen cannot toggle.
                value: s.default.to_string(),
                source: match s.home {
                    Home::Store => "store".to_string(),
                    Home::Toml => "default".to_string(),
                },
                choices: match s.choices {
                    Choices::Themes => theme::BUILTINS.iter().map(|t| t.to_string()).collect(),
                    Choices::Free | Choices::ManyOf(_) => Vec::new(),
                    Choices::OneOf(values) => values.iter().map(|v| (*v).to_string()).collect(),
                },
            })
            .collect();
        App::new(rows, SyncInfo::default())
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn draw(app: &App) -> Buffer {
        let name = app.preview_theme().unwrap_or("nord");
        // `None` for the themes dir: the built-ins need no files, and reading
        // the user's real theme directory would make this test depend on the
        // machine it runs on.
        let th = theme::load(name, None);
        // Tall enough for the whole registry, the selected row's own help and
        // the chrome. A fixed 16 made this helper fail the day a tenth setting was
        // added — which says nothing about the screen, and hides what the tests
        // using it actually assert. Every test using this helper is therefore
        // asserting about an UNSCROLLED screen; the two that pin the window
        // itself call `draw_at` with a deliberately short terminal instead.
        let rows = config::SETTINGS.len() as u16 + 12;
        let mut term = Terminal::new(TestBackend::new(70, rows)).unwrap();
        term.draw(|f| render(app, &th, &caps(), f)).unwrap();
        term.backend().buffer().clone()
    }

    /// The same screen on a terminal of a stated size — the sizes `draw` was
    /// built to avoid.
    fn draw_at(app: &App, w: u16, h: u16) -> Buffer {
        let th = theme::load(app.preview_theme().unwrap_or("nord"), None);
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(app, &th, &caps(), f)).unwrap();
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

    /// Under `tui::FLOOR` the screen draws the "window too small" lines and
    /// nothing else (owner ruling 2026-12-20).
    #[test]
    fn under_the_floor_the_screen_says_the_window_is_too_small() {
        let a = app();
        let text = all_text(&draw_at(&a, 60, 11));
        assert!(
            text.contains("window too small") && text.contains("60x11 · needs 40x12"),
            "{text}"
        );
        assert!(!all_text(&draw_at(&a, 60, 12)).contains("too small"));
    }

    fn row_of(buf: &Buffer, needle: &str) -> u16 {
        (0..buf.area().height)
            .find(|y| line_at(buf, *y).contains(needle))
            .unwrap_or_else(|| panic!("no line contains {needle:?} in:\n{}", all_text(buf)))
    }

    // ---- state machine ------------------------------------------------------

    /// Up/Down must clamp, not wrap and not underflow. `selected - 1` at the top
    /// row is an integer underflow on a usize, which panics in debug and indexes
    /// out of bounds in release — inside a raw-mode alt screen, where the panic
    /// message is the last thing the user can read.
    #[test]
    fn the_selection_clamps_at_both_ends() {
        let mut a = app();
        assert_eq!(a.selected, 0);
        assert!(a.on_key(press(KeyCode::Up)).is_none());
        assert_eq!(a.selected, 0, "up at the top row must stay put");
        for _ in 0..a.rows.len() + 4 {
            a.on_key(press(KeyCode::Down));
        }
        assert_eq!(
            a.selected,
            a.rows.len() - 1,
            "down past the end must stay on the last row"
        );
    }

    /// Windows crossterm emits Press AND Release for every keystroke. Without
    /// the kind filter each press is applied twice: Down skips a row and Enter
    /// opens the picker and instantly commits whatever it landed on. Nothing
    /// about that is visible on Linux CI, which is exactly why it is pinned.
    #[test]
    fn a_key_release_is_not_a_second_key_press() {
        let mut a = app();
        let mut release = press(KeyCode::Down);
        release.kind = KeyEventKind::Release;
        assert!(a.on_key(release).is_none());
        assert_eq!(a.selected, 0, "a Release event moved the selection");

        a.on_key(press(KeyCode::Down));
        assert_eq!(a.selected, 1, "the Press that follows still counts");
    }

    /// A Bool toggles in place and asks the caller to persist it. The value the
    /// screen shows and the value handed to `write_value` must be the same one —
    /// showing `true` while saving `false` is the worst failure this screen has.
    #[test]
    fn enter_on_a_bool_toggles_and_asks_for_exactly_that_value_to_be_saved() {
        let mut a = app();
        a.selected = a
            .rows
            .iter()
            .position(|r| r.setting.kind == Kind::Bool)
            .unwrap();
        // Read the starting value off the row rather than assuming which Bool
        // sorts first or what its default is. The property under test is that
        // the shown value and the saved value agree; pinning a literal here made
        // this test fail the day a Bool was added above it, which taught nobody
        // anything about the screen.
        let before = a.rows[a.selected].value.clone();
        assert!(
            before == "true" || before == "false",
            "a Bool row must start at a real boolean, got {before:?}"
        );
        let expected = if before == "true" { "false" } else { "true" };

        let key = a.rows[a.selected].setting.key;

        let act = a
            .on_key(press(KeyCode::Enter))
            .expect("enter must produce a save");
        assert_eq!(
            act,
            Action::Save {
                key,
                value: expected.into()
            }
        );
        assert_eq!(
            a.rows[a.selected].value, before,
            "the row shows what is in force until the write is in"
        );
        a.refresh(key, expected.into(), "config.toml".into());
        assert_eq!(
            a.rows[a.selected].value, expected,
            "the screen must show what it saved"
        );

        let act = a
            .on_key(press(KeyCode::Enter))
            .expect("a second enter toggles back");
        assert_eq!(
            act,
            Action::Save {
                key,
                value: before.clone()
            }
        );
    }

    /// The store-homed row is visible but not editable, and pressing Enter must
    /// say where to go instead. It reuses the registry's wording, so a user who
    /// tried `config set default_project` and then tried the screen gets one
    /// answer rather than two. Nothing is saved.
    #[test]
    fn enter_on_the_store_homed_row_explains_instead_of_writing() {
        let mut a = app();
        a.selected = a
            .rows
            .iter()
            .position(|r| r.setting.home == Home::Store)
            .unwrap();

        let act = a.on_key(press(KeyCode::Enter));
        assert!(
            act.is_none(),
            "a store-homed setting must never produce a Save: {act:?}"
        );
        let s = config::find("default_project").unwrap();
        assert_eq!(a.status, config::store_home_message(s));
        assert!(a.status.contains("tasqx use"), "{}", a.status);
    }

    /// #228.8: a save's status message used to sit in the description row
    /// for the rest of the session — move to a different setting and the OLD
    /// status ("saved tokens.enabled = false") stayed put next to the NEW
    /// key, which is actively misleading, not just stale. It must clear the
    /// moment the cursor moves.
    #[test]
    fn moving_the_cursor_after_a_save_clears_the_stale_status() {
        let mut a = app();
        let bool_row = a
            .rows
            .iter()
            .position(|r| r.setting.kind == Kind::Bool)
            .expect("at least one bool setting");
        a.selected = bool_row;
        let key = a.row().setting.key;
        let Some(Action::Save { value, .. }) = a.on_key(press(KeyCode::Enter)) else {
            panic!("a bool row's Enter must produce a Save");
        };
        // The screen's own driving loop calls this once the caller's write
        // to `config.toml` has actually happened; simulated here the same way.
        a.refresh(key, value.clone(), "config.toml".to_string());
        assert!(
            !a.status.is_empty(),
            "the toggle must leave a status to begin with"
        );

        a.on_key(press(KeyCode::Down));
        assert!(
            a.status.is_empty(),
            "the stale save status must not survive a cursor move: {}",
            a.status
        );

        // And the same for the other direction.
        a.selected = bool_row;
        a.on_key(press(KeyCode::Enter));
        a.refresh(key, value, "config.toml".to_string());
        assert!(!a.status.is_empty());
        a.on_key(press(KeyCode::Up));
        assert!(
            a.status.is_empty(),
            "Up must clear it too, not only Down: {}",
            a.status
        );
    }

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
        let value_x =
            line.find(a.rows[i].value.as_str())
                .unwrap_or_else(|| panic!("value not on its own row: {line:?}")) as u16;

        let muted_fg = rt_style(th.role("muted"), &caps()).fg.unwrap();
        assert_eq!(
            buf[(value_x, y)].fg,
            muted_fg,
            "a setting with no inline editor must be dimmed before Enter is ever pressed: {line:?}"
        );
    }

    /// The picker opens on the value already in force, moves within its bounds,
    /// and commits the candidate under the cursor. Opening at index 0 instead
    /// would show a user on `mono` a cursor sitting on `nord`, one Enter away
    /// from silently changing their theme.
    #[test]
    fn the_picker_opens_on_the_current_value_and_commits_the_one_under_the_cursor() {
        let mut a = app();
        a.rows[0].value = "dracula".to_string();
        let expected = theme::BUILTINS
            .iter()
            .position(|t| *t == "dracula")
            .unwrap();

        assert!(
            a.on_key(press(KeyCode::Enter)).is_none(),
            "opening a picker saves nothing"
        );
        assert_eq!(a.mode, Mode::Pick { cursor: expected });

        a.on_key(press(KeyCode::Down));
        let at = match a.mode {
            Mode::Pick { cursor } => cursor,
            m => panic!("left the picker: {m:?}"),
        };
        let act = a.on_key(press(KeyCode::Enter)).expect("enter commits");
        assert_eq!(
            act,
            Action::Save {
                key: "theme.name",
                value: theme::BUILTINS[at].to_string()
            }
        );
        assert_eq!(a.mode, Mode::Browse, "committing closes the picker");
    }

    /// THE point of this screen. While the picker moves, `preview_theme` must
    /// report the candidate under the cursor rather than the saved value — that
    /// is what lets the caller reload the theme and repaint before anything is
    /// written. Cancelling must put the preview back, or a user who escaped out
    /// is left looking at a theme they rejected.
    #[test]
    fn moving_the_picker_previews_the_candidate_without_saving_it() {
        let mut a = app();
        assert_eq!(a.preview_theme(), Some(theme::DEFAULT_THEME));

        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Down));
        assert_eq!(
            a.preview_theme(),
            Some(theme::BUILTINS[1]),
            "preview must follow the cursor"
        );
        assert_eq!(
            a.rows[0].value,
            theme::DEFAULT_THEME,
            "previewing must not change the stored value"
        );

        assert!(
            a.on_key(press(KeyCode::Esc)).is_none(),
            "esc in a picker must not quit the app"
        );
        assert_eq!(a.mode, Mode::Browse);
        assert_eq!(
            a.preview_theme(),
            Some(theme::DEFAULT_THEME),
            "cancelling must restore the preview"
        );
    }

    /// Esc/q quit from Browse but only close the picker from Pick. A `q` that
    /// quit mid-pick would drop the user back to their shell with no idea
    /// whether the theme they were looking at had been written.
    #[test]
    fn quit_keys_mean_different_things_inside_and_outside_the_picker() {
        for code in [KeyCode::Esc, KeyCode::Char('q')] {
            let mut a = app();
            assert_eq!(
                a.on_key(press(code)),
                Some(Action::Quit),
                "{code:?} must quit from browse"
            );

            let mut b = app();
            b.on_key(press(KeyCode::Enter));
            assert!(
                b.on_key(press(code)).is_none(),
                "{code:?} must not quit from a picker"
            );
            assert_eq!(b.mode, Mode::Browse);
        }
    }

    /// Ctrl-C has to work from inside the picker too. A modal state that traps
    /// the conventional interrupt is how a TUI ends up being killed from another
    /// window — with the terminal still in raw mode.
    #[test]
    fn ctrl_c_quits_from_every_mode() {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let mut a = app();
        assert_eq!(a.on_key(ctrl_c), Some(Action::Quit));

        let mut b = app();
        b.on_key(press(KeyCode::Enter));
        assert_eq!(b.mode, Mode::Pick { cursor: 0 });
        assert_eq!(
            b.on_key(ctrl_c),
            Some(Action::Quit),
            "ctrl-c must escape the picker too"
        );
        for mode in ["sync pick", "form", "confirm"] {
            assert_eq!(in_mode(mode).on_key(ctrl_c), Some(Action::Quit), "{mode}");
        }
    }

    /// A write that lands in `config.toml` while `$TASQX_THEME` still outranks
    /// it changes nothing the user will see on their next command. Reporting a
    /// bare "saved" there is a lie the screen is uniquely placed to catch,
    /// because it is the only surface that re-resolves right after writing.
    #[test]
    fn a_save_shadowed_by_a_higher_layer_is_reported_as_shadowed() {
        let mut a = app();
        a.refresh("theme.name", "mono".into(), "config.toml".into());
        assert_eq!(a.status, "saved theme.name = mono");
        assert_eq!(a.rows[0].value, "mono");

        a.refresh("theme.name", "gruvbox".into(), "$TASQX_THEME".into());
        assert!(
            a.status.contains("still wins"),
            "shadowing not reported: {}",
            a.status
        );
        assert!(a.status.contains("$TASQX_THEME"), "{}", a.status);
    }

    /// A failed write must be visible, and the row must go on showing what is
    /// in force: it was flipped before the write, so a refused one left a value
    /// on screen that was not on disk (D323).
    #[test]
    fn a_failed_write_is_shown_rather_than_swallowed() {
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Enter)).expect("a save");
        a.report_error("config.toml is not valid TOML".into());
        assert!(a.status.starts_with("not saved:"), "{}", a.status);
        assert!(a.status.contains("not valid TOML"), "{}", a.status);
        assert_eq!(a.rows[0].value, theme::DEFAULT_THEME);
        assert_eq!(a.preview_theme(), Some(theme::DEFAULT_THEME));
    }

    // ---- rendering ----------------------------------------------------------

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

    // ---- Sync section (#884) -------------------------------------------------

    fn field(key: &str, secret: bool) -> remote::Field {
        remote::Field {
            key: key.to_string(),
            label: key.to_uppercase(),
            secret,
            help: format!("enter {key}"),
            help_url: None,
        }
    }

    /// `c` lists what `list_on` found; with none, the screen says so and never
    /// opens an empty picker nobody could act on.
    #[test]
    fn c_with_no_connector_on_path_reports_it_instead_of_an_empty_picker() {
        let mut a = app();
        assert_eq!(
            a.on_key(press(KeyCode::Char('c'))),
            Some(Action::SyncListConnectors)
        );
        a.sync_names_found(Vec::new());
        assert_eq!(a.mode, Mode::Browse);
        assert!(a.status.contains("no tasqx-remote-"), "{}", a.status);
    }

    /// `c`, a name chosen, asks the caller to `describe` it; the reply
    /// becomes the form, ready for input at its first field.
    #[test]
    fn choosing_a_connector_opens_its_form_on_the_first_field() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".to_string(), "r2".to_string()]);
        assert_eq!(
            a.mode,
            Mode::SyncPick {
                names: vec!["dir".into(), "r2".into()],
                cursor: 0
            }
        );
        a.on_key(press(KeyCode::Down));
        let act = a.on_key(press(KeyCode::Enter));
        assert_eq!(
            act,
            Some(Action::SyncDescribe {
                name: "r2".to_string()
            })
        );

        a.sync_form_ready(
            "r2".to_string(),
            vec![field("path", false), field("token", true)],
        );
        let Mode::SyncForm(form) = &a.mode else {
            panic!("expected a form: {:?}", a.mode);
        };
        assert_eq!(form.connector, "r2");
        assert_eq!(form.cursor, 0);
        assert_eq!(form.len(), 4, "two fields plus the passphrase twice");
    }

    /// Typing fills the field under the cursor; a secret field's own value is
    /// tracked the same way (masking is a render concern, tested below), and
    /// Tab/Down move forward one field at a time.
    #[test]
    fn typing_fills_the_focused_field_and_tab_moves_on() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".to_string()]);
        a.on_key(press(KeyCode::Enter));
        a.sync_form_ready("dir".to_string(), vec![field("path", false)]);

        for c in "/srv/sync".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        a.on_key(press(KeyCode::Tab));
        for c in "hunter2".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert_eq!(form.fields[0].value, "/srv/sync");
        assert_eq!(form.passphrase, "hunter2");
        assert_eq!(form.cursor, 1);

        a.on_key(press(KeyCode::Backspace));
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert_eq!(form.passphrase, "hunter");
    }

    /// Enter on the last field submits only once the two passphrases agree
    /// and neither is empty — the same two checks `sync setup`'s own prompt
    /// makes, just made here before a byte reaches anything.
    #[test]
    fn submitting_checks_the_passphrase_locally_before_asking_the_caller() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".to_string()]);
        a.on_key(press(KeyCode::Enter));
        a.sync_form_ready("dir".to_string(), vec![field("path", false)]);

        // path (cursor 0) -> passphrase (cursor 1) -> passphrase again
        // (cursor 2, the last field). Only an Enter pressed AT the last field
        // checks anything; the two before it just move the cursor on, one
        // field at a time, same as Tab.
        for c in "/srv".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        // Both passphrase fields are still empty here: refused locally, the
        // form stays open.
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert!(form.error.as_deref().unwrap().contains("character"));
        assert_eq!(form.error_at, Some(1), "said at the passphrase field");
        assert_eq!(form.cursor, 1, "with the cursor on it");

        for c in "correct horse".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        a.on_key(press(KeyCode::Down)); // on to confirm it
        for c in "correct horsE".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert!(form.error.as_deref().unwrap().contains("differ"));

        // Fix the second one and submit for real.
        for _ in 0.."correct horsE".chars().count() {
            a.on_key(press(KeyCode::Backspace));
        }
        for c in "correct horse".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        let act = a.on_key(press(KeyCode::Enter));
        assert_eq!(
            act,
            Some(Action::SyncSubmit {
                name: "dir".to_string(),
                values: BTreeMap::from([("path".to_string(), "/srv".to_string())]),
                passphrase: "correct horse".to_string(),
            })
        );
    }

    /// A connector's own `ok: false` is shown INLINE, at the field it is
    /// about, and the form is kept open with its public fields as typed. What
    /// is secret is cleared: it was handed over, and is not kept (D323).
    #[test]
    fn a_rejected_setup_keeps_the_form_open_with_the_error_at_the_field() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".to_string()]);
        a.on_key(press(KeyCode::Enter));
        a.sync_form_ready("dir".to_string(), vec![field("path", false)]);
        for c in "relative/dir".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        for _ in 0..2 {
            a.on_key(press(KeyCode::Tab));
            for c in "correct horse".chars() {
                a.on_key(press(KeyCode::Char(c)));
            }
        }
        a.sync_setup_failed(
            "dir refused these settings: is not an absolute path".to_string(),
            true,
        );
        let Mode::SyncForm(form) = &a.mode else {
            panic!("the form must stay open on a rejection");
        };
        assert_eq!(
            form.fields[0].value, "relative/dir",
            "nothing typed is lost"
        );
        assert!(form.error.as_ref().unwrap().contains("absolute"));
        assert_eq!((form.cursor, form.error_at), (0, Some(0)));
        assert_eq!((&*form.passphrase, &*form.passphrase_again), ("", ""));
        for (w, h) in [(40, 12), (56, 16), (80, 24)] {
            let buf = draw_at(&a, w, h);
            let folder = row_of(&buf, "▸ PATH");
            assert!(
                row_of(&buf, "refused these") == folder + 1,
                "{w}x{h}: not at the field:\n{}",
                all_text(&buf)
            );
        }
    }

    /// With more than one field, the one the message names, by its key or its
    /// label, gets it. When it names none, or two, or was no refusal at all,
    /// it stands above the keys and the cursor goes to the first thing that
    /// has to be typed again.
    #[test]
    fn an_error_stands_at_the_field_it_names_and_nowhere_when_it_names_none() {
        let try_with = |message: &str, refused: bool| {
            let mut a = app();
            a.sync_form_ready(
                "r2".into(),
                vec![
                    field("account_id", false),
                    field("bucket", false),
                    field("secret_access_key", true),
                ],
            );
            if let Mode::SyncForm(form) = &mut a.mode {
                for i in 0..form.len() {
                    *form.value_mut(i) = format!("typed{i}");
                }
            }
            a.sync_setup_failed(message.into(), refused);
            let Mode::SyncForm(form) = &a.mode else {
                panic!("left the form")
            };
            assert_eq!(form.fields[0].value, "typed0");
            assert_eq!(form.fields[1].value, "typed1");
            assert_eq!(form.fields[2].value, "", "a secret was kept");
            assert_eq!((&*form.passphrase, &*form.passphrase_again), ("", ""));
            (form.cursor, form.error_at)
        };
        assert_eq!(try_with("bucket is empty", true), (1, Some(1)));
        assert_eq!(try_with("no such BUCKET", true), (1, Some(1)));
        assert_eq!(try_with("buckets are full", true), (2, None));
        assert_eq!(try_with("account_id or bucket", true), (2, None));
        assert_eq!(try_with("HTTP 403", true), (2, None));
        assert_eq!(try_with("bucket: the program crashed", false), (2, None));
    }

    /// A successful setup replaces the Sync section and closes the form.
    #[test]
    fn a_successful_setup_replaces_the_sync_section() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".to_string()]);
        a.on_key(press(KeyCode::Enter));
        a.sync_form_ready("dir".to_string(), Vec::new());
        a.sync_setup_ok(SyncInfo {
            connector: Some("dir".to_string()),
            version: None,
            synced_relative: None,
            encrypted: true,
            ..SyncInfo::default()
        });
        assert_eq!(a.mode, Mode::Browse);
        assert_eq!(a.sync.connector.as_deref(), Some("dir"));
        assert!(a.status.contains("connected to dir"));
    }

    /// `s` with nothing set up yet is refused locally, with a hint; set up,
    /// it asks the caller to run the sync and shows a one-line result.
    #[test]
    fn s_asks_for_a_sync_only_once_set_up() {
        let mut a = app();
        assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
        assert!(a.status.contains("press c to connect"), "{}", a.status);

        a.sync.connector = Some("dir".to_string());
        assert_eq!(a.on_key(press(KeyCode::Char('s'))), Some(Action::SyncNow));
        assert_eq!(a.status, "syncing…");

        a.sync_now_done(
            SyncInfo {
                connector: Some("dir".to_string()),
                version: Some("abcd1234".to_string()),
                synced_relative: Some("today".to_string()),
                encrypted: true,
                ..SyncInfo::default()
            },
            "synced, pushed abcd1234".to_string(),
        );
        assert_eq!(a.status, "synced, pushed abcd1234");
        assert_eq!(a.sync.version.as_deref(), Some("abcd1234"));

        a.sync_now_failed("the link dropped".to_string());
        assert!(a.status.contains("the link dropped"));
    }

    /// `d` confirms before disconnecting, and any key but `y` cancels without
    /// touching the Sync section.
    #[test]
    fn d_confirms_before_disconnecting_and_anything_but_y_cancels() {
        let mut a = app();
        a.sync.connector = Some("dir".to_string());
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), None);
        assert_eq!(a.mode, Mode::SyncConfirmDisconnect);

        assert_eq!(a.on_key(press(KeyCode::Esc)), None);
        assert_eq!(a.mode, Mode::Browse);
        assert_eq!(a.sync.connector.as_deref(), Some("dir"), "nothing changed");

        a.on_key(press(KeyCode::Char('d')));
        draw(&a);
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            Some(Action::SyncDisconnect)
        );
        a.sync_disconnected();
        assert_eq!(a.mode, Mode::Browse);
        assert_eq!(a.sync, SyncInfo::default());
        assert!(a.status.contains("remote itself is untouched"));
    }

    /// The Sync section's status line, the confirm dialog and the form all
    /// draw, and a secret field's value is masked on screen — never its
    /// plain text, even mid-typing.
    #[test]
    fn the_sync_section_draws_status_form_and_confirm() {
        let mut a = app();
        a.sync.connector = Some("dir".to_string());
        a.sync.version = Some("abcd1234".to_string());
        a.sync.synced_relative = Some("today".to_string());
        a.sync.encrypted = true;
        let buf = draw(&a);
        let text = all_text(&buf);
        assert!(text.contains("SYNC  dir"), "{text}");
        assert!(text.contains("abcd1234"), "{text}");
        assert!(text.contains("today"), "{text}");

        a.mode = Mode::SyncForm(SyncForm::new(
            "dir".to_string(),
            vec![field("path", false), field("token", true)],
        ));
        if let Mode::SyncForm(form) = &mut a.mode {
            form.fields[1].value = "s3cret".to_string();
        }
        let buf = draw(&a);
        let text = all_text(&buf);
        assert!(text.contains("connect dir"), "{text}");
        assert!(
            !text.contains("s3cret"),
            "a secret value must never be drawn: {text}"
        );
        assert!(text.contains("••••••") || text.contains("******"), "{text}");

        a.mode = Mode::SyncConfirmDisconnect;
        let buf = draw(&a);
        let text = all_text(&buf);
        assert!(text.contains("Disconnect this store from dir?"), "{text}");
        assert!(text.contains("not touched"), "{text}");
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

    /// One screen in each mode, prepared so every key has somewhere to go:
    /// off both ends of the list, a picker one value in, a connector list one
    /// name in, a form, and the disconnect question.
    fn in_mode(mode: &str) -> App {
        let mut a = app();
        a.sync = SyncInfo {
            connector: Some("dir".into()),
            ..SyncInfo::default()
        };
        match mode {
            "browse" => {
                a.on_key(press(KeyCode::Char('j')));
                a.on_key(press(KeyCode::Char('j')));
                a.on_key(press(KeyCode::Char('k')));
            }
            "pick" => {
                a.selected = a.theme_row.unwrap();
                a.on_key(press(KeyCode::Enter));
                a.mode = Mode::Pick { cursor: 1 };
            }
            "sync pick" => {
                a.on_key(press(KeyCode::Char('c')));
                a.sync_names_found(vec!["dir".into(), "r2".into(), "x".into()]);
                a.on_key(press(KeyCode::Char('j')));
            }
            "form" => {
                a.on_key(press(KeyCode::Char('c')));
                a.sync_names_found(vec!["dir".into()]);
                a.sync_form_ready("dir".into(), vec![field("path", false)]);
                a.on_key(press(KeyCode::Tab));
                a.on_key(press(KeyCode::Char('x')));
            }
            "form end" => {
                a = in_mode("form");
                a.on_key(press(KeyCode::Tab));
                a.on_key(press(KeyCode::Char('x')));
            }
            "confirm" => {
                a.on_key(press(KeyCode::Char('d')));
                draw(&a);
            }
            // The same question where it does not fit, with its first lines
            // read and one below the first at the top.
            "confirm unread" => {
                a.on_key(press(KeyCode::Char('d')));
                draw_at(&a, 40, 12);
                a.on_key(press(KeyCode::Char('j')));
                draw_at(&a, 40, 12);
            }
            m => panic!("no mode {m}"),
        }
        a
    }

    /// D302, #35: each mode's strip is drawn from a key table, and each table
    /// agrees with the handler both ways — every key it names does something,
    /// and every key it leaves out does nothing: outside the form, which types
    /// printable keys, and the question, which answers every key.
    #[test]
    fn every_mode_s_key_table_and_its_handler_agree() {
        let state = |a: &App| {
            (
                (a.selected, a.mode.clone(), a.status.clone()),
                (a.help_open(), a.question.scroll.get()),
            )
        };
        use crate::tui::testing::Input;
        for (mode, table, input) in [
            ("browse", CONNECTED_KEYS, Input::Keys),
            ("pick", PICK_KEYS, Input::Keys),
            ("sync pick", SYNC_PICK_KEYS, Input::Keys),
            ("form", FORM_KEYS, Input::Text),
            ("form end", FORM_LAST_KEYS, Input::Text),
            ("confirm", CONFIRM_KEYS, Input::Any),
            ("confirm unread", CONFIRM_UNREAD_KEYS, Input::Any),
        ] {
            let a = in_mode(mode);
            let names = |t: &[Key]| t.iter().map(|k| k.keys).collect::<Vec<_>>();
            assert_eq!(
                names(keys_for(&a)),
                names(table),
                "{mode}: the fixture is not in the mode this table is for"
            );
            crate::tui::testing::assert_table_agrees(mode, table, input, &|ev| {
                let mut a = in_mode(mode);
                let before = state(&a);
                let action = a.on_key(ev);
                action.is_some() || state(&a) != before
            });
        }
    }

    /// #35: the strip names j/k and q, from the table, and a narrow window
    /// drops whole hints, never half a word. It offers what the state of sync
    /// leaves to do and nothing else, and keeps one sync key at 56 columns
    /// (D323); the help keeps them all.
    #[test]
    fn the_strip_offers_what_can_run_and_drops_whole_hints() {
        let connected = SyncInfo {
            connector: Some("dir".into()),
            ..SyncInfo::default()
        };
        let key_left = SyncInfo {
            key_left: true,
            ..SyncInfo::default()
        };
        let unreadable = SyncInfo {
            problem: Some("why".into()),
            ..SyncInfo::default()
        };
        let sync_hints = ["c connect", "s sync", "d disconnect"];
        for (sync, offered, first) in [
            (SyncInfo::default(), &sync_hints[..1], "c connect"),
            (connected, &sync_hints[..], "s sync"),
            (key_left, &["c connect", "d disconnect"][..], "c connect"),
            (unreadable, &[][..], "enter edit"),
        ] {
            let mut a = app();
            a.sync = sync;
            let strip = |w: u16| line_at(&draw_at(&a, w, 20), 19);
            let wide = strip(120);
            for hint in ["j/k move", "enter edit", "? keys", "q quit"] {
                assert!(wide.contains(hint), "{hint:?} missing from {wide:?}");
            }
            for hint in sync_hints {
                assert_eq!(wide.contains(hint), offered.contains(&hint), "{wide:?}");
            }
            for w in [40u16, 56, 60, 80] {
                let narrow = strip(w);
                assert!(
                    narrow.contains("q quit") && narrow.contains("enter edit"),
                    "{w}: {narrow:?}"
                );
                assert!(w < 56 || narrow.contains(first), "{w}: {narrow:?}");
                let words: Vec<&str> = narrow.split_whitespace().collect();
                for pair in words.chunks(2) {
                    let hint = pair.join(" ");
                    assert!(
                        wide.contains(&hint),
                        "{w}: {hint:?} is not a whole hint: {narrow:?}"
                    );
                }
            }
            let mut a = app();
            a.on_key(press(KeyCode::Char('?')));
            let help = one_line(&draw_at(&a, 100, 40));
            for says in ["sync now", "disconnect sync", "connect sync"] {
                assert!(help.contains(says), "{help}");
            }
        }
    }

    /// D302: `?` opens the help in the list and the pickers, not in the form
    /// (where it types) or the question; closing it leaves the cursor, the
    /// open picker and the preview as they were, and saves nothing.
    #[test]
    fn closing_the_help_restores_the_screen_behind_it() {
        for mode in ["browse", "pick", "sync pick"] {
            let mut a = in_mode(mode);
            let before = (
                a.selected,
                a.mode.clone(),
                a.preview_theme().map(str::to_string),
            );
            assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
            assert!(a.help_open(), "{mode}");
            let text = all_text(&draw_at(&a, 80, 24));
            assert!(
                text.contains("tasqx keys") && text.contains("settings"),
                "{text}"
            );
            assert_eq!(
                a.on_key(press(KeyCode::Enter)),
                None,
                "{mode}: enter saved behind the help"
            );
            assert!(!a.help_open());
            let after = (
                a.selected,
                a.mode.clone(),
                a.preview_theme().map(str::to_string),
            );
            assert_eq!(after, before, "{mode}");
        }
        let mut f = in_mode("form");
        f.on_key(press(KeyCode::Char('?')));
        assert!(!f.help_open(), "in the form ? is a character");
    }

    // ---- D323: values, sources, previews and sync at the point of action ----

    const SIZES: [(u16, u16); 4] = [(56, 16), (60, 20), (80, 24), (120, 36)];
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

    fn one_line(buf: &Buffer) -> String {
        all_text(buf)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn markers(buf: &Buffer) -> usize {
        all_text(buf).matches('▸').count()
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

    /// The value Enter wrote is the one named, not the one that still wins.
    #[test]
    fn a_shadowed_save_names_what_was_written_and_what_wins() {
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Enter));
        a.refresh("theme.name", "mono".into(), "$TASQX_THEME".into());
        assert_eq!(
            a.status,
            "saved slate-light to config.toml, but $TASQX_THEME still wins: theme.name = mono"
        );
    }

    /// #78: the highlighted connector says what it is for, and the setting
    /// behind the list says nothing.
    #[test]
    fn the_connector_list_guides_and_drops_the_setting_help() {
        for (w, h) in SIZES {
            let mut a = app();
            a.on_key(press(KeyCode::Char('c')));
            a.sync_names_found(vec!["dir".into(), "r2".into(), "harbor".into()]);
            for says in [
                "in a folder every machine can reach",
                "in a Cloudflare R2 bucket",
                "tasqx-remote-harbor, a connector that does not come with tasqx",
            ] {
                let buf = draw_at(&a, w, h);
                let text = one_line(&buf);
                assert!(text.contains(says), "{w}x{h}: {text}");
                assert!(!text.contains("Terminal theme"), "{w}x{h}: {text}");
                assert_eq!(markers(&buf), 1);
                a.on_key(press(KeyCode::Down));
            }
        }
    }

    /// One remote per store (D201): choosing another one says what it takes
    /// the place of, before anything is written.
    #[test]
    fn connecting_over_a_connected_store_says_it_replaces_it() {
        let mut a = in_mode("sync pick");
        let text = one_line(&draw_at(&a, 80, 24));
        assert!(text.contains("Connecting r2 takes its place"), "{text}");
        a.on_key(press(KeyCode::Up));
        let text = one_line(&draw_at(&a, 80, 24));
        assert!(text.contains("already syncs through dir"), "{text}");
    }

    /// #78: folder, passphrase and confirmation stay on screen together, the
    /// focused one alone is marked and explained, and the last says that Enter
    /// connects.
    #[test]
    fn the_dir_form_keeps_its_fields_together_and_marks_the_focused_one() {
        let labels = ["Folder", "Sync passphrase", "Confirm passphrase"];
        let help = ["enter path", "Encrypts every snapshot", "once more"];
        for (w, h) in SIZES {
            let mut a = app();
            let folder = remote::Field {
                label: "Folder".into(),
                ..field("path", false)
            };
            a.sync_form_ready("dir".into(), vec![folder]);
            for at in 0..3 {
                let buf = draw_at(&a, w, h);
                for l in labels {
                    row_of(&buf, l);
                }
                assert_eq!(markers(&buf), 1);
                assert!(line_at(&buf, row_of(&buf, "▸")).contains(labels[at]));
                assert!(one_line(&buf).contains(help[at]), "{}", all_text(&buf));
                assert_eq!(
                    line_at(&buf, h - 1).contains("enter connect"),
                    at == 2,
                    "{}",
                    line_at(&buf, h - 1)
                );
                a.on_key(press(KeyCode::Tab));
            }
            a.on_key(press(KeyCode::BackTab));
            let buf = draw_at(&a, w, h);
            assert!(line_at(&buf, row_of(&buf, "▸")).contains(labels[1]));
        }
    }

    /// A form longer than the window follows its cursor; the focused field
    /// used to be drawn below the fold.
    #[test]
    fn a_form_longer_than_the_window_keeps_the_focused_field_on_screen() {
        let mut a = app();
        let fields = (0..9).map(|i| field(&format!("f{i}"), false)).collect();
        a.sync_form_ready("x".into(), fields);
        for i in 0..9 {
            let buf = draw_at(&a, 40, 12);
            assert!(line_at(&buf, row_of(&buf, "▸")).contains(&format!("F{i}")));
            a.on_key(press(KeyCode::Down));
        }
    }

    /// A folder wider than the field keeps its end and the caret in view, with
    /// the whole path underneath; Esc drops everything typed.
    #[test]
    fn a_long_folder_shows_its_end_and_esc_discards_the_form() {
        let mut a = app();
        a.sync_form_ready("dir".into(), vec![field("path", false)]);
        let path = "/srv/machines/shared/everyone/harbor/planning/tasqx-sync";
        for c in path.chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        let buf = draw_at(&a, 56, 16);
        let row = line_at(&buf, row_of(&buf, "▸"));
        assert!(row.contains("tasqx-sync▏") && row.contains('…'), "{row}");
        assert!(all_text(&buf).replace(['\n', ' '], "").contains(path));
        assert_eq!(a.on_key(press(KeyCode::Esc)), None);
        a.sync_form_ready("dir".into(), vec![field("path", false)]);
        assert!(!all_text(&draw_at(&a, 56, 16)).contains("tasqx-sync"));
    }

    /// Windows reports AltGr as ctrl+alt: a backslash typed on a German
    /// keyboard is a character of the path.
    #[test]
    fn altgr_types_into_the_form() {
        let mut a = app();
        a.sync_form_ready("dir".into(), vec![field("path", false)]);
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        a.on_key(KeyEvent::new(KeyCode::Char('\\'), altgr));
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert_eq!(form.fields[0].value, "\\");
    }

    /// #78: at every supported size the question names the target and its last
    /// sync, what goes, what stays and the remote, with no setting help and no
    /// result left over from before it.
    #[test]
    fn the_disconnect_question_says_what_goes_and_what_stays() {
        for (w, h) in SIZES {
            for synced in [None, Some("2d ago".to_string())] {
                let mut a = app();
                a.sync = SyncInfo {
                    connector: Some("dir".into()),
                    version: synced.as_ref().map(|_| "abcd1234".into()),
                    synced_relative: synced.clone(),
                    encrypted: true,
                    ..SyncInfo::default()
                };
                a.sync_now_failed("the link dropped".into());
                a.on_key(press(KeyCode::Char('d')));
                let text = one_line(&draw_at(&a, w, h));
                let last = match synced {
                    None => "dir, never synced",
                    Some(_) => "dir, synced 2d ago (version abcd1234)",
                };
                for says in [
                    "Disconnect this store from dir?",
                    last,
                    "store's sync record and its saved passphrase",
                    "not touched",
                    "the folder setting of the dir connector",
                    "open only with this passphrase",
                    "y/Y disconnect",
                    "esc cancel",
                ] {
                    // The words, whatever line they wrapped onto.
                    assert!(text.contains(says), "{w}x{h}: {says:?} not in {text}");
                }
                assert!(!text.contains("Terminal theme"), "{text}");
                assert!(!text.contains("link dropped"), "{text}");
            }
        }
    }

    /// Only y and Y disconnect. Every other key keeps sync and says so.
    #[test]
    fn only_y_and_shift_y_disconnect() {
        for c in (' '..='~').filter(|c| !matches!(c, 'y' | 'Y')) {
            let mut a = in_mode("confirm");
            assert_eq!(a.on_key(press(KeyCode::Char(c))), None, "{c:?}");
            assert_eq!(a.mode, Mode::Browse, "{c:?}");
            assert_eq!(a.status, "kept sync through dir");
        }
        for c in ['y', 'Y'] {
            let mut a = in_mode("confirm");
            let act = a.on_key(press(KeyCode::Char(c)));
            assert_eq!(act, Some(Action::SyncDisconnect));
        }
    }

    /// A sync state that cannot be read is not "not set up": the line says
    /// unreadable, `s` asks the sync for the reason, and `d` gives it.
    #[test]
    fn an_unreadable_sync_state_is_not_reported_as_not_set_up() {
        let mut a = app();
        a.sync.problem = Some("sync: tasks.db.sync.json is not a valid sync state".into());
        let text = one_line(&draw_at(&a, 80, 24));
        assert!(text.contains("SYNC unreadable: sync:"), "{text}");
        assert!(!text.contains("not set up"), "{text}");
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), None);
        assert_eq!(a.mode, Mode::Browse);
        assert!(a.status.contains("not a valid sync state"));
        let act = a.on_key(press(KeyCode::Char('s')));
        assert_eq!(act, Some(Action::SyncNow));
    }

    /// The Sync line drops whole facts from the right, never half a word.
    #[test]
    fn the_sync_line_drops_whole_facts() {
        let sync = SyncInfo {
            connector: Some("dir".into()),
            version: Some("abcd1234".into()),
            synced_relative: Some("today".into()),
            encrypted: true,
            ..SyncInfo::default()
        };
        let fit = |room| sync_facts(&sync, room, "  ·  ", true);
        assert_eq!(fit(60), "dir  ·  synced today  ·  version abcd1234");
        assert_eq!(fit(30), "dir  ·  synced today");
        assert_eq!(fit(10), "dir");
    }

    /// No Unicode, no `…`, `·` or `▏` either, in any mode.
    #[test]
    fn every_mode_is_ascii_on_an_ascii_terminal() {
        let ascii = Caps {
            depth: ColorDepth::Ansi16,
            ansi: true,
            unicode: false,
        };
        for mode in ["browse", "pick", "sync pick", "form", "form end", "confirm"] {
            let mut a = in_mode(mode);
            if mode == "browse" {
                a.warn(config::store_home_message(
                    config::find("default_project").unwrap(),
                ));
            }
            for (w, h) in [(40, 12), (56, 16), (80, 24)] {
                let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                term.draw(|f| render(&a, &theme::load("slate", None), &ascii, f))
                    .unwrap();
                let text = all_text(term.backend().buffer());
                assert!(text.is_ascii(), "{mode} {w}x{h}:\n{text}");
            }
        }
    }

    // ---- D323, review round 1 -----------------------------------------------

    fn chord(c: char, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), mods)
    }

    /// Ctrl+Y is not `y`: neither with Ctrl nor with Alt does a key of the
    /// question, the list or a picker do what its letter does.
    #[test]
    fn a_key_with_ctrl_or_alt_is_not_its_letter() {
        let both = KeyModifiers::CONTROL | KeyModifiers::ALT;
        for mods in [KeyModifiers::CONTROL, KeyModifiers::ALT, both] {
            for c in ['y', 'Y'] {
                let mut a = in_mode("confirm");
                assert_eq!(a.on_key(chord(c, mods)), None, "{mods:?}+{c}");
                assert_eq!(a.mode, Mode::Browse);
            }
            for c in ['s', 'd', 'j', 'q'] {
                let mut a = in_mode("browse");
                let at = a.selected;
                assert_eq!(a.on_key(chord(c, mods)), None, "{mods:?}+{c}");
                assert_eq!((a.selected, &a.mode), (at, &Mode::Browse), "{mods:?}+{c}");
            }
            for mode in ["browse", "pick", "sync pick", "form end"] {
                let mut a = in_mode(mode);
                let before = a.mode.clone();
                assert_eq!(a.on_key(KeyEvent::new(KeyCode::Enter, mods)), None);
                assert_eq!(a.mode, before, "{mode}: {mods:?}+enter");
            }
        }
        let mut a = in_mode("confirm");
        assert_eq!(
            a.on_key(chord('Y', KeyModifiers::SHIFT)),
            Some(Action::SyncDisconnect)
        );
    }

    /// A question that was never drawn has no answer.
    #[test]
    fn a_question_nobody_saw_is_not_answered() {
        let mut a = in_mode("browse");
        a.on_key(press(KeyCode::Char('d')));
        assert_eq!(a.on_key(press(KeyCode::Char('y'))), None);
        assert!(a.is_asking());
    }

    fn connected(name: &str) -> SyncInfo {
        SyncInfo {
            connector: Some(name.into()),
            encrypted: true,
            ..SyncInfo::default()
        }
    }

    /// At the floor the question does not fit: `y` does nothing until every
    /// line of it was on screen, the strip does not offer it, and scrolling
    /// back does not take it away again. A new width wraps the words anew, so
    /// the reading starts over.
    #[test]
    fn y_answers_only_once_every_consequence_was_on_screen() {
        for name in ["dir", "r2", "harbor"] {
            let mut a = app();
            a.sync = connected(name);
            a.sync.target = Some("/srv/machines/shared/everyone/harbor/tasqx".into());
            a.on_key(press(KeyCode::Char('d')));
            let mut seen = String::new();
            let mut steps = 0;
            loop {
                let buf = draw_at(&a, 40, 12);
                let text = one_line(&buf);
                let end = text.contains("removed here.");
                assert_eq!(text.contains("y/Y disconnect"), end, "{name}: {text}");
                assert_eq!(text.contains("j/k read on"), !end, "{name}: {text}");
                assert!(text.contains(" of "), "{name}: no range: {text}");
                seen.push_str(&text);
                if end {
                    break;
                }
                assert_eq!(a.on_key(press(KeyCode::Char('y'))), None, "{name}: {text}");
                assert!(a.is_asking() && a.status.contains("read to the end"));
                a.on_key(press(KeyCode::Char('j')));
                steps += 1;
                assert!(steps < 40, "{name}: the end never came");
            }
            assert!(steps > 0, "{name} fits, so this proves nothing");
            for says in ["Connected", "Target", "Removes", "Remote", "Keeps"] {
                assert!(seen.contains(says), "{name}: {says}");
            }
            a.on_key(press(KeyCode::Char('k')));
            draw_at(&a, 40, 12);
            assert!(a.question.is_read(), "scrolling back unread it");
            draw_at(&a, 41, 12);
            assert_eq!(a.on_key(press(KeyCode::Char('y'))), None, "a new width");
            for _ in 0..40 {
                a.on_key(press(KeyCode::Down));
                draw_at(&a, 41, 12);
            }
            assert_eq!(
                a.on_key(press(KeyCode::Char('y'))),
                Some(Action::SyncDisconnect)
            );
            assert_eq!(a.status, "disconnecting…");
        }
    }

    /// The question names where the snapshots are, or says that it cannot, and
    /// what each connector keeps on this machine.
    #[test]
    fn the_question_names_the_target_and_what_each_connector_keeps() {
        let ask = |sync: SyncInfo| {
            let mut a = app();
            a.sync = sync;
            a.on_key(press(KeyCode::Char('d')));
            one_line(&draw_at(&a, 100, 30))
        };
        let with = |name: &str, target: &str| SyncInfo {
            target: Some(target.into()),
            ..connected(name)
        };
        let dir = ask(with("dir", "/srv/tasqx-sync"));
        assert!(dir.contains("Target /srv/tasqx-sync"), "{dir}");
        assert!(
            dir.contains("the folder setting of the dir connector"),
            "{dir}"
        );
        assert!(
            !dir.contains("credential") && !dir.contains("keyring"),
            "{dir}"
        );

        let r2 = ask(with("r2", "bucket b, object key o, account a"));
        assert!(
            r2.contains("Target bucket b, object key o, account a"),
            "{r2}"
        );
        assert!(r2.contains("Secret Access Key in the OS keyring"), "{r2}");

        let other = ask(connected("harbor"));
        let says = "not known: the harbor connector does not tell tasqx";
        assert!(other.contains(says), "{other}");
        assert!(other.contains("can include a credential"), "{other}");
        let gone = ask(connected("dir"));
        assert!(
            gone.contains("the settings of dir cannot be read"),
            "{gone}"
        );
    }

    /// A passphrase file that is there and cannot be read is still one that is
    /// removed, so the question warns of it; and the Sync line says it before
    /// the date, where a narrow window keeps it.
    #[test]
    fn a_passphrase_that_cannot_be_read_is_said_and_still_warned_of() {
        let mut a = app();
        a.sync = SyncInfo {
            encrypted: false,
            problem: Some("tasks.db.sync.key: stream did not contain valid UTF-8".into()),
            synced_relative: Some("2d ago".into()),
            ..connected("dir")
        };
        let text = one_line(&draw_at(&a, 56, 16));
        assert!(text.contains("SYNC dir · passphrase unreadable"), "{text}");
        a.on_key(press(KeyCode::Char('d')));
        let text = one_line(&draw_at(&a, 80, 24));
        assert!(text.contains("open only with this passphrase"), "{text}");
        assert!(text.contains("and its saved passphrase"), "{text}");
    }

    /// A disconnect that stopped halfway leaves something: the screen says
    /// what, and `d` is still there to finish it.
    #[test]
    fn a_half_finished_disconnect_says_what_is_left_and_d_finishes_it() {
        let mut a = in_mode("confirm");
        a.sync_disconnect_failed(connected("dir"), "the key is in use".into());
        let nothing = "not disconnected: nothing was removed, d tries again. the key is in use";
        assert_eq!(a.status, nothing);
        let record = SyncInfo {
            encrypted: false,
            ..connected("dir")
        };
        a.sync_disconnect_failed(record, "why".into());
        assert!(a.status.contains("this store's sync record is still there"));

        let left = SyncInfo {
            key_left: true,
            ..SyncInfo::default()
        };
        a.sync_disconnect_failed(left, "why".into());
        assert!(a.status.contains("the saved passphrase is still there"));
        a.status.clear();
        let text = one_line(&draw_at(&a, 56, 16));
        assert!(
            text.contains("saved passphrase left · d removes it"),
            "{text}"
        );
        assert!(!text.contains("not set up"), "{text}");
        a.on_key(press(KeyCode::Char('d')));
        let text = one_line(&draw_at(&a, 56, 16));
        assert!(text.contains("Remove the saved passphrase?"), "{text}");
        assert!(text.contains("open only with this passphrase"), "{text}");
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            Some(Action::SyncDisconnect)
        );
    }

    /// Nothing that holds what was typed prints it.
    #[test]
    fn debug_output_holds_no_typed_value() {
        let mut a = app();
        a.sync_form_ready("x".into(), vec![field("path", false), field("token", true)]);
        if let Mode::SyncForm(form) = &mut a.mode {
            for i in 0..form.len() {
                *form.value_mut(i) = "hunter2".into();
            }
            form.cursor = form.len() - 1;
            let field = format!("{:?} {:#?}", form.fields[1], form);
            assert!(
                !field.contains("hunter2") && field.contains("token"),
                "{field}"
            );
        }
        let mode = format!("{:?} {:#?}", a.mode, a.mode);
        assert!(!mode.contains("hunter2"), "{mode}");
        let action = a.on_key(press(KeyCode::Enter)).expect("submits");
        let said = format!("{action:?} {action:#?}");
        assert!(
            !said.contains("hunter2") && said.contains("SyncSubmit"),
            "{said}"
        );
    }

    /// Pasted text goes into the focused field, whole. One with a control
    /// character goes nowhere, and says so; outside the form a paste is
    /// nothing.
    #[test]
    fn a_paste_is_text_for_the_focused_field_and_nothing_else() {
        let typed = |a: &App| match &a.mode {
            Mode::SyncForm(f) => (f.fields[0].value.clone(), f.passphrase.clone(), f.cursor),
            m => panic!("left the form: {m:?}"),
        };
        let mut a = app();
        a.sync_form_ready("dir".into(), vec![field("path", false)]);
        a.paste("/srv/q?yd 日本 🦀");
        assert_eq!(typed(&a), ("/srv/q?yd 日本 🦀".into(), String::new(), 0));
        for bad in ["one\ntwo", "one\ttwo", "\x1b", "a\u{9b}31m", "\r\n"] {
            a.paste(bad);
            assert_eq!(typed(&a), ("/srv/q?yd 日本 🦀".into(), String::new(), 0));
            let text = one_line(&draw_at(&a, 80, 24));
            assert!(text.contains("Not entered: the text holds"), "{text}");
        }
        a.on_key(press(KeyCode::Char('x')));
        assert!(!one_line(&draw_at(&a, 80, 24)).contains("Not entered"));

        for mode in ["browse", "pick", "sync pick", "confirm"] {
            let mut a = in_mode(mode);
            let before = a.mode.clone();
            a.paste("yqd\n");
            assert_eq!(a.mode, before, "{mode}");
        }
    }

    /// AltGr is ctrl+alt on Windows, for every character: `c` too, which was
    /// taken for Ctrl-C and closed the screen.
    #[test]
    fn ctrl_alt_c_is_a_character_and_ctrl_c_still_leaves() {
        let mut a = app();
        a.sync_form_ready("dir".into(), vec![field("path", false)]);
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        assert_eq!(a.on_key(chord('c', altgr)), None);
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form");
        };
        assert_eq!(form.fields[0].value, "c");
        assert_eq!(
            a.on_key(chord('c', KeyModifiers::CONTROL)),
            Some(Action::Quit)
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
}
