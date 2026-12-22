//! The key bar: one table drives the footer and the help (D62).

/// The blank cells between two hints, and between the last one and what
/// follows it on the row.
const GUTTER: usize = 3;

/// A screen's bottom row: a cell of margin, the hints `keys` can fit, and —
/// when `position` (first line shown, lines shown, lines in all) says there is
/// more than one screenful — where the reader is, right-aligned. The position
/// is a number, so it is measured FIRST and the hints give way to it; the two
/// screens that scroll a body (`pick`'s card, the memory browser's doc) share
/// this rather than each appending it after the hints had taken the row.
pub(crate) fn key_bar(
    keys: &[Key],
    width: u16,
    position: Option<(usize, usize, usize)>,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::text::Span;
    let pos = match position {
        Some((scroll, rows, total)) if total > rows => {
            let dash = if unicode { "–" } else { "-" };
            let to = (scroll + rows).min(total);
            format!("{}{dash}{to} of {total} ", scroll + 1)
        }
        _ => String::new(),
    };
    let pos_w = crate::render::width(&pos);
    let after = if pos.is_empty() { 0 } else { GUTTER + pos_w };
    let room = (width as usize).saturating_sub(1 + after);
    let mut spans = vec![Span::raw(" ")];
    spans.extend(footer_spans(keys, room as u16, accent, muted, unicode));
    if !pos.is_empty() {
        let used: usize = spans.iter().map(|s| crate::render::width(&s.content)).sum();
        let gap = (width as usize).saturating_sub(used + pos_w);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(pos, muted));
    }
    spans
}

/// One binding, in the ONE table a screen's help and its footer both read.
///
/// They used to be two. The overlay iterated `KEYS`; the footer built from a
/// `hints` literal of its own, under a doc comment asserting the two "cannot
/// drift". They had: `w`, `R`, `g`/`G` and `S-tab` were advertised nowhere but
/// behind `?`, so the burndown window was a control the screen never mentioned
/// and a reader who did not open the help had no way to learn it was there
/// (D62). A second list of strings is a second path to the data, and this is
/// that rule from `CLAUDE.md` applied to the key vocabulary.
#[derive(Clone, Copy)]
pub struct Key {
    /// The binding as a reader types it, e.g. `"j / k"`. Parsed by the tests
    /// that bind this table to `on_key`, so the shape is load-bearing: tokens
    /// split on `/`, and anything that is not a single character or one of the
    /// named non-`Char` keys makes them fail loudly rather than skip it.
    pub keys: &'static str,
    /// The overlay's line — a sentence, because the overlay has the room.
    pub help: &'static str,
    /// How the footer spells this binding, or `None` for one it deliberately
    /// withholds.
    ///
    /// `ctrl-c` is the only `None`, because `q` already answers "how do I
    /// leave" — an omission this table states rather than one the footer
    /// arrives at by drifting.
    pub footer: Option<Hint>,
}

/// A binding as the footer draws it: shorter than the overlay's spelling, and
/// ranked, because a 56-column footer cannot hold eleven of them.
#[derive(Clone, Copy)]
pub struct Hint {
    /// The keys the footer prints, which is not always the overlay's spelling.
    /// `tab / S-tab` prints as `tab` and `q / esc` as `q` — the second half of
    /// each is a variant of the first. `j / k` prints as `j/k` and `g / G` as
    /// `g/G`, because there the second half is the other direction and a
    /// footer naming one of a pair is a footer that has hidden the other.
    pub keys: &'static str,
    /// The word beside the keys. One word: the footer is a reminder, and the
    /// sentence lives in `Key::help`.
    pub word: &'static str,
    /// Which hints survive a narrow footer — low numbers first. `?`, `q` and
    /// `p` are ranked ahead of everything because they are the three a reader
    /// cannot do without, which is the judgement the deleted `Rung::Xs` arm
    /// used to carry as a literal.
    pub rank: u8,
}

/// The footer's spans: as many of `keys` as the width affords, lowest rank
/// first, drawn in table order.
///
/// The width decides, not the rung. A rung match here would be the second list
/// again in a different costume — and it made the wide footer a fixed eight
/// even on a 200-column terminal with room for every one of them. What the rank
/// buys is that the *narrow* end keeps `?`, `q` and `p`: the three a reader
/// cannot do without, chosen by the table rather than by a literal beside it.
///
/// A hint is taken whole or not at all. A footer cut mid-word reads as a broken
/// screen, which is why this measures before it pushes rather than truncating
/// afterwards — the idiom `build_bar` established for the status line.
pub(crate) fn footer_spans(
    keys: &[Key],
    width: u16,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::text::Span;

    // A hint's keys may be arrows; a terminal without Unicode gets words, as
    // every other glyph on these screens degrades.
    let spell = |k: &str| -> String {
        if unicode {
            k.to_string()
        } else {
            k.replace("↑↓", "up/dn")
                .replace('↑', "up")
                .replace('↓', "dn")
        }
    };

    let mut ranked: Vec<(usize, &Hint)> = keys
        .iter()
        .enumerate()
        .filter_map(|(i, k)| k.footer.as_ref().map(|h| (i, h)))
        .collect();
    ranked.sort_by_key(|(_, h)| h.rank);

    // Every hint is charged for the gutter after it, and the last one has
    // none (task #167), so the row lends it one.
    let mut budget = width as usize + GUTTER;
    let mut taken: Vec<(usize, &Hint)> = Vec::new();
    for (i, h) in ranked {
        // The keys, a space, the word, and the gutter that separates this
        // hint from the next one.
        let need = crate::render::width(&spell(h.keys)) + 1 + crate::render::width(h.word) + GUTTER;
        if need > budget {
            continue;
        }
        budget -= need;
        taken.push((i, h));
    }
    taken.sort_by_key(|(i, _)| *i);

    let mut spans = Vec::new();
    for (_, h) in taken {
        if !spans.is_empty() {
            spans.push(Span::styled(" ".repeat(GUTTER), muted));
        }
        spans.push(Span::styled(spell(h.keys), accent));
        spans.push(Span::styled(format!(" {}", h.word), muted));
    }
    spans
}

#[cfg(test)]
mod tests;
