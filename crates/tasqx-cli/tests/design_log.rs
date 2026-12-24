//! Guards for the files every branch appends to: `DESIGN.md` §12 and
//! `CHANGELOG.md` (D315).
//!
//! Nearly every pull request adds one §12 entry at the end of the file, and
//! most add a changelog bullet at the end of an `Unreleased` subsection. Two
//! branches doing that touch the same spot, which git reads as a conflict
//! although nothing conflicts: both entries belong. `.gitattributes` gives
//! both files git's built-in `union` driver, which keeps both sides' lines.
//!
//! `union` never fails, and that is its risk. When two branches really do
//! change the same line, it keeps both versions with no marker at all. And a
//! conflict resolved by hand can still leave its markers behind, which has
//! happened twice. So the guards here look at the result, not at the merge:
//! no conflict marker at the start of a line in a tracked doc, and no
//! duplicate or out-of-order D-number in §12, which is what two edits of one
//! entry's heading become under `union`.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The workspace root, two levels above this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{} is readable: {e}", path.display()))
}

// --- conflict markers -------------------------------------------------------

/// The lines of `text` that git writes for a conflict: `<<<<<<<`, `|||||||`
/// (the merge base under `diff3`) and `>>>>>>>` opening a line, and a line
/// that is `=======` and nothing else. A setext heading underline of any
/// other length is not a marker; one of exactly seven would be flagged, and
/// is worth respelling. Returned as 1-based line
/// numbers with the line.
fn conflict_markers(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| {
            l.starts_with("<<<<<<<")
                || l.starts_with("|||||||")
                || l.starts_with(">>>>>>>")
                || *l == "======="
        })
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect()
}

/// Every Markdown file at the root and under `docs/`, the tracked docs.
fn doc_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.expect("a directory entry is readable").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|x| x == "md") {
                out.push(path);
            }
        }
    }
    let mut files: Vec<PathBuf> = fs::read_dir(root())
        .expect("the workspace root is readable")
        .map(|e| e.expect("a directory entry is readable").path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "md"))
        .collect();
    walk(&root().join("docs"), &mut files);
    files.sort();
    files
}

#[test]
fn no_tracked_doc_carries_a_conflict_marker() {
    let files = doc_files();
    for must in ["DESIGN.md", "CHANGELOG.md", "README.md"] {
        assert!(
            files
                .iter()
                .any(|f| f.file_name().is_some_and(|n| n == must)),
            "the scan must cover {must}: {files:?}"
        );
    }
    assert!(
        files
            .iter()
            .filter(|f| f.starts_with(root().join("docs")))
            .count()
            >= 20,
        "the scan must cover docs/: {files:?}"
    );
    let faults: Vec<String> = files
        .iter()
        .flat_map(|f| {
            conflict_markers(&read(f))
                .into_iter()
                .map(move |(n, l)| format!("{}:{n}: {l}", f.display()))
        })
        .collect();
    assert!(
        faults.is_empty(),
        "a conflict marker was committed; resolve the merge by hand:\n{}",
        faults.join("\n")
    );
}

#[test]
fn the_marker_scan_sees_every_marker_git_writes_and_nothing_else() {
    let planted = "intro\n<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\n>>>>>>> branch\n";
    let lines: Vec<usize> = conflict_markers(planted)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(lines, [2, 4, 6, 8]);
    let clean = "Title\n========\n\n> >>>>>>> quoted\n  <<<<<<< indented\n=======x\n";
    assert_eq!(conflict_markers(clean), []);
    assert_eq!(
        conflict_markers("a\r\n=======\r\nb\r\n").len(),
        1,
        "a CRLF checkout"
    );
}

// --- §12 D-numbers ----------------------------------------------------------

/// The D-number of each `### D<n>` heading in §12, in file order.
fn section_12_d_numbers(design: &str) -> Vec<u32> {
    design
        .lines()
        .skip_while(|l| !l.starts_with("## 12."))
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| l.strip_prefix("### D"))
        .map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits
                .parse()
                .unwrap_or_else(|_| panic!("a §12 heading names no D-number: ### D{rest}"))
        })
        .collect()
}

/// The last D-number §12 keeps in strict ascending order (D315).
///
/// D-numbers are reserved when a task is handed out and land in merge order,
/// and `main` does not require a branch to be up to date. A strict order would
/// let two green PRs, D311 and D315, land as D315 then D311 and turn `main`
/// red with no PR check failing. So the order holds through D280, the tail
/// after it stays in landing order, and nothing at or below D280 may be filed
/// in that tail.
const ORDERED_THROUGH: u32 = 280;

/// What is wrong with the §12 numbering: each D-number used twice, each entry
/// through [`ORDERED_THROUGH`] whose number is below the one before it, and
/// each entry at or below it that comes after the entry for it.
fn d_number_faults(numbers: &[u32]) -> Vec<String> {
    let mut faults = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for n in numbers {
        if !seen.insert(n) {
            faults.push(format!("D{n} is used twice"));
        }
    }
    let fence = numbers
        .iter()
        .position(|&n| n == ORDERED_THROUGH)
        .map_or(numbers.len(), |i| i + 1);
    let (ordered, tail) = numbers.split_at(fence);
    for pair in ordered.windows(2) {
        if pair[1] < pair[0] {
            faults.push(format!("D{} comes after D{}", pair[1], pair[0]));
        }
    }
    for n in tail.iter().filter(|&&n| n <= ORDERED_THROUGH) {
        faults.push(format!(
            "D{n} comes after D{ORDERED_THROUGH}; file it in order"
        ));
    }
    faults
}

#[test]
fn section_12_d_numbers_are_unique_and_ascending() {
    let numbers = section_12_d_numbers(&read(&root().join("DESIGN.md")));
    assert!(
        numbers.len() >= 290,
        "§12 must yield its entries; found {}",
        numbers.len()
    );
    assert_eq!(numbers.first(), Some(&1), "§12 opens with D1");
    let faults = d_number_faults(&numbers);
    assert!(
        faults.is_empty(),
        "DESIGN.md §12 numbering is broken (a union merge of two edits to one \
         entry's heading, or an entry filed in the wrong place):\n{}",
        faults.join("\n")
    );
}

#[test]
fn the_d_number_check_sees_a_duplicate_and_a_step_back() {
    let planted = "## 11. Roadmap\n### D9 — not in §12\n## 12. Resolved decisions\n\
                   ### D1 — a\n### D2 — b\n### D2 — b, edited\n### D4 — c\n### D3 — d\n\
                   ## 13. After\n### D1 — not in §12\n";
    let numbers = section_12_d_numbers(planted);
    assert_eq!(numbers, [1, 2, 2, 4, 3]);
    assert_eq!(
        d_number_faults(&numbers),
        ["D2 is used twice", "D3 comes after D4"]
    );
    let n = ORDERED_THROUGH;
    assert_eq!(
        d_number_faults(&[n - 2, n - 1, n, n + 5, n + 2, n + 9]),
        Vec::<String>::new(),
        "the tail after the fence keeps landing order"
    );
    assert_eq!(
        d_number_faults(&[n - 2, n, n + 5, n - 1, n + 5]),
        [
            format!("D{} is used twice", n + 5),
            format!("D{} comes after D{n}; file it in order", n - 1),
        ]
    );
}

// --- the changelog ----------------------------------------------------------

/// What an `Unreleased` section says twice: a `###` heading, or the bold title
/// a bullet opens with, which is what `union` makes of two edits to one entry.
fn unreleased_repeats(changelog: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    changelog
        .lines()
        .skip_while(|l| l.trim_end() != "## Unreleased")
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| match l.strip_prefix("- **") {
            Some(title) => title.split("**").next(),
            None => l.strip_prefix("### "),
        })
        .filter(|name| !seen.insert(*name))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_unreleased_changelog_says_nothing_twice() {
    let repeats = unreleased_repeats(&read(&root().join("CHANGELOG.md")));
    assert!(
        repeats.is_empty(),
        "CHANGELOG.md, Unreleased: these headings or entries are there twice, \
         so merge them into one:\n{}",
        repeats.join("\n")
    );
}

#[test]
fn the_changelog_check_sees_a_second_heading_and_a_second_entry() {
    let planted = "# Changelog\n## Unreleased\n### Changed\n- **One** (D1). A\n\
                   ### Fixed\n- **Two**\n- **Two** (D2). B\n### Changed\n- three\n\
                   ## 0.1.0\n### Changed\n- **One**\n";
    assert_eq!(unreleased_repeats(planted), ["Two", "Changed"]);
}

// --- the union driver -------------------------------------------------------

/// Runs git in `dir` with no global or system config, so a developer's hooks,
/// signing or `autocrlf` cannot change what the test sees.
fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    let home = dir.join(".no-home");
    fs::create_dir_all(&home).expect("a scratch home can be made");
    Command::new("git")
        .current_dir(dir.join("repo"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("HOME", &home)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git is installed; this guard needs it")
}

fn git_ok(dir: &Path, args: &[&str]) {
    let out = git(dir, args);
    assert!(
        out.status.success(),
        "git {} failed:\n{}{}",
        args.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Appends `tail` to `file` in the scratch repo and commits it.
fn append_and_commit(dir: &Path, file: &str, tail: &str, message: &str) {
    let path = dir.join("repo").join(file);
    let mut text = read(&path);
    text.push_str(tail);
    fs::write(&path, text).expect("the scratch file is writable");
    git_ok(dir, &["commit", "-qam", message]);
}

/// A scratch repo whose `main` carries this checkout's `.gitattributes`, a
/// `DESIGN.md` ending in §12 and a `CHANGELOG.md` with an open `Unreleased`
/// subsection, and two branches, `a` and `b`, that each append an entry to
/// both.
fn two_appending_branches() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a scratch dir can be made");
    let repo = dir.path().join("repo");
    fs::create_dir(&repo).expect("the scratch repo dir can be made");
    git_ok(dir.path(), &["init", "-q", "-b", "main"]);
    fs::copy(root().join(".gitattributes"), repo.join(".gitattributes"))
        .expect("the workspace .gitattributes is readable");
    fs::write(
        repo.join("DESIGN.md"),
        "# Design\n\n## 12. Resolved decisions\n\n### D1 — first\nBecause.\n",
    )
    .expect("writable");
    fs::write(
        repo.join("CHANGELOG.md"),
        "# Changelog\n\n## Unreleased\n\n### Added\n\n- **One** (D1).\n\n## 0.1.0\n\n- Start.\n",
    )
    .expect("writable");
    git_ok(dir.path(), &["add", "."]);
    git_ok(dir.path(), &["commit", "-qm", "base"]);
    for (branch, d) in [("a", 2), ("b", 3)] {
        git_ok(dir.path(), &["checkout", "-qb", branch, "main"]);
        append_and_commit(
            dir.path(),
            "DESIGN.md",
            &format!("\n### D{d} — from {branch}\nBecause {branch}.\n"),
            &format!("design {branch}"),
        );
        let path = repo.join("CHANGELOG.md");
        let text = read(&path).replacen(
            "- **One** (D1).\n",
            &format!("- **One** (D1).\n- **From {branch}** (D{d}).\n"),
            1,
        );
        fs::write(&path, text).expect("writable");
        git_ok(
            dir.path(),
            &["commit", "-qam", &format!("changelog {branch}")],
        );
    }
    dir
}

fn assert_both_entries_kept(dir: &Path) {
    let repo = dir.join("repo");
    let design = read(&repo.join("DESIGN.md"));
    assert_eq!(section_12_d_numbers(&design), [1, 2, 3], "{design}");
    assert_eq!(conflict_markers(&design), []);
    let changelog = read(&repo.join("CHANGELOG.md"));
    assert!(
        changelog.contains("- **One** (D1).\n- **From a** (D2).\n- **From b** (D3).\n\n## 0.1.0"),
        "{changelog}"
    );
    assert_eq!(conflict_markers(&changelog), []);
}

/// `.gitattributes` gives `DESIGN.md` and `CHANGELOG.md` the `union` driver,
/// so two branches that each append an entry merge without a conflict.
#[test]
fn two_appended_entries_merge_without_a_conflict() {
    let dir = two_appending_branches();
    git_ok(dir.path(), &["checkout", "-q", "a"]);
    git_ok(dir.path(), &["merge", "-q", "--no-edit", "b"]);
    assert_both_entries_kept(dir.path());
}

/// The same two branches, `b` rebased onto `a`: the path a PR behind `main`
/// takes when it is rebased locally, as `CLAUDE.md` asks.
#[test]
fn two_appended_entries_rebase_without_a_conflict() {
    let dir = two_appending_branches();
    git_ok(dir.path(), &["checkout", "-q", "b"]);
    git_ok(dir.path(), &["rebase", "-q", "a"]);
    assert_both_entries_kept(dir.path());
}
