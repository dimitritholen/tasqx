//! A search on a screen's header line, and what counts as typed text.

/// Whether `key` is a Ctrl chord rather than typed text (task #168).
///
/// Windows reports AltGr as Ctrl and Alt held together, so on a layout that
/// needs it for `@`, `\` or `{` a character arrives with CONTROL set. With
/// ALT as well, a character is text; CONTROL without ALT stays a chord. Ask
/// this where text is typed. A list of commands takes any CONTROL as a chord,
/// so Ctrl-Alt-S does not become `s`.
pub(crate) fn ctrl_chord(key: &ratatui::crossterm::event::KeyEvent) -> bool {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    key.modifiers.contains(KeyModifiers::CONTROL)
        && !(key.modifiers.contains(KeyModifiers::ALT) && matches!(key.code, KeyCode::Char(_)))
}

/// A search on a screen's header line, the same on every screen that has one
/// (`pick`, the memory and notes browsers): `filter   / query▏   N of M match`
/// while it is typed, `filter   / query   filter applied · N of M` once it is
/// kept (D320). The words carry the state, so it reads without colour too.
pub(crate) struct SearchLine<'a> {
    /// The question the list answers (`pick`'s filter); empty when the
    /// screen has none.
    pub filter: &'a str,
    pub query: &'a str,
    /// Whether the query is being typed, which is what draws the caret.
    pub searching: bool,
    pub kept: usize,
    pub total: usize,
}

/// The spans of a [`SearchLine`] in `room` cells, fitted the way `list`'s
/// summary is: the count is a number and never gives way (rule 2), the
/// filter drops first when the line is too long, and then the query loses
/// its HEAD, keeping the end the reader is typing at. One function for both
/// screens (D124): they had two, and the memory browser's still cut the count.
/// Measured and cut in the cells the buffer draws, as a title is (D312).
pub(crate) fn search_spans(
    line: &SearchLine,
    room: usize,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use crate::tui::task_row::{cells as width, cut_head};
    use ratatui::text::Span;
    let query = line.query;
    let count = if line.searching {
        format!("{} of {} match", line.kept, line.total)
    } else {
        // The state is said at every width; its shorter form is for a row
        // where the longer one would cut the query.
        let dot = if unicode { "·" } else { "-" };
        let state = |word: &str| format!("{word} {dot} {} of {}", line.kept, line.total);
        let full = state("filter applied");
        if 2 + width(query) + 3 + width(&full) <= room {
            full
        } else {
            state("applied")
        }
    };
    let caret = match (line.searching, unicode) {
        (false, _) => "",
        (true, true) => "▏",
        (true, false) => "_",
    };
    let room = room.saturating_sub(3 + width(&count));
    let query_w = 2 + width(query) + width(caret);
    let mut spans = Vec::new();
    if !line.filter.is_empty() && width(line.filter) + 3 + query_w <= room {
        spans.push(Span::styled(line.filter.to_string(), muted));
        spans.push(Span::raw("   "));
    }
    spans.push(Span::styled(
        "/ ",
        if line.searching { accent } else { muted },
    ));
    let query_room = room.saturating_sub(2 + width(caret));
    let query = cut_head(query, query_room, unicode);
    if line.searching {
        spans.push(Span::styled(query, accent));
        spans.push(Span::styled(caret, accent));
    } else {
        spans.push(Span::raw(query));
    }
    spans.push(Span::raw("   "));
    spans.push(Span::styled(count, muted));
    spans
}
