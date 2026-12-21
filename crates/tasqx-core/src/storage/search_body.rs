//! `docs.search_body`, the text the index reads, where a row still lacks it (D135).

use rusqlite::{params, Connection};

use crate::error::ApiError;

/// Whether any doc still has `search_body` at its `''` default AND a
/// derived value that is not `''`, so [`backfill_search_body`] would change
/// it. A valid doc whose body is only an empty frontmatter fence derives
/// `''` itself; counting it would take the write lock on every open of a
/// healthy store and rewrite the row to the value it already holds (#91).
///
/// Read-only and run on every open of a stamped store, so it streams the
/// candidates and stops at the first one that would change, deriving each
/// as a borrow where it can; [`backfill_search_body`] derives them again
/// under the write lock.
pub(super) fn docs_needing_search_body(conn: &Connection) -> Result<bool, ApiError> {
    let mut stmt = conn.prepare("SELECT body FROM docs WHERE search_body = ''")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        if !crate::frontmatter::flatten(&body).is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// D135: fill `docs.search_body` for every row still at its `''` default.
///
/// That is every row on a store that just got the column (once ever, per
/// store), but ALSO a row written directly against `docs` by something that
/// never set `search_body` at all — an old binary's own `INSERT`, run against
/// a store a newer build had already upgraded — which is a real
/// mixed-version case, not a hypothetical one. So it is not gated on "did
/// this open just add the column": `migrate` runs it, and so does every open
/// of a stamped store that finds such a row (#12). Cheap on a healthy store:
/// an equality filter over a column that is `''` only for a doc whose body
/// is an empty frontmatter fence, which derives `''` and is left alone (#91).
pub(super) fn backfill_search_body(conn: &Connection) -> Result<(), ApiError> {
    let candidates: Vec<(String, String)> = conn
        .prepare("SELECT id, body FROM docs WHERE search_body = ''")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, body) in candidates {
        let search_body = crate::frontmatter::flatten(&body);
        if search_body.is_empty() {
            continue;
        }
        conn.execute(
            "UPDATE docs SET search_body = ?1 WHERE id = ?2",
            params![search_body.as_ref(), id],
        )?;
    }
    Ok(())
}
