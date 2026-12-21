//! The documents these guards read.

use std::fs;
use std::path::{Path, PathBuf};

/// The workspace root, two levels above this crate's manifest.
pub(super) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(super) fn readme() -> String {
    fs::read_to_string(root().join("README.md")).expect("../../README.md is readable")
}

/// A wiki page by file name, for the claims D162 moved out of the README.
pub(super) fn wiki(page: &str) -> String {
    fs::read_to_string(root().join("docs/wiki").join(page))
        .unwrap_or_else(|e| panic!("docs/wiki/{page} is readable: {e}"))
}

/// The README writes counts as words ("Fifteen tools"), so the guards that
/// count for themselves need the same spelling. Panics past the table's end
/// rather than guessing: extending it is a one-line edit at the moment a
/// roster actually grows that far.
pub(super) fn word(n: usize) -> &'static str {
    const WORDS: [&str; 44] = [
        "Zero",
        "One",
        "Two",
        "Three",
        "Four",
        "Five",
        "Six",
        "Seven",
        "Eight",
        "Nine",
        "Ten",
        "Eleven",
        "Twelve",
        "Thirteen",
        "Fourteen",
        "Fifteen",
        "Sixteen",
        "Seventeen",
        "Eighteen",
        "Nineteen",
        "Twenty",
        "Twenty-one",
        "Twenty-two",
        "Twenty-three",
        "Twenty-four",
        "Twenty-five",
        "Twenty-six",
        "Twenty-seven",
        "Twenty-eight",
        "Twenty-nine",
        "Thirty",
        "Thirty-one",
        "Thirty-two",
        "Thirty-three",
        "Thirty-four",
        "Thirty-five",
        "Thirty-six",
        "Thirty-seven",
        "Thirty-eight",
        "Thirty-nine",
        "Forty",
        "Forty-one",
        "Forty-two",
        "Forty-three",
    ];
    WORDS
        .get(n)
        .copied()
        .unwrap_or_else(|| panic!("count {n} is past the number-word table; extend it"))
}
