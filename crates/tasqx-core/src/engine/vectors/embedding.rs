//! Entries embedded: those a scan found missing, and a doc as it is added.

use std::collections::HashMap;

use rusqlite::{params, Connection};

use super::cache::Pending;
use super::rank::Kind;
#[cfg(test)]
use super::stored::read_stored;
use super::stored::Missing;
use crate::embed::{self, BLOB_LEN, MODEL_ID};

/// Embed each chunk; a chunk with no known token has no vector.
fn embed_chunks(chunks: &[String]) -> Vec<(i64, [u8; BLOB_LEN])> {
    chunks
        .iter()
        .enumerate()
        .filter_map(|(ix, c)| embed::embed(c).map(|v| (ix as i64, embed::quantize(&v))))
        .collect()
}

/// Every entry that has no row under the current model, read and embedded.
/// Docs: all of them. Annotations: live and non-empty. Without the index's
/// tables, every entry.
#[cfg(test)]
pub(super) fn scan_missing(
    conn: &Connection,
    indexed: bool,
    reuse: &mut HashMap<(Kind, String), Pending>,
) -> rusqlite::Result<(Vec<Pending>, usize)> {
    embed_missing(conn, read_stored(conn, indexed)?.missing, reuse)
}

/// The texts at `rowids` from `sql`, which selects `rowid` and two text
/// columns (the second `''` for a note) for the rowids in the JSON array
/// `?1`. By rowid, because the scan already read it: by `id`, a first search
/// that embeds every entry looked each one up in the id index at random.
fn texts(
    conn: &Connection,
    sql: &str,
    rowids: &[i64],
) -> rusqlite::Result<HashMap<i64, (String, String)>> {
    if rowids.is_empty() {
        return Ok(HashMap::new());
    }
    let rowids = serde_json::to_string(rowids).unwrap_or_default();
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![rowids], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    rows.collect()
}

/// `missing`'s texts, each embedded — or taken from `reuse`.
pub(super) fn embed_missing(
    conn: &Connection,
    missing: Vec<Missing>,
    reuse: &mut HashMap<(Kind, String), Pending>,
) -> rusqlite::Result<(Vec<Pending>, usize)> {
    let rowids = |kind: Kind| -> Vec<i64> {
        missing
            .iter()
            .filter(|m| m.kind == kind)
            .map(|m| m.rowid)
            .collect()
    };
    let mut docs = texts(
        conn,
        "SELECT rowid, title, search_body FROM docs \
         WHERE rowid IN (SELECT value FROM json_each(?1))",
        &rowids(Kind::Doc),
    )?;
    let mut notes = texts(
        conn,
        "SELECT rowid, body, '' FROM annotations WHERE rowid IN (SELECT value FROM json_each(?1))",
        &rowids(Kind::Annotation),
    )?;
    let mut embedded = 0;
    let mut out = Vec::with_capacity(missing.len());
    for m in missing {
        let text = match m.kind {
            Kind::Doc => docs.remove(&m.rowid),
            Kind::Annotation => notes.remove(&m.rowid),
        };
        // Read in the same snapshot as the scan, so always there.
        let Some((text_a, text_b)) = text else {
            continue;
        };
        // An entry embedded earlier and not yet stored is taken as it is
        // while its text is unchanged (#838): a writer holding the lock
        // across a moving generation costs the changed entries alone.
        let reused = reuse
            .remove(&(m.kind, m.owner_id.clone()))
            .filter(|p| p.text_a == text_a && p.text_b == text_b);
        if let Some(mut p) = reused {
            p.project = m.project;
            p.task_id = m.task_id;
            out.push(p);
            continue;
        }
        embedded += 1;
        let chunks = match m.kind {
            Kind::Doc => embed::chunk::chunk_doc(&text_a, &text_b),
            Kind::Annotation => embed::chunk::chunk_annotation(&text_a),
        };
        out.push(Pending {
            kind: m.kind,
            owner_id: m.owner_id,
            project: m.project,
            task_id: m.task_id,
            vectors: embed_chunks(&chunks),
            text_a,
            text_b,
        });
    }
    Ok((out, embedded))
}

/// A doc's chunk vectors as the index stores them (D237): what
/// [`scan_missing`] would embed for it. `None` when embedding panicked; the
/// next reconcile then embeds the doc as it would any other.
pub(in crate::engine) fn doc_vectors(
    title: &str,
    search_body: &str,
) -> Option<Vec<(i64, [u8; BLOB_LEN])>> {
    std::panic::catch_unwind(|| embed_chunks(&embed::chunk::chunk_doc(title, search_body))).ok()
}

/// Store a new doc's [`doc_vectors`] in the transaction that inserts the doc
/// (D237), as the guarded write would: the text cannot have moved, it is
/// the same transaction. One sentinel row when no chunk has a vector. The
/// model is recorded as used, as a search's write records it, so the sweep
/// of models nobody uses does not take these rows for a stale model's.
pub(in crate::engine) fn store_doc_vectors(
    conn: &Connection,
    id: &str,
    vectors: &[(i64, [u8; BLOB_LEN])],
) -> rusqlite::Result<()> {
    let mut insert = conn.prepare_cached(
        "INSERT OR IGNORE INTO memory_vectors (kind, owner_id, model, chunk, vec) \
         VALUES ('doc', ?1, ?2, ?3, ?4)",
    )?;
    if vectors.is_empty() {
        insert.execute(params![id, MODEL_ID, -1i64, Option::<&[u8]>::None])?;
    }
    for (ix, blob) in vectors {
        insert.execute(params![id, MODEL_ID, ix, &blob[..]])?;
    }
    conn.execute(
        "INSERT INTO memory_vector_models (model, last_used, last_used_generation) \
         VALUES (?1, ?2, (SELECT gen FROM memory_generation WHERE id = 1)) \
         ON CONFLICT (model) DO UPDATE SET \
         last_used = excluded.last_used, last_used_generation = excluded.last_used_generation",
        params![MODEL_ID, crate::clock::now().as_second()],
    )?;
    Ok(())
}
