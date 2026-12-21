//! The guide's pages: one tree, which the sidebar, the previous and next links
//! and the document all read.

use std::sync::LazyLock;

use super::finish::finish;
use super::{api_ref, cli_ref, markdown, mcp_ref, obj_ref};

#[cfg(test)]
mod tests;

/// A heading in the sidebar.
pub(super) struct Group {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
}

/// The sidebar, top to bottom: learn it, use it, look it up.
pub(super) const GROUPS: [Group; 5] = [
    Group {
        id: "start",
        title: "Start",
    },
    Group {
        id: "tasks",
        title: "Everyday tasks",
    },
    Group {
        id: "agents",
        title: "Working with agents",
    },
    Group {
        id: "data",
        title: "Settings and data",
    },
    Group {
        id: "reference",
        title: "Reference",
    },
];

/// One page of the guide.
///
/// `id` is the hash route, `docs.html#filters`, and is **frozen**: every link
/// anyone has shared is one of these. Moving a page to another group changes
/// nothing a link depends on.
pub(super) struct Page {
    pub(super) id: String,
    /// The [`GROUPS`] entry it is under.
    pub(super) group: &'static str,
    /// The sidebar entry, as markup.
    pub(super) label: String,
    /// The page's heading, as text.
    pub(super) title: String,
    /// The page's text, as markup, without the heading.
    pub(super) body: String,
    /// The pages under it: one per command, tool, method or object.
    pub(super) children: Vec<Branch>,
}

/// Some of a page's children, under one heading of that page.
pub(super) struct Branch {
    /// The id and the text of the heading, when the children are grouped.
    pub(super) heading: Option<(String, &'static str)>,
    pub(super) pages: Vec<Leaf>,
}

/// A page under another page: one command, tool, method or object.
pub(super) struct Leaf {
    pub(super) id: String,
    /// The sidebar entry, as text.
    pub(super) label: String,
    pub(super) title: String,
    pub(super) body: String,
}

/// Every page in reading order: [`GROUPS`] order, then the order of
/// [`markdown::SOURCES`].
pub(super) static PAGES: LazyLock<Vec<Page>> = LazyLock::new(|| {
    let mut out: Vec<Page> = markdown::pages();
    let rank = |p: &Page| GROUPS.iter().position(|g| g.id == p.group);
    out.sort_by_key(rank);
    for page in &mut out {
        page.body = finish(&page.body);
        page.children = children(&page.id);
        for leaf in page.children.iter_mut().flat_map(|b| &mut b.pages) {
            leaf.body = finish(&leaf.body);
        }
    }
    out
});

/// The title of the [`GROUPS`] entry `id`.
pub(super) fn group_title(id: &str) -> &'static str {
    let group = GROUPS.iter().find(|g| g.id == id);
    group.expect("a page is in a group of the sidebar").title
}

fn children(id: &str) -> Vec<Branch> {
    match id {
        "commands" => cli_ref::branches(),
        "mcp" => mcp_ref::branches(),
        "api" => api_ref::branches(),
        "objects" => obj_ref::branches(),
        _ => Vec::new(),
    }
}

/// Every page as `(id, title)`, children after their parent: the line the
/// previous and next links walk.
pub(super) fn reading_order() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for page in PAGES.iter() {
        out.push((page.id.as_str(), page.title.as_str()));
        for leaf in page.children.iter().flat_map(|b| &b.pages) {
            out.push((leaf.id.as_str(), leaf.title.as_str()));
        }
    }
    out
}
