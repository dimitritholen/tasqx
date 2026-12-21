//! `store.export`: one snapshot of the store, as one document.

mod event_log;
mod scope;
mod sections;
mod task_rows;

use super::document_file::{absolute_param, write_export_file};
use super::*;
use scope::{carried_nodes, doc_in_scope, include_unscoped_param, needed_projects, RemovalScope};

impl Engine {
    // ---- store.export --------------------------------------------------------

    /// Export the tasks matching `filter` as `{tasks, dropped_dependencies}`.
    ///
    /// A filter selects a *subset*, but a dependency edge points outside the
    /// subset as happily as inside it. An export that names an id it does not
    /// carry is not a document — it is a dangling pointer, and `store.import`
    /// now (correctly) rejects it. So edges are trimmed to the exported set in a
    /// second pass, and the count of trimmed edges is reported: silently losing
    /// a dependency is exactly the kind of thing that must be visible.
    /// `dropped_dependencies` is always present and is 0 for an unfiltered
    /// export, which stays a byte-identical round trip.
    pub fn store_export(&self, p: &Value) -> Result<Value, ApiError> {
        // D201: the document to a file, for a store too big for the daemon's
        // 1 MiB frame. The rest of the params are the inline export's.
        let out_path = opt_str(p, "out_path")?
            .map(|out| absolute_param("out_path", &out))
            .transpose()?;
        // One instant for the whole export: the filter's relative dates, every
        // row's wait/schedule release and every recomputed urgency agree about
        // what time it is.
        let now_ts = crate::clock::now();
        let filter = Filter::parse(&opt_str(p, "filter")?.unwrap_or_default(), now_ts)
            .map_err(ApiError::bad_request)?;
        validate_filter_projects(self.conn(), &filter)?;
        let include_unscoped = include_unscoped_param(p, &filter)?;
        // ONE snapshot for the whole document. This function issues
        // SNAPSHOT_QUERY_COUNT statements (`load_task_snapshots`) plus three
        // more — projects, docs and the default. The total is deliberately not
        // spelled as a literal here: it read "eight" until the token side table
        // became a sixth snapshot query, and a count that drifts silently in
        // prose is the failure this comment exists to warn about.
        // In WAL each statement otherwise takes
        // its own snapshot — so a writer committing between two of them tears
        // the export: tasks read before a `done`, its annotations read after.
        // Every mutation in this engine keeps its state and its event row in one
        // transaction; the read that produces the BACKUP had no such boundary at
        // all, which is the one read where it matters most. DESIGN §2 makes racing
        // one-shot processes a supported configuration ("two `tasqx add` racing
        // from two shells are safe"), and a backup that mixes two points in time
        // is precisely the thing a backup must not be.
        //
        // DEFERRED (`unchecked_transaction`'s default), never `begin_mutation`'s
        // IMMEDIATE: the read snapshot pins at the first read and holds, without
        // taking the write lock — §2's "concurrent readers never block" means a
        // long export must not stall every writer for its duration.
        //
        // Bound to a NAME, not `_`: `let _ = ...` drops the guard on the spot
        // and the whole thing silently becomes a no-op. Dropping it at the end
        // rolls back, which is the correct no-op for a pure read.
        //
        // Held by the helpers too, without threading `&tx` through them: a
        // `Transaction` borrows this very `Connection`, so every `self.conn`
        // read below already runs inside it.
        let _snapshot = self.conn.unchecked_transaction()?;
        let mut snapshots =
            self.load_task_snapshots_for(super::task::SnapshotParts::EVERYTHING, now_ts)?;
        snapshots.sort_by_key(|snapshot| snapshot.task.short_id);
        let (selected, out, dropped) = self.select_and_emit(snapshots, &filter, now_ts)?;
        let present: HashSet<&str> = selected
            .iter()
            .map(|snapshot| snapshot.task.id.as_str())
            .collect();

        // D171 (finding #627): an export that narrows `tasks` used to still
        // ship every memory doc, every project row and the whole event log —
        // a leak when the file is shared, and a surprise on import elsewhere.
        // `needed_projects` is the scope those three now share: `None` means
        // "unfiltered, carry everything" (D12/D37's byte-identical round
        // trip, which must not lose an archived project no task references),
        // and `Some(set)` is the union of every `project:`/`proj:` value the
        // filter itself named (so an explicitly named but currently empty
        // project still comes back) and every project the SELECTED tasks
        // actually reference (so a filter naming no project at all, `+bug`
        // spanning two projects, still carries only what those tasks need —
        // the same "only what it needs" rule the named case follows).
        let needed_projects = needed_projects(&filter, &selected);

        let (docs, dropped_docs) = self.export_docs(needed_projects.as_ref(), include_unscoped)?;
        let doc_ids: HashSet<&str> = docs.iter().filter_map(|d| d["id"].as_str()).collect();
        // D241: notes travel scoped exactly like docs.
        let (notes, dropped_notes) = super::notes::export_notes(&self.conn, &|project| {
            doc_in_scope(needed_projects.as_ref(), include_unscoped, project)
        })?;
        let note_ids: HashSet<&str> = notes.iter().filter_map(|n| n["id"].as_str()).collect();
        let (projects, dropped_projects) = self.export_projects(needed_projects.as_ref())?;
        let project_ids: HashSet<&str> = projects.iter().filter_map(|p| p["id"].as_str()).collect();

        // D181: the ids, per node kind, that this document actually carries —
        // what BOTH ends of a link are checked against. An annotation is a node
        // too (D160) and travels inside its task, so the ones this document
        // carries are exactly the selected tasks'.
        //
        // Built on EVERY export, filtered or not (CodeRabbit on #117). On an
        // unfiltered one the task, doc and project sets are every row in the
        // store anyway, so the scope costs nothing there — but the annotations
        // are only the LIVE ones, because `annotation.remove` tombstones the
        // row (D113) and the export deliberately does not carry a tombstone.
        // An unscoped export that waved every link through therefore shipped a
        // link to a removed annotation, and the import refused that dangling
        // end and rolled the whole restore back: a store could not back itself
        // up at all once one annotation with a link to it had been removed.
        let carried = carried_nodes(&present, &doc_ids, &project_ids, &selected);
        let (links, dropped_links) = self.export_links(&carried)?;
        let link_ids: HashSet<&str> = links.iter().filter_map(|l| l["id"].as_str()).collect();
        // D197: the removal of a doc or a link that is gone from this store
        // travels, so a merge elsewhere can apply it; D185 keeps the rows'
        // tombstones out of the document, not the events that say they went.
        // Scoped like the row was: a filtered export carries a doc's removal
        // when the doc's project is in scope, and a link's when both its ends
        // are nodes this document carries — the leak rule D171 and D181 set.
        let scope = RemovalScope {
            live_docs: self.live_ids("SELECT id FROM docs")?,
            live_links: self.live_ids("SELECT id FROM links")?,
            live_notes: self.live_ids("SELECT id FROM notes")?,
            needed_projects: needed_projects.as_ref(),
            include_unscoped,
            carried: &carried,
        };
        let removal_travels = |entity: Entity, entity_id: &str, payload: &Value| {
            scope.travels(entity, entity_id, payload)
        };
        let (events, dropped_events, skipped_events) = self.export_events(
            &present,
            &doc_ids,
            &project_ids,
            &link_ids,
            &note_ids,
            &removal_travels,
        )?;

        // #1116: a removed note's tombstone (D113) never travels — its body is
        // already scrubbed and the `annotation.remove` event that says it went
        // does — but a restore holding fewer annotation rows than the store
        // it came from has to be able to say why, so they are counted.
        let removed_annotations = self.count_removed_annotations(&present)?;

        // D171 review finding: `default_project` names the STORE's default
        // regardless of `filter`, so a filtered export whose scope drops that
        // very project (the default is B, `filter` is `project:A`) used to
        // hand back a document naming a project its own `projects` section
        // did not carry — exactly the shape `store.import` refuses ("names
        // ..., which the payload's `projects` section does not define and
        // the store does not have"), so the export could not round-trip into
        // a fresh store at all. Named only when it is among the rows this
        // document actually carries; `None` (unfiltered) always is, by the
        // same live-project invariant `default_project()` itself keeps.
        let default_project = self.export_default_project(needed_projects.as_ref(), &projects)?;

        let document = json!({
            "tasks": out,
            "dropped_dependencies": dropped,
            // D37/D171: every project row this document needs. Always ALL of
            // them on an unfiltered export (`needed_projects: None`) — a
            // filter selects TASKS, and on that path a project the selected
            // tasks do not mention is not a dangling pointer. A filtered
            // export narrows to `needed_projects` and reports the trim.
            "projects": projects,
            "dropped_projects": dropped_projects,
            // D41/D171: memory docs, scoped the same way. An unscoped doc
            // ships only with `include_unscoped` — the leak concern is that a
            // filtered export should carry only what its tasks need, and a
            // doc with no project is nobody's in particular.
            "docs": docs,
            "dropped_docs": dropped_docs,
            // D241: quick-capture notes, scoped like docs.
            "notes": notes,
            "dropped_notes": dropped_notes,
            // D160/D181: the graph's own edges. A backup used to restore with
            // none of them, beside an event log describing every edge that was
            // supposed to be there. Scoped on EVERY export — a link travels
            // only when BOTH its ends are nodes this document carries, because
            // an end it does not hold is the dangling pointer `store.import`
            // refuses outright, and an unfiltered export carries no tombstoned
            // annotation either.
            "links": links,
            "dropped_links": dropped_links,
            // The audit trail for the tasks, docs and projects THIS document
            // carries (#176, D171): a restored store used to answer `chart
            // heatmap`/`chart throughput` with zero `done`s while `list
            // status:done` still counted 81, because the document carried
            // every task's CURRENT fields and none of the events that explain
            // how they got there. Filtered to `present`/`doc_ids`/
            // `project_ids` the same way `depends_on` is trimmed above — an
            // excluded task, doc or project is excluded whole, and an `add`
            // or `memory.add` event naming its title verbatim would leak it
            // back into the document by the same side door `dropped_
            // dependencies` was invented to close for edges.
            "events": events,
            "dropped_events": dropped_events,
            // Store state, so the document carries it (D21: it lives in the
            // store's `config` table, never in config.toml). `null` when there
            // is none, or when a filtered export did not carry it (above).
            "default_project": default_project,
        });
        let Some(out) = out_path else {
            return Ok(document);
        };
        // #1116/D207: what the document leaves out that no `dropped_*` key
        // counts, in the answer and never in the document: `skipped_events`
        // grows with every import and `removed_annotations` differs between
        // two stores holding the same live rows, so either inside would break
        // D12's identical round trip and keep two synced stores (D201) from
        // ever looking converged. `skipped_events` is the bookkeeping
        // `export_events` skipped: events + dropped_events + it = the log.
        let mut summary = write_export_file(&out, &document)?;
        summary["skipped_events"] = json!(skipped_events);
        summary["removed_annotations"] = json!(removed_annotations);
        Ok(summary)
    }

    /// Every id `sql` selects, as a set.
    fn live_ids(&self, sql: &str) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self.conn.prepare(sql)?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    /// How many removed annotations (D113 tombstones) the tasks in `present`
    /// hold: the rows a restore is missing, counted so it can say why (#1116).
    fn count_removed_annotations(&self, present: &HashSet<&str>) -> Result<i64, ApiError> {
        let mut stmt = self
            .conn
            .prepare("SELECT task_id FROM annotations WHERE removed IS NOT NULL")?;
        let owners = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut n = 0i64;
        for owner in owners {
            n += i64::from(present.contains(owner?.as_str()));
        }
        Ok(n)
    }

    /// The store's default project, named only when the export carries it.
    fn export_default_project(
        &self,
        needed_projects: Option<&HashSet<&str>>,
        projects: &[Value],
    ) -> Result<Option<String>, ApiError> {
        let default_project = self.default_project()?;
        Ok(match needed_projects {
            None => default_project,
            Some(_) => {
                let project_names: HashSet<&str> =
                    projects.iter().filter_map(|p| p["name"].as_str()).collect();
                default_project.filter(|name| project_names.contains(name.as_str()))
            }
        })
    }
}
