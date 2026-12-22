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

/// What to do when a passphrase opens some snapshots and not all, `None` when
/// it opens all or none. `folder` is where `dir` keeps them. That connector
/// checks the hash of each, so one that stays shut is whole and has another
/// passphrase. Of any other remote's it can also be damaged.
pub(super) fn way_out(folder: &Path, tried: &[Tried]) -> Option<String> {
    let (open, shut): (Vec<&Tried>, Vec<&Tried>) = tried.iter().partition(|t| t.opens);
    if open.is_empty() || shut.is_empty() {
        return None;
    }
    let names = |of: &[&Tried]| -> Vec<String> {
        of.iter()
            .flat_map(|t| pointers(folder, &t.version))
            .collect()
    };
    let (open, shut) = (names(&open), names(&shut));
    let is_head = |name: &String| name == "HEAD";
    // The copies of the other passphrase than HEAD's, as far as is known.
    let leaving = match shut.iter().any(is_head) {
        true => &open,
        false => &shut,
    };
    let what = format!(
        "two computers were set up apart, each with a passphrase of its own, and both copies are \
         there. This passphrase opens {}, and does not open {}",
        list(&open),
        list(&shut)
    );
    let leaving = list(leaving);
    let folder = san(&folder.to_string_lossy());
    Some(format!(
        "{what}. To put this right:\n  \
         1. On the computer that made {leaving}, run `tasqx list`, and see that its tasks are \
         there. If they are not, stop here.\n  \
         2. Move {leaving} out of {folder}, to a folder of your own.\n  \
         3. When your cloud app has finished, run `tasqx sync setup` on that computer, choose \
         this folder, and type the passphrase of the copy that stayed.\n  \
         4. Run `tasqx sync` on every computer."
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

    /// Both computers are told to move the same file, and it is never HEAD.
    #[test]
    fn the_conflict_copy_is_the_one_to_move_whichever_passphrase_is_tried() {
        let root = scratch("two-passphrases");
        std::fs::write(root.join("HEAD"), "aaaa\n").unwrap();
        std::fs::write(root.join("HEAD-LAPTOP"), "bbbb\n").unwrap();
        std::fs::write(root.join("history-LAPTOP"), "bbbb\n").unwrap();
        for (head, opens, shut) in [
            (true, "HEAD", "HEAD-LAPTOP"),
            (false, "HEAD-LAPTOP", "HEAD"),
        ] {
            let both = [tried("aaaa", head), tried("bbbb", !head)];
            let said = way_out(&root, &both).unwrap();
            assert!(said.contains(&format!("opens \"{opens}\"")), "{said}");
            assert!(said.contains(&format!("not open \"{shut}\"")), "{said}");
            let moved = format!("Move \"HEAD-LAPTOP\" out of {}", root.display());
            assert!(said.contains(&moved), "{said}");
            assert!(!said.contains("elete"), "{said}");
            let order = ["tasqx list", "Move", "tasqx sync setup", "`tasqx sync`"];
            let at = order.map(|step| said.find(step).expect(step));
            assert!(at.is_sorted(), "{said}");
        }
    }

    #[test]
    fn one_passphrase_for_all_or_for_none_is_not_this() {
        let root = scratch("two-passphrases-not");
        let said = |a, b| way_out(&root, &[tried("a", a), tried("b", b)]);
        assert_eq!(said(true, true), None);
        assert_eq!(said(false, false), None);
        assert_eq!(way_out(&root, &[]), None);
        // Its file went between the pull and this.
        assert!(said(true, false).unwrap().contains("Move \"b\" out of"));
    }
}
