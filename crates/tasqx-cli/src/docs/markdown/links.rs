//! Where a link in a markdown file leads inside the guide.

use super::sources::{Source, NOT_A_PAGE, SOURCES};

/// Files of the repository a page may link to and that are no page: the link
/// opens them on GitHub.
const ON_GITHUB: &[&str] = &[
    ".claude/skills/tasqx-workflow/SKILL.md",
    ".claude/skills/retro/SKILL.md",
];

const REPOSITORY: &str = "https://github.com/dimitritholen/tasqx/blob/main/";

/// The `href` for `dest`, as `from` writes it.
///
/// # Panics
/// When `dest` names neither a page nor a file in [`ON_GITHUB`]: a link that is
/// written out unresolved is a dead one only a reader finds.
pub(super) fn resolve(from: &Source, dest: &str) -> String {
    if dest.starts_with("https://") {
        return dest.to_string();
    }
    let (path, anchor) = match dest.split_once('#') {
        Some((path, anchor)) => (path, Some(anchor)),
        None => (dest, None),
    };
    if path.is_empty() {
        return own_anchor(from, anchor.unwrap_or_default());
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some(page) = SOURCES.iter().find(|s| s.name() == name) {
        return match anchor {
            Some(anchor) => format!("#{}{anchor}", page.heading_prefix()),
            None => format!("#{}", page.id),
        };
    }
    if name == "README.md" {
        return "#overview".to_string();
    }
    let path = path.trim_start_matches("../");
    if ON_GITHUB.contains(&path) {
        return format!("{REPOSITORY}{path}");
    }
    let file = from.file;
    if let Some((_, why)) = NOT_A_PAGE.iter().find(|(f, _)| f.ends_with(name)) {
        panic!("{file}: the link `{dest}` is to a file that is deliberately not a page: {why}");
    }
    panic!(
        "{file}: the link `{dest}` names neither a page of the guide nor a file in ON_GITHUB. \
         Add the page to SOURCES, or the file to ON_GITHUB."
    )
}

/// A `#…` link. In `docs/site` it is an id of the document, such as
/// `#cli-dashboard`; in the other folders it is a heading of the same file.
fn own_anchor(from: &Source, anchor: &str) -> String {
    if from.file.starts_with("site/") {
        format!("#{anchor}")
    } else {
        format!("#{}{anchor}", from.heading_prefix())
    }
}
