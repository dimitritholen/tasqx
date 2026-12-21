//! The baseline `size_limits.rs` holds the tree to (D333): one row per fn or
//! file that is over a limit, with the size it has now. A row can go down or
//! away, never up.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    File,
    Lines,
    Args,
    Nesting,
}

const WORDS: [(&str, Kind); 4] = [
    ("file", Kind::File),
    ("lines", Kind::Lines),
    ("args", Kind::Args),
    ("nesting", Kind::Nesting),
];

impl Kind {
    fn word(self) -> &'static str {
        WORDS[self as usize].0
    }

    /// The limit on the file at `path`, or on a fn in it.
    pub fn limit(self, path: &str) -> usize {
        match self {
            Kind::File if is_test_file(path) => 600,
            Kind::File => 300,
            Kind::Lines => 40,
            Kind::Args => 5,
            Kind::Nesting => 3,
        }
    }
}

/// A file under `tests/`, a `tests.rs` module, or a `*_tests.rs` file.
fn is_test_file(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    path.split('/').any(|dir| dir == "tests") || file == "tests.rs" || file.ends_with("_tests.rs")
}

/// Path, kind, and the item's name; no name for the file itself. No line
/// number, so code may move within its file.
pub type Key = (String, Kind, String);
pub type Sizes = BTreeMap<Key, usize>;

/// Reads the baseline: path, kind, size and name, a tab between them; `#`
/// starts prose.
pub fn parse(text: &str) -> Result<Sizes, String> {
    let rows = text.lines().filter(|l| !l.starts_with('#'));
    let mut out = Sizes::new();
    for row in rows {
        let (key, size) = parse_row(row).ok_or_else(|| format!("not a baseline row: `{row}`"))?;
        if out.insert(key, size).is_some() {
            return Err(format!("this row is there twice: `{row}`"));
        }
    }
    Ok(out)
}

fn parse_row(row: &str) -> Option<(Key, usize)> {
    let cells: Vec<&str> = row.split('\t').collect();
    let (path, word, size, name) = match cells[..] {
        [path, word, size] => (path, word, size, ""),
        [path, word, size, name] if !name.is_empty() => (path, word, size, name),
        _ => return None,
    };
    let kind = WORDS.iter().find(|(w, _)| *w == word)?.1;
    let key = (path.to_string(), kind, name.to_string());
    (name.is_empty() == (kind == Kind::File)).then_some((key, size.parse().ok()?))
}

/// The baseline text for `sizes`, under the prose of `old`.
pub fn render(old: &str, sizes: &Sizes) -> String {
    let prose = old.lines().take_while(|l| l.starts_with('#'));
    let rows = sizes.iter().map(|((path, kind, name), size)| {
        let row = format!("{path}\t{}\t{size}\t{name}", kind.word());
        row.trim_end().to_string()
    });
    prose
        .map(String::from)
        .chain(rows)
        .map(|l| l + "\n")
        .collect()
}

/// One way the code and its baseline disagree.
pub struct Problem {
    pub text: String,
    /// Whether lowering the baseline settles it.
    pub lower: bool,
}

pub fn compare(baseline: &Sizes, now: &Sizes) -> Vec<Problem> {
    let keys: BTreeSet<&Key> = baseline.keys().chain(now.keys()).collect();
    keys.into_iter()
        .filter_map(|key| problem(key, baseline.get(key).copied(), now.get(key).copied()))
        .collect()
}

fn problem(key: &Key, was: Option<usize>, now: Option<usize>) -> Option<Problem> {
    let (path, kind, name) = key;
    let split = match kind {
        Kind::File => "split the file on responsibility",
        Kind::Args => "split the fn on responsibility, or pass a type that names the group",
        Kind::Lines | Kind::Nesting => "split the fn on responsibility",
    };
    let (lower, what) = match (was, now) {
        (None, Some(now)) => {
            let limit = kind.limit(path);
            (false, format!("{now}, the limit is {limit}: {split}"))
        }
        (Some(was), Some(now)) if now > was => {
            (false, format!("grew from {was} to {now}: {split}"))
        }
        (Some(was), Some(now)) if now < was => {
            (true, format!("went from {was} to {now}: lower the number"))
        }
        (Some(was), None) => (true, format!("{was} is no longer there: remove the row")),
        _ => return None,
    };
    let text = format!("{path} {} {name}: {what}", kind.word()).replace(" :", ":");
    Some(Problem { text, lower })
}
