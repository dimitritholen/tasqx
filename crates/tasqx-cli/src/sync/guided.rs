//! `tasqx sync setup` as a dialogue: where to keep the copy, and with which
//! passphrase (D352). It only asks. `setup` does what was answered.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::cloud_folders::{expand_home, CloudFolder};
use super::connection::Connection;
use super::copy_folder::{holds_a_copy_itself, is_in_use, which_hold_a_copy, OWN_FOLDER};
use super::layout::{self, row, Row};
use super::person::{Key, Person};
use super::trial::Copy;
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Before {
    Nothing,
    /// Its snapshots, to try a passphrase on.
    Copy(Copy),
    /// Only the person knows: tasqx cannot look into another connector's remote
    /// before setup.
    Unknown,
}

/// A folder that a key or a line chose.
enum Chosen {
    /// It is yet to be confirmed.
    Folder(PathBuf),
    /// Its path was shown and agreed to.
    Agreed(PathBuf),
}

/// Rows past this one have no digit to press.
const MOST_FOLDERS: usize = 9;

/// The questions, asked of `person` and laid out for `ctx`.
pub(super) struct Dialogue<'a> {
    pub(super) person: &'a mut dyn Person,
    pub(super) ctx: &'a Ctx,
}

impl Dialogue<'_> {
    /// Ask for the place until one is confirmed. `now`: where this store syncs,
    /// which a question that takes its place says.
    pub(super) fn place(
        &mut self,
        folders: &[CloudFolder],
        home: Option<&Path>,
        now: Option<&Connection>,
    ) -> Result<Place, ApiError> {
        let folders = &folders[..folders.len().min(MOST_FOLDERS)];
        loop {
            self.list(folders, home);
            let chosen = match self.person.key(&place_keys(folders.len()))? {
                Key::Char('r') => return Ok(Place::R2),
                Key::Char('p') => self.typed_folder(home)?.map(Chosen::Folder),
                Key::Char(digit) => digit
                    .to_digit(10)
                    .and_then(|n| folders.get((n as usize).checked_sub(1)?))
                    .map_or(Ok(None), |folder| self.inside(&folder.path, now))?,
                Key::Enter => None,
            };
            match chosen {
                Some(Chosen::Agreed(folder)) => return Ok(Place::Folder(folder)),
                Some(Chosen::Folder(folder)) if self.confirmed(&folder, now)? => {
                    return Ok(Place::Folder(folder));
                }
                _ => {}
            }
        }
    }

    fn list(&mut self, folders: &[CloudFolder], home: Option<&Path>) {
        self.heading("Where should tasqx keep the shared copy?");
        let copies = which_hold_a_copy(folders);
        let mut rows: Vec<Row> = folders
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let holds = copies.get(i) == Some(&true);
                let row = Row::with((i + 1).to_string(), f.name, under_home(&f.path, home));
                row.marked(if holds { "  has a tasqx copy" } else { "" })
            })
            .collect();
        if rows.is_empty() {
            self.prose(
                "No OneDrive, Dropbox or iCloud Drive folder was found on this computer. \
                 Type the path of a folder that your other computers can reach too.",
            );
        }
        rows.extend([
            Row::with("p", "Another folder", "type its path"),
            Row::with("r", "Cloudflare R2", "a storage bucket"),
            row("esc", "Cancel"),
        ]);
        self.rows(&rows);
    }

    /// The folder typed, `None` to go back to the list.
    fn typed_folder(&mut self, home: Option<&Path>) -> Result<Option<PathBuf>, ApiError> {
        let typed = self.person.line("Folder, or Enter to go back")?;
        self.gap();
        let text = typed.trim().trim_matches('"');
        if text.is_empty() {
            return Ok(None);
        }
        let folder = whole_folder(text, home);
        Ok(folder.map_err(|why| self.refused(&why)).ok())
    }

    /// The folder to use in a cloud folder: tasqx's own, or the cloud folder
    /// itself when the person keeps the copy that an earlier setup by path put
    /// right in it. `None` to go back to the list.
    fn inside(
        &mut self,
        cloud: &Path,
        now: Option<&Connection>,
    ) -> Result<Option<Chosen>, ApiError> {
        let own = cloud.join(OWN_FOLDER);
        if !holds_a_copy_itself(cloud) {
            return Ok(Some(Chosen::Folder(own)));
        }
        self.heading("There is a tasqx copy right in this folder already:");
        self.whole_line(&shown(cloud));
        self.takes_the_place_of(now, &Connection::to_folder(cloud));
        let other = if holds_a_copy_itself(&own) {
            "Use the other copy, in tasqx-sync"
        } else {
            "Leave it, and start a new one in tasqx-sync"
        };
        self.rows(&[
            row("enter", "Join that copy"),
            row("n", other),
            row("b", "Back"),
            row("esc", "Cancel"),
        ]);
        let offered = [Key::Enter, Key::Char('n'), Key::Char('b')];
        Ok(match self.person.key(&offered)? {
            Key::Enter => Some(Chosen::Agreed(cloud.to_path_buf())),
            Key::Char('n') => Some(Chosen::Folder(own)),
            Key::Char(_) => None,
        })
    }

    fn confirmed(&mut self, folder: &Path, now: Option<&Connection>) -> Result<bool, ApiError> {
        // By its names alone: what is read of a file that is only online is
        // downloaded, and the person has not agreed to this folder yet.
        let (heading, agree) = match holds_a_copy_itself(folder) {
            true => ("There is a tasqx copy in this folder:", "Join this copy"),
            false => (
                "tasqx will keep the shared copy in this folder:",
                "Use this folder",
            ),
        };
        self.heading(heading);
        self.whole_line(&shown(folder));
        self.takes_the_place_of(now, &Connection::to_folder(folder));
        self.rows(&[row("enter", agree), row("b", "Back"), row("esc", "Cancel")]);
        Ok(self.person.key(&[Key::Enter, Key::Char('b')])? == Key::Enter)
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

    /// `text` whole on its line, for a terminal to select: never wrapped at a
    /// word.
    fn whole_line(&mut self, text: &str) {
        let text = self.ctx.paint("card.strong", text);
        self.person.say(&format!("  {text}\n\n"));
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

/// The folder for the copy that `typed` names, or why it names none. One that
/// holds other files gives tasqx's own folder inside it.
pub(super) fn whole_folder(typed: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    // A file manager's "copy as path" puts quotes around it.
    let text = typed.trim().trim_matches('"');
    let folder = expand_home(text, home).filter(|p| p.is_absolute());
    let folder = folder.ok_or_else(|| {
        format!(
            "{} is not a whole path. Type it from the start, such as {}",
            san(text),
            if cfg!(windows) {
                r"D:\Shared\tasqx."
            } else {
                "/mnt/shared/tasqx."
            }
        )
    })?;
    Ok(match is_in_use(&folder) {
        true => folder.join(OWN_FOLDER),
        false => folder,
    })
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

pub(super) mod automatic;
mod joining;
mod passphrase;
mod replacing;
#[cfg(test)]
pub(super) mod tests;
