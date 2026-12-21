//! The printed renderers, drawn inside a screen (D124).

use ratatui::style::{Color, Modifier};

/// A line the terminal renderers painted (`render::task_detail`,
/// `render::table_summary`), as the ratatui spans that draw the same cells in
/// the same styles.
///
/// This is how `pick` shows `show`'s card and `list`'s summary without a
/// second renderer for either: the text, the widths, the glyphs and the roles
/// all come from the function the printed command calls, so the screen and the
/// printed command cannot drift. Its rows are the dashboard's (D312). `watch` made the same choice for the same reason (D102).
///
/// It reads exactly the vocabulary [`crate::theme::Style::paint`] writes, and
/// nothing else: `ESC[…m` with `0`, `1`, `2`, `4`, `38;2;r;g;b`, `38;5;n` and
/// `30–37`/`90–97`. Any other escape is dropped whole — a CSI to its final
/// byte, an OSC to its terminator, a charset switch with its designator — and
/// so is any other control character. The text reaching this has already been
/// through `render::san`; a sequence that is not one of the painter's own is
/// not one this should honour, nor draw as stray letters. `every_role_crosses_into_the_screen_as_the_style_it_was_painted`
/// holds the two ends together over every role of every built-in theme at every
/// depth.
pub(crate) fn painted_line(s: &str) -> ratatui::text::Line<'static> {
    use ratatui::style::Style as RtStyle;
    use ratatui::text::{Line, Span};

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut style = RtStyle::default();
    let mut text = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            if !c.is_control() {
                text.push(c);
            }
            continue;
        }
        match chars.next() {
            // CSI: parameter and intermediate bytes, then one final byte in
            // `@`..`~`. Only a final `m` with plain digits is the painter's.
            Some('[') => {}
            // OSC (a window title, a hyperlink): everything up to BEL or ST.
            Some(']') => {
                while let Some(o) = chars.next() {
                    if o == '\x07' || (o == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
                continue;
            }
            // Any other escape: its one following byte, and a charset
            // designation's one more (`ESC ( B`).
            Some('(' | ')' | '*' | '+') => {
                chars.next();
                continue;
            }
            _ => continue,
        }
        let mut params = String::new();
        let mut end = None;
        for p in chars.by_ref() {
            if ('@'..='~').contains(&p) {
                end = Some(p);
                break;
            }
            params.push(p);
        }
        if end != Some('m') || !params.chars().all(|p| p.is_ascii_digit() || p == ';') {
            continue;
        }
        if !text.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut text), style));
        }
        let codes: Vec<u16> = params.split(';').map(|p| p.parse().unwrap_or(0)).collect();
        let mut i = 0;
        while i < codes.len() {
            match codes[i] {
                0 => style = RtStyle::default(),
                1 => style = style.add_modifier(Modifier::BOLD),
                2 => style = style.add_modifier(Modifier::DIM),
                4 => style = style.add_modifier(Modifier::UNDERLINED),
                n @ 30..=37 => style = style.fg(Color::Indexed((n - 30) as u8)),
                n @ 90..=97 => style = style.fg(Color::Indexed((n - 90 + 8) as u8)),
                38 if codes.get(i + 1) == Some(&2) && i + 4 < codes.len() => {
                    let c = |k: usize| codes[k] as u8;
                    style = style.fg(Color::Rgb(c(i + 2), c(i + 3), c(i + 4)));
                    i += 4;
                }
                38 if codes.get(i + 1) == Some(&5) => {
                    style = style.fg(Color::Indexed(codes.get(i + 2).copied().unwrap_or(0) as u8));
                    i += 2;
                }
                39 => style = style.fg(Color::Reset),
                49 => style = style.bg(Color::Reset),
                n @ 40..=47 => style = style.bg(Color::Indexed((n - 40) as u8)),
                n @ 100..=107 => style = style.bg(Color::Indexed((n - 100 + 8) as u8)),
                48 if codes.get(i + 1) == Some(&2) && i + 4 < codes.len() => {
                    let c = |k: usize| codes[k] as u8;
                    style = style.bg(Color::Rgb(c(i + 2), c(i + 3), c(i + 4)));
                    i += 4;
                }
                48 if codes.get(i + 1) == Some(&5) => {
                    style = style.bg(Color::Indexed(codes.get(i + 2).copied().unwrap_or(0) as u8));
                    i += 2;
                }
                _ => {}
            }
            i += 1;
        }
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, style));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests;
