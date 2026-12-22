use std::collections::VecDeque;
use std::time::Duration;

use super::super::prompt::cancelled;
use super::super::seal::{seal, SyncKey};
use super::super::secret_screen::{Size, View};
use super::super::tests::scratch;
use super::super::trial::Sealed;
use super::super::word_passphrase::WORDS;
use super::passphrase::proposal;
use super::*;
use crate::render::width;
use crate::theme::{default_theme, Caps};

/// What the person does at each question.
pub(in crate::sync) enum Does {
    Press(Key),
    Type(&'static str),
    TypePath(PathBuf),
    TypeOnce(&'static str),
    TypeTwice(&'static str),
}

/// A person who follows a script, and all that was said.
pub(in crate::sync) struct Script {
    does: VecDeque<Does>,
    /// What the terminal keeps.
    pub(in crate::sync) said: String,
    /// The pages it does not.
    pub(in crate::sync) pages: String,
    pub(in crate::sync) has_pages: bool,
}

impl Script {
    pub(in crate::sync) fn new(does: impl IntoIterator<Item = Does>) -> Script {
        Script {
            does: does.into_iter().collect(),
            said: String::new(),
            pages: String::new(),
            has_pages: true,
        }
    }
}

impl Person for Script {
    fn say(&mut self, text: &str) {
        self.said.push_str(text);
    }

    /// The end of the script is Esc.
    fn key(&mut self, offered: &[Key]) -> Result<Key, ApiError> {
        match self.does.pop_front() {
            None => Err(cancelled()),
            Some(Does::Press(key)) => {
                assert!(offered.contains(&key), "{key:?} is not in {offered:?}");
                Ok(key)
            }
            Some(_) => panic!("asked for a key:\n{}", self.said),
        }
    }

    fn key_on_a_page(
        &mut self,
        page: &dyn Fn(Size) -> View,
        offered: &[Key],
    ) -> Result<Option<Key>, ApiError> {
        if !self.has_pages {
            return Ok(None);
        }
        self.pages.push_str(&page((56, 24)).text);
        self.key(offered).map(Some)
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        while !done(Duration::from_millis(5)) {}
        Ok(())
    }

    fn line(&mut self, _: &str) -> Result<String, ApiError> {
        match self.does.pop_front() {
            Some(Does::Type(text)) => Ok(text.into()),
            Some(Does::TypePath(path)) => Ok(path.display().to_string()),
            _ => panic!("asked for a line:\n{}", self.said),
        }
    }

    fn passphrase(&mut self) -> Result<String, ApiError> {
        match self.does.pop_front() {
            None => Err(cancelled()),
            Some(Does::TypeOnce(text)) => Ok(text.into()),
            _ => panic!("asked for the passphrase of a copy:\n{}", self.said),
        }
    }

    fn passphrase_twice(&mut self) -> Result<(String, String), ApiError> {
        match self.does.pop_front() {
            Some(Does::TypeTwice(text)) => Ok((text.into(), text.into())),
            _ => panic!("asked for a passphrase:\n{}", self.said),
        }
    }
}

pub(in crate::sync) fn plain(cols: usize) -> Ctx {
    Ctx::new(default_theme(), Caps::PLAIN).with_cols(cols)
}

fn press(key: char) -> Does {
    Does::Press(Key::Char(key))
}

const ENTER: Does = Does::Press(Key::Enter);

fn cloud(name: &'static str, path: &str) -> CloudFolder {
    CloudFolder {
        name,
        path: path.into(),
    }
}

/// The place that these answers lead to, and what was said.
fn place(folders: &[CloudFolder], does: Vec<Does>) -> (Result<Place, ApiError>, String) {
    let mut person = Script::new(does);
    let place = Dialogue {
        person: &mut person,
        ctx: &plain(100),
    }
    .place(folders, None, None);
    assert!(person.does.is_empty(), "not all was asked");
    (place, person.said)
}

/// The new passphrase that these answers lead to, and who was asked.
fn new_passphrase(mut person: Script) -> (Result<(String, String), ApiError>, Script) {
    let got = Dialogue {
        person: &mut person,
        ctx: &plain(56),
    }
    .new_passphrase();
    (got, person)
}

/// A copy with a snapshot for each of these passphrases.
pub(in crate::sync) fn copy_of(passphrases: &[&str]) -> Copy {
    let sealed = |passphrase: &&str| Sealed {
        version: format!("made with {passphrase}"),
        bytes: seal(&SyncKey::cheap(passphrase), b"tasks").unwrap(),
    };
    Copy {
        snapshots: passphrases.iter().map(sealed).collect(),
        folder: None,
    }
}

fn bucket_of_32() -> Connection {
    let id = "0123456789abcdef0123456789abcdef";
    let values = [("account_id", id), ("bucket", "tasqx")];
    Connection::with("r2", &values.map(|(k, v)| (k.into(), v.into())).into())
}

/// A folder that has the names of a copy, and files that are none.
fn plant(root: &Path) {
    std::fs::create_dir_all(root.join("snapshots")).unwrap();
    std::fs::write(root.join("HEAD"), "x").unwrap();
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn one_key_picks_a_cloud_folder_and_its_own_folder_is_shown_first() {
    let folders = [
        cloud("OneDrive (personal)", "/one"),
        cloud("Dropbox", "/box"),
    ];
    let (got, said) = place(&folders, vec![press('2'), ENTER]);
    let own = Path::new("/box").join("tasqx-sync");
    assert!(said.contains(&own.display().to_string()), "{said}");
    assert_eq!(got.unwrap(), Place::Folder(own));

    // Back asks again, and leaving there chooses nothing.
    let (got, said) = place(&folders, vec![press('1'), press('b')]);
    assert!(got.is_err());
    assert_eq!(said.matches("Where should tasqx").count(), 2, "{said}");
}

/// Setup by path could put the copy in the cloud folder itself. A new one beside
/// it would leave this computer out of step with the others, without a word.
#[test]
fn a_copy_right_in_the_cloud_folder_is_pointed_out() {
    let root = scratch("guided-root-copy");
    plant(&root);
    let folders = [CloudFolder {
        name: "Dropbox",
        path: root.clone(),
    }];
    // Its path was shown, so the key that joins it is the last one.
    let (got, said) = place(&folders, vec![press('1'), ENTER]);
    assert_eq!(got.unwrap(), Place::Folder(root.clone()));
    assert!(said.contains("a tasqx copy right in this folder"), "{said}");
    let (got, _) = place(&folders, vec![press('1'), press('n'), ENTER]);
    assert_eq!(got.unwrap(), Place::Folder(root.join("tasqx-sync")));
    let (_, said) = place(&folders, vec![press('1'), press('b')]);
    assert_eq!(said.matches("Where should tasqx").count(), 2, "{said}");
}

/// The files of the copy hold no version, so only their names can have told.
#[test]
fn a_folder_with_a_copy_is_marked_in_the_list_and_one_key_joins_it() {
    let root = scratch("guided-join");
    plant(&root.join("full/tasqx-sync"));
    std::fs::create_dir_all(root.join("empty")).unwrap();
    let folders = ["empty", "full"].map(|name| CloudFolder {
        name: "Dropbox",
        path: root.join(name),
    });
    // The list does not wait for a slow disk, so ask until it did answer.
    let marked = (0..50).map(|_| which_hold_a_copy(&folders));
    assert!(marked.into_iter().any(|m| m == [false, true]));

    let (got, said) = place(&folders, vec![press('2'), ENTER]);
    assert_eq!(got.unwrap(), Place::Folder(root.join("full/tasqx-sync")));
    let (_, question) = said
        .split_once("There is a tasqx copy in this folder:")
        .unwrap();
    assert!(question.contains("Join this copy"), "{said}");
    assert!(question.contains("tasqx-sync"), "{said}");
    let marks = said.matches("has a tasqx copy").count();
    assert!(marks <= 1, "{said}");
    let (_, said) = place(&folders, vec![press('1')]);
    assert!(said.contains("tasqx will keep the shared copy"), "{said}");
}

#[test]
fn a_wrong_passphrase_says_so_and_asks_again() {
    let copy = copy_of(&["the first one's"]);
    let does = ["the wrong one", "", "the first one's"].map(Does::TypeOnce);
    let mut person = Script::new(does);
    let ctx = plain(100);
    let mut dialogue = Dialogue {
        person: &mut person,
        ctx: &ctx,
    };
    assert_eq!(dialogue.passphrase_of(&copy).unwrap(), "the first one's");
    let said = words(&person.said);
    let refusal = "That is not the passphrase of this copy. Nothing was changed.";
    assert_eq!(said.matches(refusal).count(), 2, "{said}");
    assert!(!said.contains("the wrong one"), "{said}");
}

#[test]
fn the_list_shortens_the_home_folder_and_the_question_after_it_does_not() {
    let home = Path::new("/home/me");
    let folder = home.join("Dropbox");
    let mut person = Script::new([press('1')]);
    let mut dialogue = Dialogue {
        person: &mut person,
        ctx: &plain(100),
    };
    let folders = [CloudFolder {
        name: "Dropbox",
        path: folder.clone(),
    }];
    assert!(dialogue.place(&folders, Some(home), None).is_err());
    let short = Path::new("~").join("Dropbox").display().to_string();
    let (list, question) = person.said.split_once("tasqx will keep").unwrap();
    assert!(list.contains(&short), "{list}");
    let whole = folder.join("tasqx-sync").display().to_string();
    assert!(question.contains(&whole), "{question}");
}

#[test]
fn r2_and_a_typed_path_stay_possible_and_no_folder_says_so() {
    let (got, said) = place(&[], vec![press('r')]);
    assert_eq!(got.unwrap(), Place::R2);
    assert!(
        said.contains("No OneDrive, Dropbox or iCloud Drive"),
        "{said}"
    );

    let root = scratch("guided-typed");
    let (got, _) = place(&[], vec![press('p'), Does::TypePath(root.clone()), ENTER]);
    assert_eq!(got.unwrap(), Place::Folder(root.clone()), "empty: as typed");

    std::fs::write(root.join("photo.jpg"), "x").unwrap();
    let (got, _) = place(&[], vec![press('p'), Does::TypePath(root.clone()), ENTER]);
    assert_eq!(got.unwrap(), Place::Folder(root.join("tasqx-sync")));
}

/// The way out of a folder with more than one passphrase (D354).
#[test]
fn a_new_folder_beside_the_copy_in_the_same_cloud_folder_can_be_typed_and_then_joined() {
    let root = scratch("guided-second");
    plant(&root.join("tasqx-sync"));
    let folders = [CloudFolder {
        name: "Dropbox",
        path: root.clone(),
    }];
    let new = root.join("tasqx-new");
    let choose = || vec![press('p'), Does::TypePath(new.clone()), ENTER];
    let (got, said) = place(&folders, choose());
    assert_eq!(got.unwrap(), Place::Folder(new.clone()));
    assert!(said.contains("tasqx will keep the shared copy"), "{said}");
    plant(&new);
    let (got, said) = place(&folders, choose());
    assert_eq!(got.unwrap(), Place::Folder(new.clone()));
    assert!(said.contains("There is a tasqx copy in this"), "{said}");
}

#[test]
fn a_path_that_is_empty_or_not_whole_asks_again() {
    let folders = [cloud("Dropbox", "/box")];
    let (_, said) = place(&folders, vec![press('p'), Does::Type("some/where")]);
    assert!(said.contains("some/where is not a whole path"), "{said}");
    let (_, said) = place(&folders, vec![press('p'), Does::Type("  ")]);
    assert_eq!(said.matches("Where should tasqx").count(), 2, "{said}");
}

/// The terminal keeps what is said, for anyone who scrolls back to it.
#[test]
fn a_new_copy_gets_a_proposal_that_only_its_own_page_shows() {
    let (got, person) = new_passphrase(Script::new([ENTER]));
    let (first, again) = got.unwrap();
    assert_eq!(first, again);
    assert_eq!(first.split(' ').count(), WORDS);
    assert!(words(&person.pages).contains(&first), "{}", person.pages);
    assert!(words(&person.pages).contains("without them nobody can read it"));
    assert_eq!(person.said, "", "said where the terminal keeps it");

    let own = [press('o'), Does::TypeTwice("my own words")];
    let (got, person) = new_passphrase(Script::new(own));
    assert_eq!(got.unwrap().0, "my own words");
    let proposed = person.pages.lines().nth(2).unwrap().trim();
    assert!(!person.said.contains(proposed), "{}", person.said);
}

/// Enter takes a page that is whole, so one that is has every word of it, and
/// one that is not has none of the passphrase.
#[test]
fn a_window_shows_the_whole_page_or_none_of_the_words() {
    let six = "pond amuser reclusive barricade fool zigzagged";
    for size in (1..90).flat_map(|cols| (1..30).map(move |rows| (cols, rows))) {
        let View { text, whole } = proposal(&plain(100), six, size);
        let shown = words(&text);
        let fits = text.trim_end().lines().count() <= size.1.into();
        assert!(fits, "{size:?}: scrolls:\n{text}");
        if whole {
            for part in [six, "Write these six words down", "only now.", "Cancel"] {
                assert!(shown.contains(part), "{size:?}: no {part:?}");
            }
            let wide = text.lines().map(width).max();
            assert!(wide <= Some(size.0.into()), "{size:?}: cut:\n{text}");
        } else {
            assert!(!six.split(' ').any(|w| shown.contains(w)), "{size:?}");
            assert!(size.1 < 5 || size.0 < 30 || shown.contains("Make this window larger"));
        }
    }
    let whole = |size| proposal(&plain(100), six, size).whole;
    assert!(whole((80, 24)) && whole((56, 10)) && whole((30, 24)));
    assert!(!whole((56, 2)) && !whole((25, 2)) && !whole((56, 9)));
}

#[test]
fn a_terminal_that_keeps_every_page_is_shown_no_proposal() {
    let mut person = Script::new([Does::TypeTwice("my own words")]);
    person.has_pages = false;
    let (got, person) = new_passphrase(person);
    assert_eq!(got.unwrap().0, "my own words");
    assert!(person.said.contains("proposes no passphrase"));
}

#[test]
fn only_a_bucket_is_asked_about_and_a_copy_gets_no_proposal() {
    let mut person = Script::new([press('y'), press('n'), Does::TypeTwice("the old one")]);
    let mut dialogue = Dialogue {
        person: &mut person,
        ctx: &plain(56),
    };
    assert!(dialogue.holds_a_copy(&Before::Copy(copy_of(&[]))).unwrap());
    assert!(!dialogue.holds_a_copy(&Before::Nothing).unwrap());
    assert!(dialogue.holds_a_copy(&Before::Unknown).unwrap());
    assert!(!dialogue.holds_a_copy(&Before::Unknown).unwrap());
    let (first, _) = dialogue.passphrase_of_the_copy().unwrap();
    assert_eq!(first, "the old one");
    assert!(person.said.contains("passphrase of the copy that is there"));
}

#[test]
fn every_line_but_a_long_path_fits_in_56_columns() {
    let long = "/home/someone/a/rather/long/place/for/a/cloud/folder/OneDrive";
    let folders = [cloud("OneDrive (business)", long)];
    let mut person = Script::new([]);
    let mut dialogue = Dialogue {
        person: &mut person,
        ctx: &plain(56),
    };
    dialogue.list(&folders, None);
    dialogue.list(&[], None);
    let _ = dialogue.confirmed(Path::new("/x"), None);
    for now in [Connection::to_folder(Path::new("/y")), bucket_of_32()] {
        let _ = dialogue.confirmed(Path::new("/x"), Some(&now));
        let _ = dialogue.confirmed(Path::new("/y"), Some(&now));
        let _ = dialogue.agrees_to(Some(&now), &bucket_of_32());
    }
    dialogue.the_copy_has_changed();
    let _ = dialogue.new_passphrase();
    let _ = dialogue.holds_a_copy(&Before::Unknown);
    dialogue.is_set_up();
    dialogue.has_joined();
    let _ = dialogue.agrees_to_join();
    dialogue.about_the_code(true);
    let _ = dialogue.passphrase_of(&copy_of(&["x"]));
    dialogue.refused(&"a reason of several words ".repeat(5));
    let all = person.said + &person.pages;
    for line in all.lines().filter(|l| !l.contains(long)) {
        assert!(width(line) <= 56, "{line:?}");
        assert_eq!(line.trim_end(), line, "trailing spaces: {line:?}");
    }
}

/// Joining replaced the connection of this store, and no question said so.
#[test]
fn a_question_that_replaces_the_connection_says_which_and_where_the_old_copy_stays() {
    let root = scratch("guided-replaces");
    plant(&root.join("tasqx-sync"));
    let folders = [cloud("Dropbox", &root.display().to_string())];
    let question = |now: &Connection| {
        let mut person = Script::new([press('1')]);
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &plain(100),
        };
        assert!(dialogue.place(&folders, None, Some(now)).is_err());
        words(person.said.split("There is a tasqx copy").last().unwrap())
    };
    let said = question(&Connection::to_folder(Path::new("/old/tasqx-sync")));
    let order = [
        "already syncs with a folder: /old/tasqx-sync",
        "The new folder takes the place of that. The old copy stays where it is",
        "enter Join this copy",
    ];
    let at = order.map(|part| said.find(part).unwrap_or_else(|| panic!("{part}: {said}")));
    assert!(at.is_sorted(), "{said}");

    let said = question(&bucket_of_32());
    assert!(said.contains("an R2 bucket: Bucket tasqx Account ID 0123456789"));

    let said = question(&Connection::to_folder(&root.join("tasqx-sync")));
    assert!(said.contains("with this folder already. This sets it up again."));
    assert!(!said.contains("takes the place"), "{said}");
}

/// A setup by its connector's name and one of R2 have no question of their own.
#[test]
fn a_replacement_without_a_question_of_its_own_is_asked_about() {
    let old = Connection::to_folder(Path::new("/old"));
    let agrees = |now: Option<&Connection>, does: Vec<Does>| {
        let mut person = Script::new(does);
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &plain(100),
        };
        dialogue.agrees_to(now, &bucket_of_32())
    };
    assert!(agrees(Some(&old), vec![]).is_err(), "Esc went on");
    agrees(Some(&old), vec![ENTER]).unwrap();
    agrees(Some(&bucket_of_32()), vec![]).unwrap();
    agrees(None, vec![]).unwrap();
}
