//! The pages of prose: the markdown under `docs/site`, `docs/wiki` and
//! `docs/guides`, compiled in and rendered as pages of the guide.
//!
//! One source, two readers: GitHub shows the files, and `tasqx docs` renders
//! them when it writes the guide, so there is no second copy to drift.
//!
//! **The events are rewritten, not the HTML.** `pulldown-cmark` parses; a fence
//! then becomes the site's terminal block, a table its grid, and a heading gets
//! its id, before anything is printed. Text goes through the renderer's own
//! escaping, and raw HTML in a file is shown as text.
//!
//! **Every link is resolved or the build stops.** A file links to `Memory.md`,
//! which means nothing inside one HTML document. [`links::resolve`] turns it
//! into the page's hash route, and panics on a link that names nothing.
//!
//! A comment can ask for what markdown cannot say:
//!
//! * `<!-- generated: NAME -->` is a block built from the code it documents
//!   ([`super::generated::generated`]).
//! * `<!-- fixture: NAME -->` above a fence shows the captured screen in place
//!   of the typed output.
//! * `<!-- open: NAME -->` and `<!-- close -->` put a box of the stylesheet
//!   around a part of the page.

mod boxes;
mod code;
mod links;
mod picture;
mod render;
mod sources;
#[cfg(test)]
mod tests;

use super::pages::Page;
use crate::html::esc;

pub(crate) use sources::wiki_source;
use sources::SOURCES;

/// Every page of prose, rendered.
pub(super) fn pages() -> Vec<Page> {
    SOURCES
        .iter()
        .map(|source| {
            let (title, body) = render::render(source);
            Page {
                id: source.id.to_string(),
                group: source.group,
                label: esc(if source.label.is_empty() {
                    &title
                } else {
                    source.label
                }),
                title,
                body,
                children: Vec::new(),
            }
        })
        .collect()
}
