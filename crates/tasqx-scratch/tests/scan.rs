//! No test goes back to the plain temp folder: every test binary takes part in
//! this crate, and a new `temp_dir()` is refused.

use std::path::{Path, PathBuf};

#[path = "../../tasqx-core/tests/support/rust_source.rs"]
mod rust_source;

use rust_source::{blank_literals_and_comments, rust_files};

const BASELINE: &str = include_str!("temp-dir-uses.txt");

const DESKTOP: &str = "apps/tasqx-desktop/src-tauri";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every crate of the repository but this one.
fn crates() -> Vec<PathBuf> {
    let mut crates: Vec<_> = std::fs::read_dir(root().join("crates"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("Cargo.toml").is_file() && !path.ends_with("tasqx-scratch"))
        .collect();
    crates.push(root().join(DESKTOP));
    crates
}

fn code(path: &Path) -> String {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    blank_literals_and_comments(&text)
}

/// How often `code` asks for the temp folder. A helper of its own that is named
/// `temp_dir` takes an argument.
fn uses(code: &str) -> usize {
    code.matches("temp_dir()").count()
}

/// `path count`, for every file that has one, sorted.
fn counted() -> Vec<String> {
    let root = root();
    let mut rows: Vec<String> = crates()
        .iter()
        .flat_map(|path| {
            rust_files(&path.join("src"))
                .into_iter()
                .chain(tests_of(path))
        })
        .filter_map(|file| {
            let count = uses(&code(&file));
            let name = file.strip_prefix(&root).unwrap().to_str().unwrap();
            (count > 0).then(|| format!("{} {count}", name.replace('\\', "/")))
        })
        .collect();
    rows.sort();
    rows
}

fn tests_of(krate: &Path) -> Vec<PathBuf> {
    let tests = krate.join("tests");
    match tests.is_dir() {
        true => rust_files(&tests),
        false => Vec::new(),
    }
}

#[test]
fn no_new_use_of_the_plain_temp_folder() {
    let listed: Vec<&str> = BASELINE.lines().filter(|l| !l.starts_with('#')).collect();
    let counted = counted();
    let new: Vec<_> = counted
        .iter()
        .filter(|row| !listed.contains(&row.as_str()))
        .collect();
    let gone: Vec<_> = listed
        .iter()
        .filter(|row| !counted.iter().any(|c| c == *row))
        .collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "crates/tasqx-scratch/tests/temp-dir-uses.txt lists how often each file calls temp_dir(), \
         and these differ.\nA test gets its folder from tasqx_scratch::dir(\"tag\") instead, which \
         removes it. After removing a call, or for product code, change the list.\n\
         in the code: {new:#?}\nin the list: {gone:#?}"
    );
}

/// The root file of every test binary: each file directly in `tests/`, and the
/// crate root for the unit tests.
#[test]
fn every_test_binary_has_a_temp_folder_of_its_own() {
    let mut without = Vec::new();
    for krate in crates() {
        let unit = rust_files(&krate.join("src"));
        if !unit.iter().any(|file| names_the_crate(file)) {
            without.push(krate.join("src"));
        }
        let tests = krate.join("tests");
        let common = tests.join("common/mod.rs");
        let shared = common.is_file() && names_the_crate(&common);
        without.extend(tests_of(&krate).into_iter().filter(|file| {
            let is_root = file.parent() == Some(tests.as_path());
            let through_common = shared && code(file).contains("mod common;");
            is_root && !through_common && !names_the_crate(file)
        }));
    }
    assert!(
        without.is_empty(),
        "add `use tasqx_scratch as _;` to each of these, or its tests leave their files in the \
         temp folder:\n{without:#?}"
    );
}

fn names_the_crate(file: &Path) -> bool {
    let code = code(file);
    code.contains("use tasqx_scratch as _;") || code.contains("tasqx_scratch::")
}

#[test]
fn the_count_sees_calls_and_nothing_else() {
    let calls = "let a = std::env::temp_dir().join(\"x\"); let b = temp_dir();";
    let others = "// temp_dir()\nlet a = \"temp_dir()\"; let b = temp_dir(\"tag\");";
    assert_eq!(uses(&blank_literals_and_comments(calls)), 2);
    assert_eq!(uses(&blank_literals_and_comments(others)), 0);
}
