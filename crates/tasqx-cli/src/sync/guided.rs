//! `tasqx sync setup` as a dialogue: where to keep the copy, and with which
//! passphrase (D352). It only asks. `setup` does what was answered.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::cloud_folders::{expand_home, CloudFolder};
use super::copy_folder::{is_in_use, OWN_FOLDER};
use super::prompt::{Key, Person};
use super::word_passphrase::propose;
use crate::render::{san, width, wrap_words};
use crate::theme::Ctx;

/// Where the copy goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// Through `dir`, in this very folder.
    Folder(PathBuf),
    /// Through `r2`.
    R2,
}

/// Whether the remote holds a copy already, which has a passphrase already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Before {
    Nothing,
    Copy,
    /// Only the person knows: tasqx cannot look into a bucket before setup.
    Unknown,
}

/// Rows past this one have no digit to press.
const MOST_FOLDERS: usize = 9;

/// The questions, asked of `person` and laid out for `ctx`.
pub(super) struct Dialogue<'a> {
    pub(super) person: &'a mut dyn Person,
    pub(super) ctx: &'a Ctx,
}

impl Dialogue<'_> {
    /// Ask for the place until one is confirmed.
    pub(super) fn place(
        &mut self,
        folders: &[CloudFolder],
        home: Option<&Path>,
    ) -> Result<Place, ApiError> {
        let folders = &folders[..folders.len().min(MOST_FOLDERS)];
        loop {
            self.list(folders, home);
            let folder = match self.person.key(&place_keys(folders.len()))? {
                Key::Char('r') => return Ok(Place::R2),
                Key::Char('p') => self.typed_folder(home)?,
                Key::Char(digit) => digit
                    .to_digit(10)
                    .and_then(|n| folders.get((n as usize).checked_sub(1)?))
                    .map(|folder| folder.path.join(OWN_FOLDER)),
                Key::Enter => None,
            };
            if let Some(folder) = folder {
                if self.confirmed(&folder)? {
                    return Ok(Place::Folder(folder));
                }
            }
        }
    }

    fn list(&mut self, folders: &[CloudFolder], home: Option<&Path>) {
        self.heading("Where should tasqx keep the shared copy?");
        let mut rows: Vec<(String, &str, String)> = folders
            .iter()
            .enumerate()
            .map(|(i, f)| ((i + 1).to_string(), f.name, under_home(&f.path, home)))
            .collect();
        if rows.is_empty() {
            self.prose(
                "No OneDrive, Dropbox or iCloud Drive folder was found on this computer. \
                 Type the path of a folder that your other computers can reach too.",
            );
        }
        rows.extend([
            ("p".into(), "Another folder", "type its path".into()),
            ("r".into(), "Cloudflare R2", "a storage bucket".into()),
            ("esc".into(), "Cancel", String::new()),
        ]);
        self.rows(&rows);
    }

    /// The folder typed, `None` to go back to the list. One that holds other
    /// files gets a folder of tasqx's own inside it, as a cloud folder does.
    fn typed_folder(&mut self, home: Option<&Path>) -> Result<Option<PathBuf>, ApiError> {
        let typed = self.person.line("Folder, or Enter to go back")?;
        self.gap();
        // A file manager's "copy as path" puts quotes around it.
        let text = typed.trim().trim_matches('"');
        if text.is_empty() {
            return Ok(None);
        }
        let Some(folder) = expand_home(text, home).filter(|p| p.is_absolute()) else {
            self.refused(&format!(
                "{} is not a whole path. Type it from the start, such as {}",
                san(text),
                if cfg!(windows) {
                    r"D:\Shared\tasqx."
                } else {
                    "/mnt/shared/tasqx."
                }
            ));
            return Ok(None);
        };
        Ok(Some(if is_in_use(&folder) {
            folder.join(OWN_FOLDER)
        } else {
            folder
        }))
    }

    fn confirmed(&mut self, folder: &Path) -> Result<bool, ApiError> {
        self.heading("tasqx will keep the shared copy in this folder:");
        self.person.say(&format!(
            "  {}\n\n",
            self.ctx.paint("card.strong", &shown(folder))
        ));
        self.rows(&[
            ("enter".into(), "Use this folder", String::new()),
            ("b".into(), "Back", String::new()),
            ("esc".into(), "Cancel", String::new()),
        ]);
        Ok(self.person.key(&[Key::Enter, Key::Char('b')])? == Key::Enter)
    }

    /// The passphrase, twice as [`AskTwice`](super::answers::AskTwice) wants
    /// it. One is proposed only where no copy has one already.
    pub(super) fn passphrase(&mut self, before: Before) -> Result<(String, String), ApiError> {
        if before == Before::Copy || (before == Before::Unknown && self.holds_a_copy()?) {
            self.heading("Type the passphrase of the copy that is there");
            self.prose(
                "Setup changes nothing in that copy. With another passphrase tasqx cannot \
                 read it, and `tasqx sync` then stops and changes nothing.",
            );
            return self.person.passphrase_twice();
        }
        let proposed = propose()?;
        self.heading("Your sync passphrase");
        for line in wrap_words(&proposed, self.room()) {
            let line = self.ctx.paint("card.strong", &line);
            self.person.say(&format!("  {line}\n"));
        }
        self.person.say("\n");
        self.prose(
            "Write these six words down now, with a space between each, and keep them \
             somewhere else than on this computer. The copy is encrypted with them: without \
             them nobody can read it, and your other computers need them too.",
        );
        self.rows(&[
            ("enter".into(), "Use this passphrase", String::new()),
            ("o".into(), "Type my own", String::new()),
            ("esc".into(), "Cancel", String::new()),
        ]);
        match self.person.key(&[Key::Enter, Key::Char('o')])? {
            Key::Enter => Ok((proposed.clone(), proposed)),
            Key::Char(_) => self.person.passphrase_twice(),
        }
    }

    fn holds_a_copy(&mut self) -> Result<bool, ApiError> {
        self.heading("Is there already a tasqx copy, from this or another computer?");
        self.rows(&[
            ("y".into(), "Yes", "type its passphrase".into()),
            ("n".into(), "No", "make a new passphrase".into()),
            ("esc".into(), "Cancel", String::new()),
        ]);
        Ok(self.person.key(&[Key::Char('y'), Key::Char('n')])? == Key::Char('y'))
    }

    /// Why an answer was not taken, before the question is asked again.
    pub(super) fn refused(&mut self, why: &str) {
        for line in wrap_words(why, self.ctx.cols) {
            self.person
                .say(&format!("{}\n", self.ctx.paint("danger", &line)));
        }
        self.gap();
    }

    pub(super) fn note(&mut self, text: &str) {
        self.prose(text);
    }

    /// A blank line, under what was typed or asked another way.
    pub(super) fn gap(&mut self) {
        self.person.say("\n");
    }

    /// Every part ends in a blank line, so the next one needs none above it.
    fn heading(&mut self, text: &str) {
        for line in wrap_words(text, self.ctx.cols) {
            self.person
                .say(&format!("{}\n", self.ctx.paint("header", &line)));
        }
        self.person.say("\n");
    }

    fn prose(&mut self, text: &str) {
        for line in wrap_words(text, self.room()) {
            self.person.say(&format!("  {line}\n"));
        }
        self.person.say("\n");
    }

    fn room(&self) -> usize {
        self.ctx.cols.saturating_sub(2)
    }

    /// A key, what it does, and a detail. The detail goes under its row in all
    /// of them when one does not fit beside it: a path is never cut.
    fn rows(&mut self, rows: &[(String, &str, String)]) {
        const KEY: usize = 9;
        let name = rows.iter().map(|r| width(r.1)).max().unwrap_or(0);
        let detail = rows.iter().map(|r| width(&r.2)).max().unwrap_or(0);
        let beside = KEY + name + 2 + detail <= self.ctx.cols;
        for (key, what, more) in rows {
            let pad = " ".repeat(KEY.saturating_sub(2 + width(key)));
            let mut row = format!("  {}{pad}{what}", self.ctx.paint("accent", key));
            if !more.is_empty() {
                let gap = if beside {
                    " ".repeat(name - width(what) + 2)
                } else {
                    format!("\n{}", " ".repeat(KEY))
                };
                row.push_str(&gap);
                row.push_str(&self.ctx.paint("muted", more));
            }
            row.push('\n');
            self.person.say(&row);
        }
        self.person.say("\n");
    }
}

/// A path as it is shown: without control characters, which a name can hold.
fn shown(path: &Path) -> String {
    san(&path.to_string_lossy())
}

/// `path` with `~` for the home folder, for a list that has no room for more.
/// The question after it shows the whole path.
fn under_home(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => shown(&Path::new("~").join(rest)),
        None => shown(path),
    }
}

fn place_keys(folders: usize) -> Vec<Key> {
    let digits = (1..=folders).filter_map(|n| char::from_digit(n as u32, 10));
    digits.chain(['p', 'r']).map(Key::Char).collect()
}

#[cfg(test)]
pub(super) mod tests;
