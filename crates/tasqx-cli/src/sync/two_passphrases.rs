//! A remote whose copies were made with different passphrases: two computers
//! were set up apart, and their cloud folders met later (D354).
//!
//! No passphrase opens both, so every sync stops, on every computer. One copy
//! has to leave the folder. It is always the conflict copy, never HEAD: told
//! to move what it cannot open, each computer would move the other's, and the
//! folder would have none left.

use std::path::Path;

use crate::render::san;

/// A snapshot that was tried, by the remote's version of it.
pub(super) struct Tried {
    pub(super) version: String,
    pub(super) opens: bool,
}

/// The way out, for any number of copies. It leaves the folder as it is: a
/// file in it can name the last copy of a change.
const STEPS: &str = "
  1. Leave that folder as it is, and keep it until you see all your tasks on every computer.
  2. On one computer, run `tasqx sync setup`. Press `p`, type the path of a new folder in your \
     cloud folder, and choose a passphrase. Then run `tasqx sync`.
  3. When your cloud app has finished, do the same on each other computer, with the same new \
     folder and the same passphrase.
  4. Run `tasqx sync` once more on every computer.";

/// What to do when a passphrase opens some snapshots and not all, `None` when
/// it opens all or none. `folder` is where `dir` keeps them. That connector
/// checks the hash of each, so one that stays shut is whole and has another
/// passphrase. Of any other remote's it can also be damaged.
pub(super) fn way_out(folder: &Path, tried: &[Tried]) -> Option<String> {
    let (open, shut): (Vec<&Tried>, Vec<&Tried>) = tried.iter().partition(|t| t.opens);
    if open.is_empty() || shut.is_empty() {
        return None;
    }
    let names = shut.iter().flat_map(|t| pointers(folder, &t.version));
    Some(format!(
        "{} holds the copies of computers that were set up apart, each with a passphrase of its \
         own. This passphrase does not open {}. To bring all tasks together:{STEPS}",
        san(&folder.to_string_lossy()),
        list(&names.collect::<Vec<_>>())
    ))
}

fn list(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("\"{}\"", san(n))).collect();
    quoted.join(" and ")
}

/// The files in `folder` that name the snapshot `version`: HEAD, or a sync
/// client's conflict copies of it. The version itself when there are none.
fn pointers(folder: &Path, version: &str) -> Vec<String> {
    /// A hash and a line break. A longer file is something else, and reading
    /// it could download it.
    const LONGEST: u64 = 128;
    let names_it = |entry: &std::fs::DirEntry| {
        entry.metadata().is_ok_and(|m| m.len() <= LONGEST)
            && std::fs::read_to_string(entry.path()).is_ok_and(|text| text.trim() == version)
    };
    let entries = std::fs::read_dir(folder);
    let mut found: Vec<String> = entries
        .into_iter()
        .flat_map(|entries| entries.flatten())
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry))
        .filter(|(name, entry)| name.starts_with("HEAD") && names_it(entry))
        .map(|(name, _)| name)
        .collect();
    found.sort();
    if found.is_empty() {
        found.push(version.to_string());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::tests::scratch;
    use super::*;

    fn tried(version: &str, opens: bool) -> Tried {
        Tried {
            version: version.into(),
            opens,
        }
    }

    #[test]
    fn it_names_every_file_that_stays_shut_and_touches_none() {
        let root = scratch("two-passphrases");
        for (name, version) in [("HEAD", "aaaa"), ("HEAD-B", "bbbb"), ("HEAD-C", "cccc")] {
            std::fs::write(root.join(name), format!("{version}\n")).unwrap();
        }
        std::fs::write(root.join("history-B"), "bbbb\n").unwrap();
        let said = |opens: &str| {
            let tried = ["aaaa", "bbbb", "cccc"].map(|v| tried(v, v == opens));
            way_out(&root, &tried).unwrap()
        };
        for (opens, shut) in [
            ("aaaa", "does not open \"HEAD-B\" and \"HEAD-C\". "),
            ("bbbb", "does not open \"HEAD\" and \"HEAD-C\". "),
        ] {
            let said = said(opens);
            assert!(said.contains(shut), "{said}");
            assert!(said.contains(&root.display().to_string()), "{said}");
            for never in ["elete", "Move", "that made"] {
                assert!(!said.contains(never), "{never}: {said}");
            }
        }
    }

    /// One text for the command and the page.
    #[test]
    fn the_sync_page_gives_the_same_steps() {
        let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let page = include_str!("../../../../docs/wiki/Syncing-Between-Machines.md");
        assert!(one_line(page).contains(&one_line(STEPS)), "{STEPS}");
    }

    #[test]
    fn one_passphrase_for_all_or_for_none_is_not_this() {
        let root = scratch("two-passphrases-not");
        let said = |a, b| way_out(&root, &[tried("a", a), tried("b", b)]);
        assert_eq!(said(true, true), None);
        assert_eq!(said(false, false), None);
        assert_eq!(way_out(&root, &[]), None);
        // Its file went between the pull and this.
        assert!(said(true, false).unwrap().contains("not open \"b\""));
    }
}
