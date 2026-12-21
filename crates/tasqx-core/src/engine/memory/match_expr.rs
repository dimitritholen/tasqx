//! The FTS5 MATCH expression a query becomes, and how a caller's own one is
//! refused.

/// Escape a plain-text query into FTS5 phrase terms.
///
/// FTS5 treats `-`, `.`, `:` and quotes as query syntax, so the verified
/// failure this defuses is a user typing `server-side` and being answered
/// with `no such column: side`. Every whitespace-separated word becomes a
/// quoted phrase (embedded `"` doubled per FTS5's own escape rule), joined by
/// implicit AND. Callers who *want* the operator grammar pass `raw:true` and
/// own the syntax errors.
///
/// Infallible: its one caller has the query from `req_str`, which refuses
/// blank and whitespace-only strings, so there is always a word to quote.
pub(super) fn phrase_escape(query: &str) -> String {
    query
        .split_whitespace()
        .map(phrase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One word as an FTS5 phrase — the single escaping rule [`phrase_escape`]
/// and [`any_word_expr`] share, so the AND and its fallback cannot quote a
/// word two ways.
pub(super) fn phrase(word: &str) -> String {
    format!("\"{}\"", word.replace('"', "\"\""))
}

/// D193's any-word expression for a plain query, or `None` when there is no
/// fallback worth running.
///
/// The words are the query's own, as typed, minus [`QUERY_STOPWORDS`] (a
/// filler word is in nearly every entry, so an OR that kept it would answer a
/// genuine miss with noise) and minus a word already taken in another case
/// (FTS5 folds case, so `SDK OR sdk` is one term said twice). A word with no
/// letter or digit is dropped too: it tokenizes to nothing.
///
/// `None` when nothing is left, or when what is left is one word and the AND
/// was that same word alone: an OR over it is the search that already ran.
pub(super) fn any_word_expr(query: &str) -> Option<String> {
    let and_terms: std::collections::HashSet<String> =
        query.split_whitespace().map(str::to_lowercase).collect();
    let mut seen = std::collections::HashSet::new();
    let mut terms = Vec::new();
    for (word, _) in content_words(query) {
        if seen.insert(word.to_lowercase()) {
            terms.push(phrase(word));
        }
    }
    if terms.is_empty() || (terms.len() == 1 && seen == and_terms) {
        return None;
    }
    Some(terms.join(" OR "))
}

/// The words of `query` a search can do something with: each
/// whitespace-separated word as typed, beside its bare form (surrounding
/// punctuation trimmed, lowercased), for every word whose bare form is not
/// empty and not one of [`QUERY_STOPWORDS`]. The one normalisation D193's
/// any-word OR, D136's derived brief expression and D196's content-word gate
/// share, so the three cannot disagree about what a word is.
pub(in crate::engine) fn content_words(query: &str) -> impl Iterator<Item = (&str, String)> {
    query.split_whitespace().filter_map(|word| {
        let bare = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        (!bare.is_empty() && !QUERY_STOPWORDS.contains(&bare.as_str())).then_some((word, bare))
    })
}

/// English function words dropped from a derived query (D136), and from the
/// any-word fallback of a plain search (D193).
///
/// **This list cannot hide a document, and that is what makes it safe to be a
/// list.** The derived expression is a disjunction, so a term dropped here
/// still leaves every other term matching — the only documents it removes are
/// ones whose sole connection to the task is a function word, which were never
/// relevant. It is English-only, and the cost of that on a title in another
/// language is noise in the ranking, never a missed hit: the same cost as
/// having no list at all.
///
/// Kept deliberately short. A long stopword list starts making judgements
/// about which content words matter, and bm25 already does that better — a
/// term present in most documents contributes almost nothing to the score.
/// This list exists only so that a title made entirely of them produces no
/// query rather than one matching the whole store — and so that D193's OR,
/// which runs only after the all-words search found nothing, does not turn
/// a miss into every entry that says "the".
pub(super) const QUERY_STOPWORDS: [&str; 24] = [
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "in", "is", "it", "of",
    "on", "or", "that", "the", "this", "to", "with", "we", "our",
];

/// The FTS5 columns `--raw` can name a `column:query` against, for the given
/// `scope`. Kept beside [`MEMORY_SCOPES`]'s table rather than derived from
/// `docs_fts`/`annotations_fts` at query time — sqlite's own column
/// introspection would need a second round trip for an error path that is
/// already reporting a failure.
fn fts5_columns_for(scope: &str) -> &'static str {
    match scope {
        // D135: `docs_fts.body` reads the derived `docs.search_body` through
        // the `docs_search` view, but keeps the column name D41 published.
        "docs" => "title, body",
        "annotations" => "body",
        _ => "title, body (docs) or body (annotations)",
    }
}

/// #228.5: wrap a raw-mode FTS5 failure so it teaches instead of just
/// refusing. `--raw`'s own help advertises "columns" as part of the syntax it
/// hands the caller, so `no such column: title` must say which ones this
/// scope actually has — the same standard every other tasqx error holds
/// (`unknown scope`, `unknown setting`, `invalid priority`, …) — rather than
/// stopping at sqlite's own bare message, which also has no obligation to
/// stay legible outside its own error taxonomy.
pub(super) fn raw_fts5_error(e: &rusqlite::Error, scope: &str) -> String {
    let msg = e.to_string();
    if let Some(col) = msg
        .rsplit("no such column: ")
        .next()
        .filter(|_| msg.contains("no such column: "))
    {
        return format!(
            "invalid FTS5 query: no such column {col:?} (searchable columns for \
             scope {scope:?}: {})",
            fts5_columns_for(scope)
        );
    }
    format!("invalid FTS5 query: {msg}")
}

/// A bare word (see [`content_words`]) of three letters or more: what the
/// meaning side is worth running for, and what its vocabulary gate counts.
/// `D41` and `#607` have none, so an identifier is looked up by its
/// characters alone (D196).
pub(super) fn is_content(bare: &str) -> bool {
    bare.chars().filter(|c| c.is_alphabetic()).count() >= 3
}
