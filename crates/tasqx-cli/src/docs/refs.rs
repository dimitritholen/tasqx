//! Decision and issue numbers out of the text a reader sees.
//!
//! The tables the reference pages render are the tables `-h` and the MCP
//! server render too, and their sentences cite decisions, `(D236)`, sections
//! of the design document, `(§9)`, and issues, `(#638)`. The number helps
//! whoever changes the code and tells a reader nothing, so the site drops it.

#[cfg(test)]
mod tests;

/// `text` without its decision numbers. Markup and spacing around them stay
/// right: `held (D236).` is `held.`, `D6's rule` is `the rule`.
pub(super) fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = next_ref(rest) {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        rest = drop_ref(&mut out, tail);
    }
    out.push_str(rest);
    out
}

/// Where the next reference starts, on a word boundary.
fn next_ref(text: &str) -> Option<usize> {
    let on_boundary = |i: usize| i == 0 || !is_word(text.as_bytes()[i - 1]);
    text.match_indices(['D', '§', '#'])
        .map(|(i, _)| i)
        .find(|&i| on_boundary(i) && ref_len(&text[i..], text[..i].ends_with('(')).is_some())
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'=' | b'#' | b'"' | b'&')
}

/// The length of the reference `text` opens with: `D123` or `D48a`, a section
/// `§9`, an issue `#638`. A small number after a `#` is a task in an example,
/// unless a bracket holds it alone, `(#86)`.
fn ref_len(text: &str, in_bracket: bool) -> Option<usize> {
    let sign = text.chars().next()?;
    let number = &text[sign.len_utf8()..];
    let digits = number.bytes().take_while(u8::is_ascii_digit).count();
    let tail = &number[digits..];
    let suffix = match sign {
        'D' => usize::from(tail.starts_with(|c: char| c.is_ascii_lowercase())),
        '#' if tail.starts_with('.') => tail[1..].bytes().take_while(u8::is_ascii_digit).count(),
        _ => 0,
    };
    // The full stop belongs to `#228.2` and not to a sentence that ends here.
    let suffix = suffix + usize::from(sign == '#' && suffix > 0);
    let is_ref = match sign {
        'D' => (1..=3).contains(&digits),
        '#' => (3..=4).contains(&digits) || (digits == 2 && in_bracket && tail.starts_with(')')),
        _ => digits > 0,
    };
    let ends = !tail[suffix..]
        .bytes()
        .next()
        .is_some_and(|b| is_word(b) && b != b'&');
    (is_ref && ends).then_some(sign.len_utf8() + digits + suffix)
}

/// Drop the reference `tail` opens with, together with what only made sense
/// beside it, and return what is left of `tail`.
fn drop_ref<'a>(out: &mut String, tail: &'a str) -> &'a str {
    let mut rest = &tail[ref_len(tail, out.ends_with('(')).expect("a reference")..];
    while let Some(next) = ["/", ", ", " and ", "; "].iter().find_map(|sep| {
        let next = rest.strip_prefix(sep)?;
        next.starts_with(['D', '§', '#'])
            .then(|| ref_len(next, false))
            .flatten()?;
        Some(next)
    }) {
        rest = &next[ref_len(next, false).expect("a reference")..];
    }
    cut_back(out);
    if out.ends_with('(') {
        return close_paren(out, rest);
    }
    if let Some(after) = rest
        .strip_prefix("'s ")
        .or_else(|| rest.strip_prefix("&#39;s "))
    {
        out.push_str(if out.ends_with("the ") { "" } else { "the " });
        return after;
    }
    if rest.starts_with(')') || rest.starts_with(',') {
        let kept = out.trim_end_matches([' ', ',', '—', ';', ':']).len();
        out.truncate(kept);
        return rest;
    }
    rest.strip_prefix(' ').unwrap_or(rest)
}

/// Take back the words that introduce a reference: `DESIGN.md `, `see `.
fn cut_back(out: &mut String) {
    for lead in ["DESIGN.md §12 ", "DESIGN.md ", "DESIGN ", "see ", "audit "] {
        if out.ends_with(lead) {
            out.truncate(out.len() - lead.len());
        }
    }
}

/// `out` ends in the bracket the reference opened: drop the pair when nothing
/// else was in it, and keep the rest of it otherwise.
fn close_paren<'a>(out: &mut String, rest: &'a str) -> &'a str {
    if let Some(after) = rest.strip_prefix(')') {
        out.pop();
        out.truncate(out.trim_end_matches(' ').len());
        return after;
    }
    rest.trim_start_matches([',', ';', ':', ' '])
}
