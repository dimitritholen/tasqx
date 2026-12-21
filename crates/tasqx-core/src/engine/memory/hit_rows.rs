//! The rows of a page of hits, read whole, with their snippets.

use super::fusion::HitKey;
use super::match_expr::raw_fts5_error;
use super::meaning::SemanticSide;
use super::origin_check::{doc_fingerprint, DocFile, Origin};
use super::search_params::SearchWindow;
use super::*;

/// How many words a snippet carries — FTS5's `snippet()` token count, and
/// the cut a semantic hit's best chunk gets, so both read alike.
const SNIPPET_TOKENS: usize = 12;

/// A page row and, for a doc, the inputs of its file-side checks.
pub(super) type PageRow = (Value, Option<DocFile>);

/// A semantic-only hit's snippet: its best chunk, cut the way FTS5's
/// `snippet()` cuts a lexical one — [`SNIPPET_TOKENS`] words, `…` where text
/// was left out — without the doc's title, which the hit already carries.
pub(super) fn chunk_snippet(kind: vectors::Kind, title: &str, ix: i64, chunk: &str) -> String {
    let body = match kind {
        vectors::Kind::Doc => chunk
            .strip_prefix(title.trim())
            .map(str::trim_start)
            .filter(|b| !b.is_empty())
            .unwrap_or(chunk),
        vectors::Kind::Annotation => chunk,
    };
    let words: Vec<&str> = body.split_whitespace().collect();
    let mut out = String::new();
    if ix > 0 {
        out.push('…');
    }
    out.push_str(&words[..words.len().min(SNIPPET_TOKENS)].join(" "));
    if words.len() > SNIPPET_TOKENS {
        out.push('…');
    }
    out
}

impl Engine {
    /// The whole rows at `rowids`, the full-text rowids the lists read the
    /// page's lexical hits at, as `expr` matches them: the snippet cut
    /// around what matched, `stale` read off the doc's origin (#790).
    pub(super) fn lexical_rows(
        &self,
        w: &SearchWindow,
        expr: &str,
        raw: bool,
        rowids: &[i64],
    ) -> Result<HashMap<HitKey, PageRow>, ApiError> {
        if rowids.is_empty() {
            return Ok(HashMap::new());
        }
        let rowids = json!(rowids).to_string();
        let sql = Self::lexical_sql(
            w,
            &format!(
                "d.id AS id, 'doc' AS kind, d.title AS title, d.source AS source, \
                 snippet(docs_fts, 1, '', '', '…', {SNIPPET_TOKENS}) AS snip, \
                 0.0 AS score, d.standing AS standing, d.project AS project, \
                 d.origin_path AS origin_path, d.origin_mtime AS origin_mtime, \
                 d.origin_size AS origin_size, d.body AS body, d.modified AS modified"
            ),
            &format!(
                "a.id AS id, 'annotation' AS kind, t.title AS title, \
                 'task:#' || t.short_id AS source, \
                 snippet(annotations_fts, 0, '', '', '…', {SNIPPET_TOKENS}) AS snip, \
                 0.0 AS score, NULL AS standing, t.project AS project, \
                 NULL AS origin_path, NULL AS origin_mtime, NULL AS origin_size, NULL AS body, a.created AS modified"
            ),
            // The page is cut from the match set by the rowids the lists
            // read, before the joins: by `id`, every match was joined first
            // (task #14). The `+` keeps the rowids out of the full-text
            // index's own plan. A doc and a note may share a rowid; the row
            // that was not asked for matches the expression too, and the page
            // takes only its own keys.
            (
                " AND +docs_fts.rowid IN (SELECT value FROM json_each(:rowids))",
                " AND +annotations_fts.rowid IN (SELECT value FROM json_each(:rowids))",
            ),
        );
        let expr = expr.to_string();
        let mut named = Self::lexical_params(w, &expr);
        named.push((":rowids", &rowids));
        let run = || -> rusqlite::Result<HashMap<HitKey, PageRow>> {
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(named.as_slice(), |r| self.hit_row(r, w.refs))?;
            rows.collect()
        };
        match run() {
            Ok(rows) => Ok(rows),
            Err(e) if raw => Err(ApiError::bad_request(raw_fts5_error(&e, &w.scope))),
            Err(e) => Err(e.into()),
        }
    }

    /// One hit as the lexical arms select it (the column order of
    /// `lexical_rows`), keyed, with a doc's [`DocFile`]. `rank` here is a
    /// placeholder; the fusion sets it.
    ///
    /// `refs` is the search's D235 work tree, as on [`Fusion`]: a doc's
    /// `stale_refs` is `[]` under any `workdir`, and its refs are staged for
    /// [`Engine::check_page_files`] only when there is a work tree to check.
    fn hit_row(
        &self,
        r: &rusqlite::Row<'_>,
        refs: Option<Option<&crate::memory_doc::RefRoot>>,
    ) -> rusqlite::Result<(HitKey, PageRow)> {
        let id: String = r.get(0)?;
        let kind: String = r.get(1)?;
        let title: String = r.get(2)?;
        let source: Option<String> = r.get(3)?;
        let project: Option<String> = r.get(7)?;
        // #790: a doc hit says whether the file it was imported from has
        // moved on since — computed for the page alone, never a store-wide
        // scan, and after the snapshot (`check_page_files`). `null` for an
        // annotation (no such file) and for a doc `memory.add` wrote (no
        // `origin_path` to compare).
        let file = if kind == "doc" {
            let origin_path: Option<String> = r.get(8)?;
            let work_tree = refs.flatten().is_some();
            let body = if origin_path.is_some() || work_tree {
                r.get::<_, Option<String>>(11)?.unwrap_or_default()
            } else {
                String::new()
            };
            let origin = match origin_path {
                Some(path) => Some(Origin {
                    path,
                    mtime: r.get(9)?,
                    size: r.get(10)?,
                    fingerprint: doc_fingerprint(&title, &body),
                }),
                None => None,
            };
            let refs = work_tree.then(|| {
                let doc = crate::memory_doc::extract_refs(source.as_deref(), &body);
                (doc, project.clone())
            });
            (origin.is_some() || refs.is_some()).then_some(DocFile { origin, refs })
        } else {
            None
        };
        // D235: under a `workdir`, a doc's refs are `[]` until checked.
        let stale_refs = match (kind == "doc", refs) {
            (true, Some(_)) => json!([]),
            _ => Value::Null,
        };
        let row = json!({
            "id": id,
            "kind": kind,
            "title": title,
            "source": source,
            "snippet": r.get::<_, String>(4)?,
            "rank": r.get::<_, f64>(5)?,
            // #101: a doc hit says whether it is standing; an annotation hit
            // is `null`, because the flag is a property of a doc.
            "standing": r.get::<_, Option<i64>>(6)?.map(|n| n != 0),
            // #657: which project this hit belongs to — `null` for global
            // knowledge.
            "project": project,
            "stale": Value::Null,
            // D235: null without a `workdir`; `check_page_files` fills a
            // doc hit's for the page alone.
            "stale_refs": stale_refs,
            // #807: a doc's `modified`, an annotation's `created`:
            // annotations carry no modified time, so an edit does not move
            // it (the rule graph.query uses). A date filter can place every hit.
            "modified": r.get::<_, String>(12)?,
        });
        Ok((HitKey::parse(&kind, id), (row, file)))
    }

    /// A hit only the semantic side found: the same row a lexical hit has,
    /// read by id, with its best chunk as the snippet (D196).
    pub(super) fn semantic_only_row(
        &self,
        key: &HitKey,
        semantic: Option<&SemanticSide>,
        refs: Option<Option<&crate::memory_doc::RefRoot>>,
    ) -> Result<Option<PageRow>, ApiError> {
        let sql = match key.kind {
            vectors::Kind::Doc => {
                "SELECT d.id, 'doc', d.title, d.source, '', 0.0, d.standing, d.project, \
                 d.origin_path, d.origin_mtime, d.origin_size, d.body, d.modified FROM docs d WHERE d.id = ?1"
            }
            vectors::Kind::Annotation => {
                "SELECT a.id, 'annotation', t.title, 'task:#' || t.short_id, '', 0.0, NULL, \
                 t.project, NULL, NULL, NULL, NULL, a.created FROM annotations a \
                 JOIN tasks t ON t.id = a.task_id WHERE a.id = ?1 AND a.removed IS NULL"
            }
        };
        let Some((_, (mut row, file))) = self
            .conn
            .query_row(sql, params![key.id], |r| self.hit_row(r, refs))
            .optional()?
        else {
            return Ok(None);
        };
        let chunk = semantic.and_then(|s| s.chunk.get(key).copied());
        if let Some(ix) = chunk {
            if let Some(text) = self.semantic_snippet(key.kind, &key.id, ix) {
                let title = row["title"].as_str().unwrap_or_default().to_string();
                row["snippet"] = json!(chunk_snippet(key.kind, &title, ix, &text));
            }
        }
        Ok(Some((row, file)))
    }
}
