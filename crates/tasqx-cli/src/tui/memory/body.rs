//! A doc body, as lines.

use std::collections::HashMap;

use tasqx_core::frontmatter;
use unicode_segmentation::UnicodeSegmentation;

use crate::render;
use crate::tui::browser::{expand_tabs, wrap_body};
use crate::tui::task_row::{self, cells};

/// What a run of body text is, so `render` can give it a role.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Text,
    /// A heading and its level, 1 to 6.
    Heading(u8),
    /// A list marker, or a frontmatter key.
    Label,
    /// Words about the doc rather than in it, and a quote's bar.
    Quiet,
    Code,
    Strong,
    Emph,
}

pub type DocLine = Vec<(Ink, String)>;

/// A block being read: its lines joined, the marker its first line opens
/// with, and the cells its other lines hang under.
struct Block {
    lead: (Ink, String),
    hang: String,
    text: String,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Para,
    Item,
    Quote,
}

/// A body laid out in lines of at most `width` cells: markdown read lightly,
/// never printed as its own syntax, and never cut.
///
/// Frontmatter becomes `key  value` lines, which is how imported agent
/// memories read instead of opening on `---` and `name:`. Heading levels look
/// different from each other, a step keeps its number, an item its nesting
/// and its checkbox, and wrapped lines hang under the text they belong to
/// (D322). Fenced and indented code and tables keep their lines, `code`,
/// `**strong**` and `*emphasis*` lose their markers and keep their emphasis.
/// Anything else is shown as it stands. It is deliberately not a markdown
/// parser: a memory doc is notes, and the goal is that its syntax stops being
/// noise, not that every construct renders. What it must hold to is that no
/// word is lost or run off the edge, and that it reads the body once however
/// long it is.
pub fn doc_lines(body: &str, width: usize, unicode: bool) -> Vec<DocLine> {
    let width = width.max(20);
    // Nesting and keys are indentation, and at 40 columns they may not eat
    // the line.
    let deepest = width / 3;
    let mut out: Vec<DocLine> = Vec::new();

    // The block-finding and `key: value` splitting is `frontmatter::split`'s
    // job (task #12/D135), shared with `render::doc_summary` and
    // `memory import`'s own cut so there is one parser, not several reading
    // the same fence by hand. `docs.body` is never rewritten (D135's second
    // cut), so every doc that ever opened with a fence still does here.
    let (pairs, rest) = frontmatter::split(body);
    if !pairs.is_empty() {
        let keys = pairs.iter().filter_map(|(k, _)| k.map(cells));
        let key_w = keys.max().unwrap_or(0).min(deepest);
        let indent = " ".repeat(key_w + 2);
        for (k, v) in &pairs {
            // A key: `key  value`, labelled and aligned. A colonless line —
            // a YAML list item, a folded block scalar's continuation — has
            // no key to label, so it reads as plain text at the same indent
            // rather than being dropped (the bug a review finding caught in
            // `flatten`'s own first cut).
            let mut lead = (Ink::Text, indent.clone());
            match k {
                Some(k) if cells(k) <= key_w => {
                    lead = (Ink::Label, task_row::fill(k, key_w + 2, unicode));
                }
                // Too long for the column: on lines of its own.
                Some(k) => {
                    let key = words_of(&[(Ink::Label, *k)]);
                    wrap(&mut out, &key, width, (Ink::Label, String::new()), "");
                }
                None => {}
            }
            wrap(
                &mut out,
                &words_of(&[(Ink::Text, *v)]),
                width,
                lead,
                &indent,
            );
        }
        out.push(Vec::new());
    }

    // Consecutive lines are one block, as in markdown: a note wrapped at 80
    // columns in its source is still one paragraph, and a bullet's second
    // source line continues the bullet. Rendered line by line, the second
    // line of every bullet sat flush against the margin.
    let flush = |out: &mut Vec<DocLine>, block: &mut Option<Block>| {
        if let Some(b) = block.take() {
            if !b.text.is_empty() || b.kind != Kind::Para {
                wrap(out, &words_of(&inline(&b.text)), width, b.lead, &b.hang);
            }
        }
    };
    let title = |out: &mut Vec<DocLine>, level: u8, text: &str| {
        let ink = Ink::Heading(level);
        let mut spans = inline(text);
        for (i, _) in &mut spans {
            if *i != Ink::Code {
                *i = ink;
            }
        }
        wrap(out, &words_of(&spans), width, (ink, String::new()), "");
    };
    // Lines that keep their own breaks and spaces: code and table rows.
    let literal = |out: &mut Vec<DocLine>, ink: Ink, line: &str| {
        let lines = wrap_body(line, width);
        out.extend(lines.into_iter().map(|l| vec![(ink, l)]));
    };
    let mut block: Option<Block> = None;
    // The mark and length of the fence that is open, and the list items that
    // are: the column each one's text starts at in the source, and the column
    // it is drawn at.
    let mut fence: Option<(char, usize)> = None;
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut blank = true;
    for raw in rest.lines() {
        let raw = expand_tabs(raw);
        let trimmed = raw.trim();
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        if let Some((mark, n)) = fence {
            let run = fence_of(trimmed).filter(|(_, len, info)| *len >= n && info.is_empty());
            if run.is_some_and(|(m, ..)| m == mark) {
                fence = None;
            } else if trimmed.is_empty() {
                out.push(Vec::new());
            } else {
                literal(&mut out, Ink::Code, raw.trim_end());
            }
            blank = false;
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut out, &mut block);
            if !blank {
                out.push(Vec::new());
                blank = true;
            }
            continue;
        }
        blank = false;
        let marker = list_marker(trimmed, unicode);
        // Four cells past the text it stands under is code, whatever it says.
        // Under a paragraph that is still going on it is more of that, and an
        // item may be nested that deep.
        let under = items.iter().rev().find(|(col, _)| *col <= indent);
        let going_on = match &block {
            Some(b) => marker.is_some() || b.kind != Kind::Item,
            None => false,
        };
        if indent >= under.map_or(0, |(col, _)| *col) + 4 && !going_on {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Code, raw.trim_end());
            continue;
        }
        if let Some((mark, n, info)) = fence_of(trimmed) {
            flush(&mut out, &mut block);
            fence = Some((mark, n));
            if !info.is_empty() {
                literal(&mut out, Ink::Quiet, info);
            }
            continue;
        }
        let only = |c: char| trimmed.chars().all(|t| t == c);
        if let Some(b) = &block {
            // A paragraph underlined is a heading.
            let level = match (only('='), only('-') && trimmed.len() > 1) {
                (true, _) => 1,
                (_, true) => 2,
                _ => 0,
            };
            if level > 0 && b.kind == Kind::Para && !b.text.is_empty() {
                title(&mut out, level, &b.text);
                block = None;
                items.clear();
                continue;
            }
        }
        if trimmed.len() > 2 && (only('-') || only('*') || only('_')) {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Quiet, trimmed);
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush(&mut out, &mut block);
            items.clear();
            title(&mut out, level, text);
            continue;
        }
        if trimmed.starts_with('|') {
            flush(&mut out, &mut block);
            literal(&mut out, Ink::Text, raw.trim_end());
            continue;
        }
        if let Some((marker, text)) = marker {
            flush(&mut out, &mut block);
            let lead = format!("{}{marker}", " ".repeat(indent.min(deepest)));
            let hang = cells(&lead);
            items.retain(|&(col, _)| col <= indent);
            items.push((indent + trimmed.len() - text.len(), hang));
            block = Some(Block {
                lead: (Ink::Label, lead),
                hang: " ".repeat(hang),
                text: text.to_string(),
                kind: Kind::Item,
            });
        } else if let Some(text) = trimmed.strip_prefix('>') {
            let text = text.trim_start();
            // A quoted line that is more than prose stays a line.
            let own = text.is_empty()
                || list_marker(text, unicode).is_some()
                || heading(text).is_some()
                || fence_of(text).is_some();
            match &mut block {
                Some(b) if b.kind == Kind::Quote && !own => join(&mut b.text, text),
                _ => {
                    flush(&mut out, &mut block);
                    let bar = if unicode { "│ " } else { "| " };
                    block = Some(Block {
                        lead: (Ink::Quiet, bar.to_string()),
                        hang: bar.to_string(),
                        text: text.to_string(),
                        kind: Kind::Quote,
                    });
                }
            }
        } else {
            // A bullet continues only on an indented line; a line back at
            // the margin ends it and opens a paragraph.
            match &mut block {
                Some(b) if b.kind != Kind::Item || indent > 0 => join(&mut b.text, trimmed),
                _ => {
                    flush(&mut out, &mut block);
                    // It belongs to the item whose text it stands under.
                    items.retain(|&(col, _)| col <= indent);
                    let drawn = items.last().map_or(indent, |&(_, drawn)| drawn);
                    let hang = " ".repeat(drawn);
                    block = Some(Block {
                        lead: (Ink::Text, hang.clone()),
                        hang,
                        text: trimmed.to_string(),
                        kind: Kind::Para,
                    });
                }
            }
        }
        // Two spaces or a backslash at the end of a line break it there. The
        // backslash stays: it may be the end of a path.
        if raw.ends_with("  ") || raw.ends_with('\\') {
            if let Some(b) = block.take() {
                let hang = b.hang.clone();
                let ink = match b.kind {
                    Kind::Quote => Ink::Quiet,
                    _ => Ink::Text,
                };
                flush(&mut out, &mut Some(b));
                block = Some(Block {
                    lead: (ink, hang.clone()),
                    hang,
                    text: String::new(),
                    kind: Kind::Para,
                });
            }
        }
    }
    flush(&mut out, &mut block);
    while out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

pub(super) fn join(text: &mut String, more: &str) {
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

/// The fence a line opens or closes: its mark, its length, and the words
/// after it. Three marks at least, and no backtick after backticks: that is
/// `code` on a line of its own.
fn fence_of(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let n = line.len() - info.len();
    (n >= 3 && !(mark == '`' && info.contains('`'))).then(|| (mark, n, info.trim()))
}

/// A heading's level and text: one to six `#`, a space and some words. `#42`
/// is a task. Marks that close it are left out when a space sets them apart,
/// so `C#` keeps its own.
fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.chars().take_while(|&c| c == '#').count();
    let text = line[level..].strip_prefix(' ')?.trim();
    let open = text.trim_end_matches('#');
    let text = if open.ends_with(' ') {
        open.trim_end()
    } else {
        text
    };
    ((1..=6).contains(&level) && !text.is_empty()).then_some((level as u8, text))
}

/// A list item's marker as it is drawn, and the text after it: a number as it
/// was written, a checkbox, or a bullet. More than nine digits is no step.
fn list_marker(line: &str, unicode: bool) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        let rest = rest.trim_start();
        for (typed, drawn) in [("[ ] ", "[ ] "), ("[x] ", "[x] "), ("[X] ", "[x] ")] {
            if let Some(text) = rest.strip_prefix(typed) {
                return Some((drawn.to_string(), text.trim_start()));
            }
        }
        return Some(((if unicode { "• " } else { "- " }).to_string(), rest));
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let after = &line[digits..];
    ((1..=9).contains(&digits) && (after.starts_with(". ") || after.starts_with(") ")))
        .then(|| (line[..digits + 2].to_string(), after[2..].trim_start()))
}

/// `code`, `**strong**` and `*emphasis*` spans, without their markers. A
/// marker with no partner is text, and so is a `*` between two words or
/// numbers.
///
/// Where the last closer of each kind stands is found first, so an opener with
/// none after it is known to be text without another look at the rest.
fn inline(text: &str) -> Vec<(Ink, &str)> {
    let mut last = Closers::default();
    let mut at = 0;
    while let Some((i, run)) = next_run(text, at) {
        at = i + run.len();
        if run.starts_with('`') {
            last.ticks.insert(run.len(), i);
        } else if closes(text, i, run) {
            last.stars.insert(run.len().min(3), i);
        }
    }
    let mut out: Vec<(Ink, &str)> = Vec::new();
    // Where the plain text not yet passed on begins, and where to look next.
    let (mut plain, mut at) = (0, 0);
    while let Some((i, run)) = next_run(text, at) {
        at = i + run.len();
        let Some((ink, inner, end)) = span(text, i, run, &last) else {
            continue;
        };
        if plain < i {
            out.push((Ink::Text, &text[plain..i]));
        }
        if ink == Ink::Code {
            out.push((ink, inner));
        } else {
            out.extend(inline(inner).into_iter().map(|(i, t)| match i {
                Ink::Text => (ink, t),
                i => (i, t),
            }));
        }
        (plain, at) = (end, end);
    }
    if plain < text.len() {
        out.push((Ink::Text, &text[plain..]));
    }
    out
}

/// The start of the last run of each length that can close a span: ticks by
/// their exact number, stars as one, two, or three and more.
#[derive(Default)]
struct Closers {
    ticks: HashMap<usize, usize>,
    stars: HashMap<usize, usize>,
}

/// The next run of one marker from byte `at`, and where it starts.
fn next_run(text: &str, at: usize) -> Option<(usize, &str)> {
    let i = at + text[at..].find(['`', '*'])?;
    let rest = &text[i..];
    let after = rest.trim_start_matches(char::from(rest.as_bytes()[0]));
    Some((i, &rest[..rest.len() - after.len()]))
}

/// Whether a run of stars at `i` can end a span: text right before it, and no
/// word right after.
fn closes(text: &str, i: usize, run: &str) -> bool {
    let before = text[..i].chars().next_back();
    let after = text[i + run.len()..].chars().next();
    before.is_some_and(|c| !c.is_whitespace()) && !after.is_some_and(char::is_alphanumeric)
}

/// The span the run at `i` opens: its ink, the text inside, and where it
/// ends.
fn span<'a>(text: &'a str, i: usize, run: &str, last: &Closers) -> Option<(Ink, &'a str, usize)> {
    let n = run.len();
    let from = i + n;
    let mut at = from;
    if run.starts_with('`') {
        last.ticks.get(&n).filter(|&&l| l > i)?;
        loop {
            let (end, close) = next_run(text, at)?;
            at = end + close.len();
            if close == run {
                return Some((Ink::Code, &text[from..end], at));
            }
        }
    }
    // Three open strong text around emphasis.
    let (n, ink) = if n >= 2 {
        (2, Ink::Strong)
    } else {
        (1, Ink::Emph)
    };
    let word = text[..i].chars().next_back();
    let opens = text[from..].chars().next();
    let closed = [n, 3]
        .iter()
        .any(|k| last.stars.get(k).is_some_and(|&l| l > i));
    if word.is_some_and(char::is_alphanumeric) || opens.is_none_or(char::is_whitespace) || !closed {
        return None;
    }
    loop {
        let (end, close) = next_run(text, at)?;
        at = end + close.len();
        let long_enough = close.len() == n || close.len() >= 3;
        if close.starts_with('*') && long_enough && closes(text, end, close) {
            // The marks nearest the edge are this span's.
            return Some((ink, &text[i + n..at - n], at));
        }
    }
}

/// A run of one ink inside a word, and whether a word starts with it. Runs
/// that follow without white space belong to one word, so `` `d9a534c`. ``
/// stays `d9a534c.` rather than gaining a space before the full stop where the
/// code span ends.
pub(super) struct Piece<'a> {
    starts: bool,
    ink: Ink,
    text: &'a str,
}

pub(super) fn words_of<'a>(spans: &[(Ink, &'a str)]) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    // Whether the previous span ended mid-word, so this one continues it.
    let mut glued = false;
    for &(ink, text) in spans {
        let mut starts = !glued || text.starts_with(char::is_whitespace);
        for text in text.split_whitespace() {
            out.push(Piece { starts, ink, text });
            starts = true;
        }
        if !text.is_empty() {
            glued = !text.ends_with(char::is_whitespace);
        }
    }
    out
}

/// `text` at the end of `line`, in the run of the same ink when there is one.
fn put(line: &mut DocLine, ink: Ink, text: &str) {
    match line.last_mut() {
        Some((i, t)) if *i == ink => t.push_str(text),
        _ => line.push((ink, text.to_string())),
    }
}

/// Greedy word wrap of styled words, the first line opened by `lead` and the
/// rest by `hang`, so a bullet's continuation lines hang under its text. A
/// word longer than a line, a link more often than not, goes on over as many
/// lines as it needs, broken between clusters and measured as the frame draws
/// them.
pub(super) fn wrap(
    out: &mut Vec<DocLine>,
    words: &[Piece<'_>],
    width: usize,
    lead: (Ink, String),
    hang: &str,
) {
    // A quote's bar runs down every line; an indent is only cells.
    let hang_ink = if hang.trim().is_empty() {
        Ink::Text
    } else {
        lead.0
    };
    let hang_w = cells(hang);
    let next = |out: &mut Vec<DocLine>, line: &mut DocLine| {
        out.push(std::mem::replace(line, vec![(hang_ink, hang.to_string())]));
        hang_w
    };
    let mut used = cells(&lead.1);
    let mut line: DocLine = vec![lead];
    let mut empty = true;
    let mut rest = words;
    while let Some(first) = rest.first() {
        let len = 1 + rest[1..].iter().take_while(|p| !p.starts).count();
        let (word, tail) = rest.split_at(len);
        rest = tail;
        let w: usize = word.iter().map(|p| cells(p.text)).sum();
        if !empty && used + 1 + w > width {
            used = next(out, &mut line);
            empty = true;
        }
        if !empty {
            // The space inside a span is the span's, or a heading's underline
            // would stop at every word.
            let same = line.last().is_some_and(|(i, _)| *i == first.ink);
            put(&mut line, if same { first.ink } else { Ink::Text }, " ");
            used += 1;
        }
        empty = false;
        if used + w <= width {
            used += w;
            for p in word {
                put(&mut line, p.ink, p.text);
            }
            continue;
        }
        for p in word {
            for g in p.text.graphemes(true) {
                let gw = cells(g);
                if used + gw > width && used > hang_w {
                    used = next(out, &mut line);
                }
                put(&mut line, p.ink, g);
                used += gw;
            }
        }
    }
    out.push(line);
}

/// What a doc says first, for the preview under its title: its frontmatter's
/// description, else its first paragraph. A heading is passed over: more often
/// than not it repeats the title.
pub(super) fn lead_of(body: &str) -> String {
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
    for line in doc_lines(head, 1000, true) {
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
mod tests;
