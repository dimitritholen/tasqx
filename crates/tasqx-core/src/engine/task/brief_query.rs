//! The words a brief searches memory with.

/// The text the brief's semantic side embeds (D196): the task's title, its
/// tags and its project's leaf — the words [`derive_match_expr`] takes, as
/// prose rather than an expression, so the model reads the title whole.
pub(super) fn meaning_query(title: &str, tags: &[String], project: Option<&str>) -> String {
    let mut parts: Vec<&str> = vec![title];
    parts.extend(tags.iter().map(String::as_str));
    if let Some(p) = project {
        parts.push(p.rsplit('.').next().unwrap_or(p));
    }
    parts.join(" ")
}

/// The FTS5 MATCH expression for one task's brief, or `None` when the task
/// carries no searchable word at all.
///
/// Terms are the title's words, its tags, and the project's last dotted
/// segment — `work.tasqx` contributes `tasqx`, because the parent is an
/// organising prefix shared by every sibling project and matches accordingly.
/// Each is lowercased, stripped of surrounding punctuation, deduplicated, and
/// quoted as its own phrase; the phrases are joined with `OR`.
///
/// Quoting is `phrase_escape`'s rule (a `"` inside a term is doubled), because
/// the words are the caller's even though the expression is tasqx's: an
/// unescaped quote ends a phrase early and leaves the whole expression
/// unparseable, which would turn a brief into a `bad_request` on nothing worse
/// than a quoted word in a title.
pub(super) fn derive_match_expr(
    title: &str,
    tags: &[String],
    project: Option<&str>,
) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |word: &str| {
        // `content_words` trims, lowercases and drops a stopword for the
        // reason the list gives. One character is never a useful disjunct
        // and is often punctuation that survived the trim.
        for (_, w) in super::memory::content_words(word) {
            if w.chars().count() >= 2 && seen.insert(w.clone()) {
                terms.push(w);
            }
        }
    };
    for word in title.split_whitespace() {
        push(word);
    }
    for tag in tags {
        push(tag);
    }
    if let Some(p) = project {
        // The leaf, not the whole dotted path: `work.tasqx` and `work.notes`
        // share `work`, so the prefix is an organising word rather than a
        // subject and matching on it would pull in every sibling.
        push(p.rsplit('.').next().unwrap_or(p));
    }
    if terms.is_empty() {
        return None;
    }
    let quoted: Vec<String> = terms
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    Some(quoted.join(" OR "))
}
