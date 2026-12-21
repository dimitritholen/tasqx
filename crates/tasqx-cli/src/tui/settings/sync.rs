//! The settings screen's sync state: what the Sync line knows, the connect
//! form, the disconnect question, and the keys and results that move them.

use std::cell::Cell;
use std::collections::BTreeMap;

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use tasqx_core::remote;

use super::{chorded, Action, App, Mode};

/// What stands for a typed value in `Debug` output. A form holds secrets, and
/// a panic message or a stray debug print must not carry them (D323).
pub(super) const TYPED: &str = "<typed>";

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
    pub(super) fn new(connector: String, fields: Vec<remote::Field>) -> Self {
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
    pub(super) fn len(&self) -> usize {
        self.fields.len() + 2
    }

    pub(super) fn is_secret(&self, i: usize) -> bool {
        self.fields.get(i).is_none_or(|f| f.secret)
    }

    pub(super) fn label(&self, i: usize) -> &str {
        match self.fields.get(i) {
            Some(f) => &f.label,
            None if i == self.fields.len() => "Sync passphrase",
            None => "Confirm passphrase",
        }
    }

    pub(super) fn value(&self, i: usize) -> &str {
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
    /// Whether there is a passphrase file, readable or not. One with no
    /// connection beside it is a disconnect or a connect that stopped halfway.
    pub key_file: bool,
}

/// How much of the disconnect question has been on screen. The frame fills it
/// in, as it does the help's scroll bound, because only the frame knows how
/// the words wrapped; until one was drawn nothing has been read, and `y` has
/// nothing to answer.
#[derive(Default)]
pub(super) struct Question {
    pub(super) scroll: Cell<usize>,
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
    pub(super) fn laid_out(&self, width: u16, total: usize) {
        let before = (self.width.replace(width), self.total.replace(total));
        if before != (width, total) {
            self.scroll.set(0);
            self.read.set(0);
        }
    }

    /// `height` lines from `start` were on screen.
    pub(super) fn saw(&self, start: usize, height: usize) {
        let total = self.total.get();
        // Only what follows on from what was read: a jump has skipped lines.
        if start <= self.read.get() {
            self.read
                .set(self.read.get().max((start + height).min(total)));
        }
        self.max.set(total.saturating_sub(height));
    }

    pub(super) fn is_read(&self) -> bool {
        self.total.get() > 0 && self.read.get() >= self.total.get()
    }
}

impl App {
    /// Whether the disconnect question is open.
    pub fn is_asking(&self) -> bool {
        self.mode == Mode::SyncConfirmDisconnect
    }

    /// Whether keys type into a field.
    pub fn is_typing(&self) -> bool {
        matches!(self.mode, Mode::SyncForm(_))
    }

    /// Pasted text goes into the focused field of the form, and nowhere else:
    /// it is never read as keys.
    pub fn paste(&mut self, text: &str) {
        if let Mode::SyncForm(form) = &mut self.mode {
            form.enter(text);
        }
    }

    pub(super) fn on_key_sync_pick(&mut self, code: KeyCode) -> Option<Action> {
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
    pub(super) fn on_key_sync_form(&mut self, key: KeyEvent) -> Option<Action> {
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
            KeyCode::Char(c) if !crate::tui::ctrl_chord(&key) => {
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
                let secret = form
                    .fields
                    .iter()
                    .filter(|f| f.secret)
                    .map(|f| f.key.clone())
                    .collect();
                let (name, passphrase) = (form.connector.clone(), form.passphrase.clone());
                self.say(format!("connecting to {name}…"));
                Some(Action::SyncSubmit {
                    name,
                    values,
                    secret,
                    passphrase,
                })
            }
            _ => None,
        }
    }

    /// `y` answers only what has been on screen to its end. Every key that is
    /// not `y`, or not only `y`, keeps sync.
    pub(super) fn on_key_sync_confirm(&mut self, key: KeyEvent) -> Option<Action> {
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

    /// `d`: ask, about what is there now. `info` is read for this question,
    /// because a file that was locked at the last look may not be any more.
    pub fn ask_disconnect(&mut self, info: SyncInfo) {
        self.sync = info;
        match (&self.sync.connector, &self.sync.problem) {
            (None, Some(why)) => self.warn(why.clone()),
            (None, None) if !self.sync.key_file => self.warn("sync is not set up"),
            _ => {
                // The question owns the screen: a result left over from
                // before it is not part of it.
                self.status.clear();
                self.question = Question::default();
                self.mode = Mode::SyncConfirmDisconnect;
            }
        }
    }

    /// `key` was not taken because it was never let go. Said of the answer
    /// only: any other held key has already done what it does.
    pub fn still_held(&mut self, key: &KeyEvent) {
        if self.is_asking() && matches!(key.code, KeyCode::Char('y' | 'Y')) {
            self.warn("let go of y for a moment, then press it");
        }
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
        // A record that cannot be read is there all the same.
        let record = info.connector.is_some() || info.problem.is_some();
        let left = match (record, info.key_file) {
            (true, true) => "nothing was removed",
            (true, false) => "this store's sync record is still there",
            (false, _) => "the saved passphrase is still there",
        };
        self.warn(format!(
            "not disconnected: {left}, d tries again. {message}"
        ));
        self.sync = info;
        self.mode = Mode::Browse;
    }
}

#[cfg(test)]
mod tests;
