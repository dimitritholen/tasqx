//! `tasqx sync setup` as a dialogue: where to keep the copy, and with which
//! passphrase (D352). It only asks. `setup` does what was answered.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::cloud_folders::{expand_home, CloudFolder};
use super::copy_folder::{is_in_use, OWN_FOLDER};
use super::layout::{self, row, Row};
use super::prompt::{Key, Person};
use super::word_passphrase::propose;
use crate::render::san;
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
        let mut rows: Vec<Row> = folders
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
            row("esc", "Cancel"),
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
        // Whole on its line, for a terminal to select: never wrapped at a word.
        let path = self.ctx.paint("card.strong", &shown(folder));
        self.person.say(&format!("  {path}\n\n"));
        self.rows(&[
            row("enter", "Use this folder"),
            row("b", "Back"),
            row("esc", "Cancel"),
        ]);
        Ok(self.person.key(&[Key::Enter, Key::Char('b')])? == Key::Enter)
    }

    /// Whether the remote holds a copy, which has a passphrase already.
    pub(super) fn holds_a_copy(&mut self, before: Before) -> Result<bool, ApiError> {
        match before {
            Before::Nothing => Ok(false),
            Before::Copy => Ok(true),
            Before::Unknown => self.is_there_a_copy(),
        }
    }

    fn is_there_a_copy(&mut self) -> Result<bool, ApiError> {
        self.heading("Is there already a tasqx copy, from this or another computer?");
        self.rows(&[
            ("y".into(), "Yes", "type its passphrase".into()),
            ("n".into(), "No", "make a new passphrase".into()),
            row("esc", "Cancel"),
        ]);
        Ok(self.person.key(&[Key::Char('y'), Key::Char('n')])? == Key::Char('y'))
    }

    /// The passphrase of a copy that is there, twice as
    /// [`AskTwice`](super::answers::AskTwice) wants it.
    pub(super) fn passphrase_of_the_copy(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Type the passphrase of the copy that is there");
        self.prose(
            "Setup changes nothing in that copy. With another passphrase tasqx cannot \
             read it, and `tasqx sync` then stops and changes nothing.",
        );
        self.person.passphrase_twice()
    }

    /// The passphrase of a new copy, twice: the one proposed, or their own. The
    /// words are on a page of their own, which the terminal does not keep.
    pub(super) fn new_passphrase(&mut self) -> Result<(String, String), ApiError> {
        let proposed = propose()?;
        let page = self.proposal(&proposed);
        let offered = [Key::Enter, Key::Char('o')];
        match self.person.key_on_a_page(&page, &offered)? {
            Some(Key::Enter) => Ok((proposed.clone(), proposed)),
            Some(Key::Char(_)) => self.own_passphrase(),
            None => {
                self.prose(
                    "This terminal keeps all that it shows, so tasqx proposes no passphrase \
                     here.",
                );
                self.own_passphrase()
            }
        }
    }

    fn own_passphrase(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Your sync passphrase");
        self.prose(
            "Type one of several words, and keep it somewhere else than on this computer. \
             Without it nobody can read the copy.",
        );
        self.person.passphrase_twice()
    }

    fn proposal(&self, words: &str) -> String {
        let ctx = self.ctx;
        layout::heading(ctx, "Your sync passphrase")
            + &layout::strong(ctx, words)
            + &layout::prose(
                ctx,
                "Write these six words down now, with a space between each, and keep them \
                 somewhere else than on this computer. The copy is encrypted with them: \
                 without them nobody can read it, and your other computers need them too. \
                 tasqx shows them only here, and only now.",
            )
            + &layout::rows(
                ctx,
                &[
                    row("enter", "Use this passphrase"),
                    row("o", "Type my own"),
                    row("esc", "Cancel"),
                ],
            )
    }

    /// What is left to do once a new copy is set up.
    pub(super) fn is_set_up(&mut self) {
        self.heading("A new sync passphrase is set");
        self.prose("tasqx does not show it again.");
    }

    /// Why an answer was not taken, before the question is asked again.
    pub(super) fn refused(&mut self, why: &str) {
        self.person.say(&layout::painted(self.ctx, "danger", why));
        self.gap();
    }

    pub(super) fn note(&mut self, text: &str) {
        self.prose(text);
    }

    /// A blank line, under what was typed or asked another way.
    pub(super) fn gap(&mut self) {
        self.person.say("\n");
    }

    fn heading(&mut self, text: &str) {
        self.person.say(&layout::heading(self.ctx, text));
    }

    fn prose(&mut self, text: &str) {
        self.person.say(&layout::prose(self.ctx, text));
    }

    fn rows(&mut self, rows: &[Row]) {
        self.person.say(&layout::rows(self.ctx, rows));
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
