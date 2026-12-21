//! A title over as many lines as it is given.

use unicode_segmentation::UnicodeSegmentation;

use super::text::{cut, grapheme_cells};

/// The title cut into at most `max` lines of `w` cells: words where they fit,
/// a word wider than the line broken on a grapheme boundary (a title in a
/// script without spaces is one "word"), and the last line ellipsized when
/// text is left over.
///
/// A word is a run of grapheme clusters between clusters that are nothing but
/// white space. Split on clusters, not on characters, because a space can
/// carry a combining mark (U+0020 U+0301 is one cluster, drawn in one cell):
/// `split_whitespace` cut the mark off, and alone at the start of a line it is
/// a zero-width cluster the buffer drops.
pub(crate) fn title_lines(title: &str, w: usize, max: usize, unicode: bool) -> Vec<String> {
    wrap(title, w, max, unicode).0
}

/// [`title_lines`], and how many grapheme clusters the walk read: the bound
/// a test holds it to.
///
/// One walk over the clusters, which stops at the last line it may show. A
/// word is looked ahead at no further than a line can hold, so finding out
/// that it is too wide costs a line, not the word: a 200,000-character title
/// costs what its first few lines cost.
pub(super) fn wrap(title: &str, w: usize, max: usize, unicode: bool) -> (Vec<String>, usize) {
    let w = w.max(1);
    let max = max.max(1);
    let blank = |g: &str| g.chars().all(char::is_whitespace);
    let mut read = 0;
    let mut clusters = title.grapheme_indices(true);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    let mut more = false;
    'walk: loop {
        // The next word's first cluster, past any white space.
        let (start, first) = loop {
            let Some((i, g)) = clusters.next() else {
                break 'walk;
            };
            read += 1;
            if !blank(g) {
                break (i, g);
            }
        };
        // Its end, if it fits in a line; `None` once it is known not to.
        let mut ahead = clusters.clone();
        let mut word_w = grapheme_cells(first);
        let mut end = None;
        while word_w <= w {
            match ahead.next() {
                None => {
                    end = Some(title.len());
                    break;
                }
                Some((i, g)) => {
                    read += 1;
                    if blank(g) {
                        end = Some(i);
                        break;
                    }
                    word_w += grapheme_cells(g);
                }
            }
        }
        if let Some(end) = end {
            let word = &title[start..end];
            clusters = ahead;
            if !line.is_empty() && used + 1 + word_w <= w {
                line.push(' ');
                line.push_str(word);
                used += 1 + word_w;
                continue;
            }
            if !line.is_empty() {
                if lines.len() + 1 == max {
                    more = true;
                    break;
                }
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(word);
            used = word_w;
            continue;
        }
        // A word wider than the line is broken on grapheme boundaries, and
        // what is left of it goes on filling the next line, words and all.
        if !line.is_empty() {
            if lines.len() + 1 == max {
                more = true;
                break;
            }
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        let mut g = first;
        loop {
            let gw = grapheme_cells(g);
            if used > 0 && used + gw > w {
                if lines.len() + 1 == max {
                    more = true;
                    break 'walk;
                }
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(g);
            used += gw;
            match clusters.next() {
                None => break 'walk,
                Some((_, next)) => {
                    read += 1;
                    if blank(next) {
                        break;
                    }
                    g = next;
                }
            }
        }
    }
    if more {
        // The last line carries the ellipsis, after a space when it fits.
        let mark = if unicode { "…" } else { "..." };
        line = cut(&format!("{line} {mark}"), w, unicode);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    (lines, read)
}
