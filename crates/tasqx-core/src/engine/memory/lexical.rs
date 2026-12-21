//! The words side of a search: the FTS5 lists.

use super::fusion::{HitKey, ALL_WORDS_DEPTH, ANY_WORD_DEPTH};
use super::match_expr::{any_word_expr, content_words, phrase, phrase_escape, raw_fts5_error};
use super::search::{AnyWord, Fusion, MatchMode};
use super::search_params::SearchWindow;
use super::*;

/// One lexical list: the expression that ran, and every entry it matched,
/// best bm25 first.
pub(super) struct LexicalList {
    pub(super) expr: String,
    /// The first entries by bm25, to the list's cap: what takes part in
    /// the fusion.
    pub(super) keys: Vec<HitKey>,
    /// Every entry the expression matched, `keys` and those past the cap
    /// alike, with its full-text rowid: what `total`, `via` and `partial`
    /// read, and where the page's rows are read. A map, so a page of every
    /// match finds each rowid in one step, not in a scan of `keys` (#93).
    pub(super) rowids: HashMap<HitKey, i64>,
}

impl Engine {
    /// The words side: the all-words list and the any-word list as `f` asks
    /// for them, and whether the any-word list stood in for an empty
    /// all-words one (D193's fallback).
    pub(super) fn lexical_lists(
        &self,
        p: &Value,
        f: &Fusion<'_>,
        window: &SearchWindow,
        hybrid: bool,
    ) -> Result<(Option<LexicalList>, Option<LexicalList>, bool), ApiError> {
        let cap = |n: usize| hybrid.then_some(n);
        let Some(mode) = &f.lexical else {
            return Ok((None, None, false));
        };
        let query = req_str(p, "query")?;
        let raw = matches!(mode, MatchMode::Raw);
        // Hybrid asks for every CONTENT word (a hit is not partial
        // for lacking a "the"), and runs the any-word list only when
        // there are two of them to choose between. `mode: lexical`
        // keeps the words as typed: D193 as it was.
        let content: Vec<&str> = {
            let mut seen = HashSet::new();
            content_words(&query)
                .filter(|(_, bare)| seen.insert(bare.clone()))
                .map(|(word, _)| word)
                .collect()
        };
        let expr = if raw {
            query.clone()
        } else if f.any_word == AnyWord::Fused && !content.is_empty() {
            content
                .iter()
                .map(|w| phrase(w))
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            phrase_escape(&query)
        };
        let all = self.lexical_list(window, expr, raw, cap(ALL_WORDS_DEPTH))?;
        let any = match f.any_word {
            AnyWord::Never => None,
            AnyWord::Fallback if !all.keys.is_empty() => None,
            AnyWord::Fallback => any_word_expr(&query)
                .map(|e| self.lexical_list(window, e, false, None))
                .transpose()?,
            AnyWord::Fused if content.len() < 2 => None,
            AnyWord::Fused => any_word_expr(&query)
                .map(|e| self.lexical_list(window, e, false, cap(ANY_WORD_DEPTH)))
                .transpose()?,
        };
        let fell_back = f.any_word == AnyWord::Fallback && any.is_some();
        Ok((Some(all), any, fell_back))
    }

    /// The FTS5 arms of a lexical query over `w`, joined for its scope, with
    /// `docs_cols`/`ann_cols` selected and `extra` appended to each arm's
    /// WHERE. Named params: `:match`, and `:project`/`:exclude_task` when
    /// [`Self::lexical_params`] binds them.
    pub(super) fn lexical_sql(
        w: &SearchWindow,
        docs_cols: &str,
        ann_cols: &str,
        extra: (&str, &str),
    ) -> String {
        // #134: a doc's own `project` column vs. its task's `project` for an
        // annotation. `IS NULL`, not `IS NOT :project`: the widening admits
        // documents belonging to NO project, never another project's.
        let (d_where, a_where) = match (&w.project, w.include_unscoped) {
            (None, _) => ("", ""),
            (Some(_), true) => (
                " AND (d.project = :project OR d.project IS NULL)",
                " AND (t.project = :project OR t.project IS NULL)",
            ),
            (Some(_), false) => (" AND d.project = :project", " AND t.project = :project"),
        };
        // The exclusion runs INSIDE the annotation arm, ahead of the page and
        // the count both — never as a filter over a page already cut.
        let exclude = if w.exclude_task.is_some() {
            " AND a.task_id <> :exclude_task"
        } else {
            ""
        };
        // D240: `substr`, not LIKE, so `%` and `_` are literal and the compare
        // is case-sensitive; a NULL source compares NULL and never matches.
        let prefix = if w.source_prefix.is_some() {
            " AND substr(d.source, 1, length(:source_prefix)) = :source_prefix"
        } else {
            ""
        };
        let docs = format!(
            "SELECT {docs_cols} FROM docs_fts JOIN docs d ON d.rowid = docs_fts.rowid \
             WHERE docs_fts MATCH :match{d_where}{prefix}{}",
            extra.0
        );
        let ann = format!(
            "SELECT {ann_cols} FROM annotations_fts \
             JOIN annotations a ON a.rowid = annotations_fts.rowid \
             JOIN tasks t ON t.id = a.task_id \
             WHERE annotations_fts MATCH :match{a_where}{exclude}{}",
            extra.1
        );
        match w.scope.as_str() {
            "docs" => docs,
            "annotations" => ann,
            _ => format!("{docs} UNION ALL {ann}"),
        }
    }

    /// The params [`Self::lexical_sql`]'s text reads, beside `:match`.
    pub(super) fn lexical_params<'p>(
        w: &'p SearchWindow,
        expr: &'p dyn rusqlite::ToSql,
    ) -> Vec<(&'static str, &'p dyn rusqlite::ToSql)> {
        let mut named: Vec<(&str, &dyn rusqlite::ToSql)> = vec![(":match", expr)];
        if let Some(proj) = &w.project {
            named.push((":project", proj));
        }
        if let Some(prefix) = &w.source_prefix {
            named.push((":source_prefix", prefix));
        }
        // Bound only when the arm that reads it is part of the SQL: binding a
        // name the statement does not have is its own error.
        if w.scope != "docs" {
            if let Some(ex) = &w.exclude_task {
                named.push((":exclude_task", ex));
            }
        }
        named
    }

    /// A lexical list: every entry `expr` matches in `w`, best bm25 first.
    /// Keys only — the rows a page shows are read by [`Self::lexical_rows`].
    fn lexical_list(
        &self,
        w: &SearchWindow,
        expr: String,
        raw: bool,
        cap: Option<usize>,
    ) -> Result<LexicalList, ApiError> {
        // `bm25()` is aliased `score`, not `rank`: `rank` is a live column on
        // every FTS5 table and shadowing it inside a compound SELECT is asking
        // for a quiet resolution surprise. Lower bm25 = better, so ascending,
        // then `(kind, id)`: equal scores must not fall to rowid order,
        // which an export and import renumbers (#838).
        //
        // Every match is read once, with its score, and ordered here: the
        // first `cap` are the ranked list and the rest is everything after.
        // An `ORDER BY ... LIMIT` and a second read for the rest joined
        // every match twice (task #14).
        let sql = Self::lexical_sql(
            w,
            "d.id AS id, 'doc' AS kind, bm25(docs_fts) AS score, docs_fts.rowid AS fts_rowid",
            "a.id AS id, 'annotation' AS kind, bm25(annotations_fts) AS score, \
             annotations_fts.rowid AS fts_rowid",
            ("", ""),
        );
        let named = Self::lexical_params(w, &expr);
        let run = || -> rusqlite::Result<Vec<(f64, HitKey, i64)>> {
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(named.as_slice(), |r| {
                Ok((
                    r.get(2)?,
                    HitKey::parse(&r.get::<_, String>(1)?, r.get(0)?),
                    r.get(3)?,
                ))
            })?;
            rows.collect()
        };
        let mut scored = match run() {
            Ok(scored) => scored,
            // In raw mode the MATCH expression is caller input, so a query
            // SQLite refuses is the caller's error — surfaced with SQLite's
            // own message, never as ok-empty and never as `internal`. #228.5:
            // a `col:query` typo names the columns this scope does have.
            Err(e) if raw => return Err(ApiError::bad_request(raw_fts5_error(&e, &w.scope))),
            Err(e) => return Err(e.into()),
        };
        // SQLite's order for a REAL then two BINARY texts: `HitKey` orders
        // `(kind, id)` as the words and their bytes sort.
        scored.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        let keys: Vec<HitKey> = scored
            .iter()
            .take(cap.unwrap_or(usize::MAX))
            .map(|(_, k, _)| k.clone())
            .collect();
        let rowids: HashMap<HitKey, i64> =
            scored.into_iter().map(|(_, k, rowid)| (k, rowid)).collect();
        drop(named);
        Ok(LexicalList { expr, keys, rowids })
    }
}
