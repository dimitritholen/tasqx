//! The docs, links and projects an export carries, and how many it left out.

use super::scope::doc_in_scope;
use super::*;
use crate::engine::graph::{link_row, LINK_COLS};

impl Engine {
    /// Every memory doc row, id-ordered (creation order, since UUIDv7). D41.
    ///
    /// `needed`, D171: `None` on an unfiltered export keeps every doc,
    /// matching D12's byte-identical round trip. `Some(set)` keeps a doc whose
    /// `project` is in `set`, plus an unscoped doc only when `include_unscoped`
    /// asks for it — the same widening `memory.search`'s own flag of that name
    /// already does. Returns the kept rows and how many were dropped.
    pub(super) fn export_docs(
        &self,
        needed: Option<&HashSet<&str>>,
        include_unscoped: bool,
    ) -> Result<(Vec<Value>, i64), ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source, title, body, created, modified, project, rev, standing, \
             origin_path, origin_mtime, origin_size \
             FROM docs ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "source": r.get::<_, Option<String>>(1)?,
                "title": r.get::<_, String>(2)?,
                "body": r.get::<_, String>(3)?,
                "created": r.get::<_, String>(4)?,
                "modified": r.get::<_, String>(5)?,
                "project": r.get::<_, Option<String>>(6)?,
                "_rev": r.get::<_, i64>(7)?,
                // #101: the export is the backup (D12/D37), so a standing doc
                // must come back standing — the flag travels with the row.
                "standing": r.get::<_, i64>(8)? != 0,
                // #788/D180: on the same terms — a restored store must know
                // which file each doc came from, or the first freshness check
                // after a restore would report every imported doc as unknown.
                "origin_path": r.get::<_, Option<String>>(9)?,
                "origin_mtime": r.get::<_, Option<i64>>(10)?,
                "origin_size": r.get::<_, Option<i64>>(11)?,
            }))
        })?;
        let mut out = Vec::new();
        let mut dropped = 0i64;
        for r in rows {
            let v = r?;
            if doc_in_scope(needed, include_unscoped, v["project"].as_str()) {
                out.push(v);
            } else {
                dropped += 1;
            }
        }
        Ok((out, dropped))
    }

    /// Every link row, id-ordered (creation order, since UUIDv7). D160/D181.
    ///
    /// The row is `link.list`'s own, read through the same `link_row`, so the
    /// archive and the reader cannot come to disagree about what a link is.
    /// `created_by` is not in it for the reason `LINK_COLS` names: nothing
    /// reads the column and `'user'` is the only value anything writes.
    ///
    /// `carried` is the scope — the nodes this document holds, per kind — and a
    /// link travels only when BOTH its ends are in it. Applied to an unfiltered
    /// export too: there the set is every task, doc and project in the store,
    /// but only the LIVE annotations, so a link to a removed one is trimmed
    /// here rather than exported as the dangling end `store.import` refuses.
    /// A `from_type`/`to_type` outside [`NodeType`] cannot be written by this
    /// engine, and is treated as a node no document carries rather than waved
    /// through — the only end an export may emit is one it can prove it holds.
    /// Returns the kept rows and how many were dropped.
    pub(super) fn export_links(
        &self,
        carried: &HashSet<(NodeType, &str)>,
    ) -> Result<(Vec<Value>, i64), ApiError> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {LINK_COLS} FROM links ORDER BY id"))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
                (r.get::<_, String>(3)?, r.get::<_, String>(4)?),
                link_row(r)?,
            ))
        })?;
        let carries = |(ty, id): &(String, String)| {
            NodeType::parse(ty).is_some_and(|ty| carried.contains(&(ty, id.as_str())))
        };
        let mut out = Vec::new();
        let mut dropped = 0i64;
        for r in rows {
            let (from, to, link) = r?;
            if carries(&from) && carries(&to) {
                out.push(link);
            } else {
                dropped += 1;
            }
        }
        Ok((out, dropped))
    }

    /// Every project row, name-ordered, in the canonical §3 shape. D37.
    ///
    /// `needed`, D171: `None` on an unfiltered export keeps every project,
    /// archived included — an export selects TASKS, and a project no task
    /// mentions is not a dangling pointer there. `Some(set)` keeps a project
    /// whose `name` is in `set`. Returns the kept rows and how many were
    /// dropped.
    pub(super) fn export_projects(
        &self,
        needed: Option<&HashSet<&str>>,
    ) -> Result<(Vec<Value>, i64), ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, archived, created FROM projects ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "description": r.get::<_, Option<String>>(2)?,
                "archived": r.get::<_, i64>(3)? != 0,
                "created": r.get::<_, String>(4)?,
            }))
        })?;
        let mut out = Vec::new();
        let mut dropped = 0i64;
        for r in rows {
            let v = r?;
            let keep = match needed {
                None => true,
                Some(set) => v["name"].as_str().is_some_and(|name| set.contains(name)),
            };
            if keep {
                out.push(v);
            } else {
                dropped += 1;
            }
        }
        Ok((out, dropped))
    }
}
