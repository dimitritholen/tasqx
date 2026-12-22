//! What a doc says first.

use tasqx_core::frontmatter;

use super::body::{doc_lines, join, Ink};
use crate::render;
use crate::tui::task_row;

/// [`lead_of`] a body with the marks each kind of terminal can draw. Both are
/// read from the body: in the text itself a bullet tasqx drew cannot be told
/// from one a person typed (task #262).
pub(super) struct Lead {
    unicode: String,
    ascii: String,
}

impl Lead {
    pub(super) fn of(body: &str) -> Self {
        Lead {
            unicode: lead_of(body, true),
            ascii: lead_of(body, false),
        }
    }

    pub(super) fn on(&self, unicode: bool) -> &str {
        if unicode {
            &self.unicode
        } else {
            &self.ascii
        }
    }

    /// At most `most` lines of `room` cells, none when the doc says nothing.
    pub(super) fn lines(&self, room: usize, most: usize, unicode: bool) -> Vec<String> {
        let lead = self.on(unicode);
        if lead.is_empty() {
            return Vec::new();
        }
        task_row::title_lines(lead, room, most, unicode)
    }
}

/// What a doc says first, for the preview under its title: its frontmatter's
/// description, else its first paragraph. A heading is passed over: more often
/// than not it repeats the title.
fn lead_of(body: &str, unicode: bool) -> String {
    const ENOUGH: usize = 400;
    let (pairs, rest) = frontmatter::split(body);
    let described = pairs.iter().find(|(k, _)| *k == Some("description"));
    if let Some((_, d)) = described.filter(|(_, d)| !d.is_empty()) {
        return render::san(d);
    }
    let mut out = String::new();
    // Enough of the body for the preview, cut on a line: the list redraws on
    // every key and a doc may be long.
    let head = rest.char_indices().nth(4 * ENOUGH).map_or(rest, |(i, _)| {
        let cut = &rest[..i];
        cut.rfind('\n').map_or(cut, |n| &cut[..n])
    });
    for line in doc_lines(head, 1000, unicode) {
        if line.is_empty() && !out.is_empty() {
            break;
        }
        // A rule and a fence's language say nothing either.
        let quiet = line.len() == 1 && line[0].0 == Ink::Quiet;
        if quiet || line.iter().any(|(i, _)| matches!(i, Ink::Heading(_))) {
            continue;
        }
        let text: String = line.into_iter().map(|(_, t)| t).collect();
        if !text.trim().is_empty() {
            join(&mut out, text.trim());
        }
    }
    if out.is_empty() {
        out = render::doc_summary(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The preview is the first paragraph, not the steps after it, and a heading
    /// only where there is nothing else.
    #[test]
    fn a_doc_leads_with_its_first_paragraph() {
        let body = "# Deploy checklist\n\nRun this first.\n\n1. Tag it.\n";
        assert_eq!(lead_of(body, true), "Run this first.");
        assert_eq!(lead_of("# Only a heading\n", true), "Only a heading");
    }
}
