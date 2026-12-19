//! Transfer domain methods for Engine.

use super::graph::{link_row, node_exists, node_id, LINK_COLS};
use super::*;
use crate::engine::CHECK_STATES;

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

    /// `store_export`'s two passes over its sorted `snapshots`: which survive `filter`,
    /// then each one emitted with its edges trimmed to that set. Answers the
    /// selected snapshots, the emitted tasks and the count of trimmed edges.
    fn select_and_emit(
        &self,
        snapshots: Vec<TaskSnapshot>,
        filter: &Filter,
        now_ts: jiff::Timestamp,
    ) -> Result<(Vec<TaskSnapshot>, Vec<Value>, i64), ApiError> {
        // Pass 1: which tasks survive the filter. Edges can only be resolved
        // against the *whole* selected set, so nothing is emitted yet.
        let mut selected = Vec::new();
        for snapshot in snapshots {
            let ctx = MatchCtx::from(&snapshot);
            if !filter.matches_with_claims(&ctx, &snapshot.claims()) {
                continue;
            }
            selected.push(snapshot);
        }
        let present: HashSet<&str> = selected
            .iter()
            .map(|snapshot| snapshot.task.id.as_str())
            .collect();

        // Pass 2: emit, keeping only edges whose target is also being emitted.
        let mut dropped = 0i64;
        let mut out = Vec::with_capacity(selected.len());
        // D239: conditional like `tokens` — absent on a task with no refs, so
        // an older tasqx's closed key gate still reads every other task.
        let ids: Vec<&str> = selected.iter().map(|s| s.task.id.as_str()).collect();
        let mut git_refs = super::git::refs_for(&self.conn, &ids)?;
        for snapshot in &selected {
            let mut task = Self::export_task(snapshot, &present, &mut dropped, now_ts);
            if let Some(refs) = git_refs.remove(&snapshot.task.id) {
                task["git_refs"] = json!(refs);
            }
            out.push(task);
        }
        Ok((selected, out, dropped))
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

    /// How many child rows one task holds across the four tables `merge`
    /// unions (D185).
    ///
    /// It exists because an `ON CONFLICT DO UPDATE` reports a row affected
    /// even when it rewrote the same bytes, so the statement's own count
    /// cannot answer "did this merge bring anything in" — and that question
    /// decides whether `rev` moves. Counting rows can only say "more than
    /// before", so the two changes it cannot see are reported separately: the
    /// scalars moving (`take_payload`), and a check both stores hold taking
    /// the payload's state on its own `modified` (`import_checks`' return).
    fn child_row_count(tx: &rusqlite::Transaction, id: &str) -> Result<i64, ApiError> {
        Ok(tx.query_row(
            "SELECT (SELECT COUNT(*) FROM annotations WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM checks WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM task_tags WHERE task_id = ?1) \
                  + (SELECT COUNT(*) FROM token_usage WHERE task_id = ?1)",
            params![id],
            |r| r.get(0),
        )?)
    }

    /// Replace one task's annotations from its import object — the
    /// annotations half of `store_import`'s per-task child-table work,
    /// self-contained: it reads `tv` (the task document), never the request
    /// params, which is what keeps it invisible to dispatch's key-scan on
    /// purpose.
    ///
    /// `merge` (D185) keeps every row this store already holds and upserts the
    /// payload's beside them, keyed on each annotation's own id, so a note
    /// written on either machine since the export survives. Without it the
    /// payload's task object stays authoritative about its own child rows
    /// (D138) and they are replaced wholesale.
    ///
    /// `take_payload` decides a note both stores hold under ONE id (task
    /// #802). An annotation carries only `created` — there is no per-row stamp
    /// to compare, the way a check has its own `modified` — so it follows the
    /// task-level winner: the stored body stands when the store's `modified`
    /// is the later one, and an older replica cannot overwrite an edit written
    /// since. An id this task does not hold is inserted either way.
    ///
    /// `removed` (D197) answers whether a merge's union log removed a row by
    /// key; such a note is never written back, so a tombstone on this side
    /// does not get its text again from an older copy.
    fn import_annotations(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
        take_payload: bool,
        removed: &dyn Fn(String) -> bool,
    ) -> Result<(), ApiError> {
        if !merge {
            tx.execute("DELETE FROM annotations WHERE task_id = ?1", params![id])?;
        }
        if let Some(anns) = import_field("task", id, "annotations", opt_array(tv, "annotations"))? {
            for a in anns {
                // `Value::get` answers None on a non-object, so every field
                // fell back to its default: `annotations:[42]` MINTED a
                // blank annotation with a fresh uuid, and `{"text":"hi"}`
                // stored an empty body. Fabricating a row is worse than
                // dropping one — the caller's note is gone and something
                // stands in its place.
                import_keys(
                    &format!("task {id}, "),
                    "annotations[]",
                    a,
                    IMPORT_ANNOTATION_KEYS,
                )?;
                let aid = import_field("task", id, "annotations[].id", opt_str_nonempty(a, "id"))?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                let body = import_field("task", id, "annotations[].body", req_str(a, "body"))?;
                let acreated = import_field(
                    "task",
                    id,
                    "annotations[].created",
                    opt_str_nonempty(a, "created"),
                )?
                .unwrap_or_else(now);
                let holder = child_owner(
                    tx,
                    "annotations",
                    "annotations[].id",
                    "annotation",
                    id,
                    &aid,
                )?;
                // D185 (task #802): the task-level winner decides a note both
                // stores hold, because an annotation has no stamp of its own.
                // Keeping the stored row is the whole of it — the store won,
                // so its body stands and nothing is written.
                if merge && !take_payload && holder.is_some() {
                    continue;
                }
                if removed(merge_removals::annotation_key(&aid)) {
                    continue;
                }
                // ON CONFLICT DO UPDATE, never INSERT OR REPLACE: REPLACE
                // deletes the old row WITHOUT firing the delete trigger
                // (recursive_triggers is off), so a payload that rewrote an
                // annotation's body left a dangling entry in annotations_fts
                // — and once the freed rowid was reused, memory.search
                // answered the OLD text with an UNRELATED annotation. The
                // UPDATE path keeps the rowid and fires annotations_fts_au,
                // which does the delete+insert pair the index needs (D41
                // review finding).
                tx.execute(
                    "INSERT INTO annotations (id, task_id, body, created) \
                     VALUES (?1,?2,?3,?4) \
                     ON CONFLICT(id) DO UPDATE SET \
                     task_id=excluded.task_id, body=excluded.body, created=excluded.created",
                    params![aid, id, body, acreated],
                )?;
            }
        }
        Ok(())
    }

    /// Replace one task's acceptance criteria, wholesale like annotations
    /// (D138): the payload's task object is authoritative about its own child
    /// rows.
    ///
    /// `merge` (D185) unions them instead, like annotations — and a check is
    /// the one child row that resolves a same-id conflict on a stamp of its
    /// OWN. A check carries STATE, so a criterion both stores hold has two
    /// answers, and the one to keep is the later write's: the payload's body,
    /// state, evidence and position land only when the payload check's
    /// `modified` is strictly past the stored one (task #802). A stored
    /// `passed` is not rolled back to `open` by a copy that never saw it pass,
    /// and a criterion edited here is not thrown away because the payload's
    /// TASK happened to be the later write. A check the store does not hold at
    /// all is inserted either way.
    ///
    /// Answers whether a merge updated a check the store already held — the
    /// caller's [`Self::child_row_count`] sees inserts and nothing else, and
    /// that update is a change `rev` has to move for.
    ///
    /// `state` passes the same closed-vocabulary gate `check.set` enforces,
    /// with `import_field` naming the task — carrying an unknown state
    /// verbatim would let one bad payload re-export the corruption to every
    /// downstream store (D16).
    ///
    /// `created`/`modified` pass the same date gate the task's own timestamps
    /// do (`opt_when`, #803): they used to be read raw with `opt_str_nonempty`,
    /// so a malformed `checks[].modified` parsed as `None` and the merge
    /// comparison below (`parse_ts(&modified) <= parse_ts(&held)`) read that as
    /// older than anything, silently skipping the payload's body, state,
    /// evidence and position rather than refusing the document by name.
    ///
    /// `removed` (D197): a check a merge's union log removed is not written.
    fn import_checks(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
        now_ts: Timestamp,
        removed: &dyn Fn(String) -> bool,
    ) -> Result<bool, ApiError> {
        if !merge {
            tx.execute("DELETE FROM checks WHERE task_id = ?1", params![id])?;
        }
        let Some(rows) = import_field("task", id, "checks", opt_array(tv, "checks"))? else {
            return Ok(false);
        };
        let sql = "INSERT INTO checks (id, task_id, body, state, evidence, position, created, \
             modified) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET \
             task_id=excluded.task_id, body=excluded.body, state=excluded.state, \
             evidence=excluded.evidence, position=excluded.position, \
             created=excluded.created, modified=excluded.modified";
        let mut updated = false;
        for (n, c) in rows.iter().enumerate() {
            import_keys(&format!("task {id}, "), "checks[]", c, IMPORT_CHECK_KEYS)?;
            let cid = import_field("task", id, "checks[].id", opt_str_nonempty(c, "id"))?
                .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
            let body = import_field("task", id, "checks[].body", req_str(c, "body"))?;
            let state = import_field("task", id, "checks[].state", opt_str_nonempty(c, "state"))?
                .unwrap_or_else(|| CHECK_STATES[0].to_string());
            if !CHECK_STATES.contains(&state.as_str()) {
                return Err(ApiError::bad_request(format!(
                    "task {id}, checks[]: state must be {} (got {state:?})",
                    CHECK_STATES.join("|")
                )));
            }
            let evidence = import_field(
                "task",
                id,
                "checks[].evidence",
                opt_str_nonempty(c, "evidence"),
            )?;
            // Absent falls back to the array's own order, which is what an
            // export emits anyway — a payload hand-written without positions
            // still round-trips in the order it was written.
            let position = import_field("task", id, "checks[].position", opt_i64(c, "position"))?
                .unwrap_or(n as i64);
            let created = import_field(
                "task",
                id,
                "checks[].created",
                opt_when(c, "created", now_ts),
            )?
            .unwrap_or_else(now);
            let modified = import_field(
                "task",
                id,
                "checks[].modified",
                opt_when(c, "modified", now_ts),
            )?
            .unwrap_or_else(|| created.clone());
            // The same last-writer-wins the scalars follow, read off the row
            // itself: a check this task already holds stands unless the
            // payload's copy was written strictly later. A tie keeps the
            // store's, which is what makes merging one document twice a no-op.
            let owner = child_owner(tx, "checks", "checks[].id", "check", id, &cid)?;
            if removed(merge_removals::check_key(&cid)) {
                continue;
            }
            if merge && owner.is_some() {
                let held: String = tx.query_row(
                    "SELECT modified FROM checks WHERE id = ?1",
                    params![cid],
                    |r| r.get(0),
                )?;
                if parse_ts(&modified) <= parse_ts(&held) {
                    continue;
                }
                updated = true;
            }
            tx.execute(
                sql,
                params![cid, id, body, state, evidence, position, created, modified],
            )?;
        }
        Ok(updated)
    }

    /// Replace one task's token measurements, wholesale like tags and
    /// annotations: the payload's task object is authoritative about its own
    /// child rows. Each row passes the same closed-vocabulary gates
    /// `token.add` enforces, with `import_field` naming the task — carrying
    /// an unknown source/confidence verbatim would let one bad payload
    /// re-export the corruption to every downstream store (D16).
    ///
    /// `merge` (D185) unions the ledger rather than replacing it, for the
    /// reason annotations and checks are unioned: a measurement recorded on
    /// the destination since the export is spend that really happened, and a
    /// wholesale replace would subtract it from every budget reading.
    fn import_token_measurements(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
    ) -> Result<(), ApiError> {
        if !merge {
            tx.execute("DELETE FROM token_usage WHERE task_id = ?1", params![id])?;
        }
        // Measurement ids this task's own payload has already carried (task
        // #802). A merge skips an id the task already holds, and the skip
        // cannot tell a re-import from a payload that lists one id TWICE —
        // the store's row is there either way — so the payload's own repeats
        // are counted here instead of read off the table.
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(measurements) = import_field("task", id, "tokens", opt_array(tv, "tokens"))? {
            for m in measurements {
                import_keys(&format!("task {id}, "), "tokens[]", m, IMPORT_TOKEN_KEYS)?;
                let mid = import_field("task", id, "tokens[].id", opt_str_nonempty(m, "id"))?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                let tool = import_field("task", id, "tokens[].tool", req_str(m, "tool"))?;
                let source = import_field("task", id, "tokens[].source", req_str(m, "source"))?;
                import_field(
                    "task",
                    id,
                    "tokens[].source",
                    crate::tokens::require_source(&source),
                )?;
                let confidence =
                    import_field("task", id, "tokens[].confidence", req_str(m, "confidence"))?;
                import_field(
                    "task",
                    id,
                    "tokens[].confidence",
                    crate::tokens::require_confidence(&confidence),
                )?;
                let model =
                    import_field("task", id, "tokens[].model", opt_str_nonempty(m, "model"))?;
                let count = |key: &str| -> Result<i64, ApiError> {
                    Ok(import_field(
                        "task",
                        id,
                        &format!("tokens[].{key}"),
                        super::tokens::opt_token_count(m, key),
                    )?
                    .unwrap_or(0))
                };
                let mcreated = import_field(
                    "task",
                    id,
                    "tokens[].created",
                    opt_str_nonempty(m, "created"),
                )?
                .unwrap_or_else(now);
                // Plain INSERT, unlike the annotations upsert above: this
                // task's rows were just deleted, so a surviving row with
                // the same id means the payload reuses one measurement id
                // across tasks (or steals it from a task outside the
                // payload). An upsert would silently move the row to the
                // last claimant and the earlier task's spend would vanish
                // — refuse and name the id instead. No FTS index hangs off
                // token_usage, so the annotations' trigger reasoning does
                // not apply here.
                //
                // D185: on a merge nothing was deleted, so a row this very
                // task already holds under that id is the SAME measurement
                // arriving a second time, not a stolen one — the idempotent
                // answer is to leave it alone, ONCE. A second copy inside the
                // same payload (task #802) is not a re-import: it is one
                // measurement id standing for two rows of spend, and taking
                // the first silently drops the second.
                let repeat = !seen.insert(mid.clone());
                let holder: Option<String> = tx
                    .query_row(
                        "SELECT task_id FROM token_usage WHERE id = ?1",
                        params![mid],
                        |r| r.get(0),
                    )
                    .optional()?;
                if merge && !repeat && holder.as_deref() == Some(id) {
                    continue;
                }
                import_field(
                    "task",
                    id,
                    "tokens[].id",
                    if repeat || holder.is_some() {
                        Err(ApiError::bad_request(format!(
                            "measurement id {mid:?} appears more than once in the \
                             import (or belongs to a task outside it) — every \
                             tokens[].id must be unique"
                        )))
                    } else {
                        Ok(())
                    },
                )?;
                tx.execute(
                    "INSERT INTO token_usage (id, task_id, tool, source, model, \
                     input_tokens, output_tokens, cache_read_tokens, \
                     cache_creation_tokens, confidence, created, total_tokens) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                    params![
                        mid,
                        id,
                        tool,
                        source,
                        model,
                        count("input_tokens")?,
                        count("output_tokens")?,
                        count("cache_read_tokens")?,
                        count("cache_creation_tokens")?,
                        confidence,
                        mcreated,
                        count("total_tokens")?
                    ],
                )?;
            }
        }
        Ok(())
    }

    /// Every memory doc row, id-ordered (creation order, since UUIDv7). D41.
    ///
    /// `needed`, D171: `None` on an unfiltered export keeps every doc,
    /// matching D12's byte-identical round trip. `Some(set)` keeps a doc whose
    /// `project` is in `set`, plus an unscoped doc only when `include_unscoped`
    /// asks for it — the same widening `memory.search`'s own flag of that name
    /// already does. Returns the kept rows and how many were dropped.
    fn export_docs(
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
    fn export_links(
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

    /// Every event this store has recorded, id-ordered (UUIDv7, so
    /// chronological), for the tasks in `present`, the docs in `doc_ids`, the
    /// projects in `project_ids` and the links in `link_ids` — MINUS the
    /// bookkeeping rows
    /// `store.import` itself writes on every call it makes (`import` on a
    /// task or project, and a doc's `memory.add` carrying
    /// `via: "store.import"`).
    ///
    /// `present` is the SAME set `export_task` trims `depends_on` against, and
    /// `doc_ids`/`project_ids` (D171) and `link_ids` (D181) are the ids of the
    /// rows `export_docs`/`export_projects`/`export_links` actually kept: an
    /// event is emitted only when its `entity_id` names something this document
    /// carries, so a filtered export cannot leak an excluded task's title, an
    /// excluded project's name, an excluded doc's own title or an excluded
    /// link's endpoints through the event log after `tasks`/`docs`/`projects`/
    /// `links` correctly left it out. On an
    /// unfiltered export every id set already names everything, so nothing
    /// here is trimmed — the same "no restriction" shape `needed_projects`
    /// itself follows. Returns the kept rows and how many were dropped by
    /// this scoping, then how many the `import`/`via` exclusion below left
    /// out — bookkeeping, never counted as a drop, but counted (#1116) so a
    /// restore's event totals reconcile.
    ///
    /// The `import`/`via` exclusion is what keeps D12's round trip byte-
    /// identical now that events ARE carried: `store.import` mints a fresh
    /// marker per row it touches on every single call (see the `insert_event`
    /// calls in `store_import` below), so replaying those markers on the next
    /// export would mean two successive `export -> import -> export` cycles
    /// produce two DIFFERENT `events` arrays — each restore permanently
    /// growing the next one. Nothing downstream reads an `import` event:
    /// `chart throughput` keys on `add`/`done`, `chart heatmap` on `done`
    /// (see `tasqx-cli/src/chart.rs`) — so leaving the markers out costs
    /// nothing real history depends on. A genuine `memory.add`, including one
    /// written by the UNRELATED `memory.import` CLI command, is real history
    /// and stays.
    ///
    /// D197: a `memory.remove` or `link.remove` also travels when
    /// `removal_travels` says so — the doc or link is gone from this store and
    /// in the document's scope — because a merge elsewhere applies it. Only
    /// the removal: the rest of a gone row's history stays out, since its
    /// `memory.add` names the title the removal took away.
    fn export_events(
        &self,
        present: &HashSet<&str>,
        doc_ids: &HashSet<&str>,
        project_ids: &HashSet<&str>,
        link_ids: &HashSet<&str>,
        note_ids: &HashSet<&str>,
        removal_travels: &dyn Fn(Entity, &str, &Value) -> bool,
    ) -> Result<(Vec<Value>, i64, i64), ApiError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity, entity_id, op, payload, ts, actor FROM events ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        let (mut dropped, mut skipped) = (0i64, 0i64);
        for r in rows {
            let (id, entity, entity_id, op, payload, ts, actor) = r?;
            let payload: Value = payload
                .as_deref()
                .and_then(|p| serde_json::from_str(p).ok())
                .unwrap_or(Value::Null);
            let removal = |kind: Entity| {
                let op_removes = match kind {
                    Entity::Doc => op == "memory.remove",
                    Entity::Note => op == "note.remove",
                    _ => op == "link.remove",
                };
                op_removes && removal_travels(kind, &entity_id, &payload)
            };
            let keep = match Entity::parse(&entity) {
                Some(Entity::Task) => present.contains(entity_id.as_str()),
                Some(Entity::Doc) => doc_ids.contains(entity_id.as_str()) || removal(Entity::Doc),
                Some(Entity::Project) => project_ids.contains(entity_id.as_str()),
                // D241: a note's events go where the note goes, plus the
                // removal of one gone from this store, as for a doc.
                Some(Entity::Note) => {
                    note_ids.contains(entity_id.as_str()) || removal(Entity::Note)
                }
                // D181: the `links` table IS part of the archive now, so a link
                // event is scoped to the link this document carries, exactly
                // like the three kinds above. It used to travel whole, which on
                // a filtered export left the log describing edges the document
                // had no row for.
                Some(Entity::Link) => {
                    link_ids.contains(entity_id.as_str()) || removal(Entity::Link)
                }
                // A future entity kind this build does not know: pass it
                // through rather than silently dropping history it cannot
                // scope — the same "refuse or widen, never guess" stance as
                // `store.import`'s own unrecognized-top-level-key tolerance.
                None => true,
            };
            if !keep {
                dropped += 1;
                continue;
            }
            let via_store_import =
                matches!(payload.get("via"), Some(Value::String(s)) if s == "store.import");
            if op == "import" || (op == "memory.add" && via_store_import) {
                skipped += 1;
                continue;
            }
            out.push(json!({
                "id": id,
                "entity": entity,
                "entity_id": entity_id,
                "op": op,
                "payload": payload,
                "ts": ts,
                "actor": actor,
            }));
        }
        Ok((out, dropped, skipped))
    }

    /// Every project row, name-ordered, in the canonical §3 shape. D37.
    ///
    /// `needed`, D171: `None` on an unfiltered export keeps every project,
    /// archived included — an export selects TASKS, and a project no task
    /// mentions is not a dangling pointer there. `Some(set)` keeps a project
    /// whose `name` is in `set`. Returns the kept rows and how many were
    /// dropped.
    fn export_projects(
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

    /// Build the canonical §3 export object for one task. serde_json's default
    /// `Map` is a `BTreeMap`, so keys serialize sorted (canonical form).
    /// `present` is the id set being exported; edges leaving it are dropped and
    /// counted into `dropped`.
    fn export_task(
        snapshot: &TaskSnapshot,
        present: &HashSet<&str>,
        dropped: &mut i64,
        now_ts: Timestamp,
    ) -> Value {
        let t = &snapshot.task;
        let all = &snapshot.depends_on;
        let kept: Vec<String> = all
            .iter()
            .filter(|d| present.contains(d.as_str()))
            .cloned()
            .collect();
        *dropped += (all.len() - kept.len()) as i64;
        let mut out = json!({
                "id": t.id,
                "short_id": t.short_id,
                "title": t.title,
                // Verbatim, not canonicalized: export is the escape hatch out of a
                // store the reader could not fully understand, so it must hand back
                // what is actually in the file. Re-importing it then fails naming
                // this value (the import gate), which is what tells the user which
                // line to edit — a rescue that quietly rewrote it would leave them
                // with no evidence and a store that still disagrees with itself.
                "status": t.status_text(),
                "priority": t.priority.map(|x| x.as_str()),
                "project": t.project,
                "tags": snapshot.tags,
                "due": t.due,
                "scheduled": t.scheduled,
                "wait": t.wait,
                "estimate": t.estimate,
                "recurrence": t.recurrence,
                "remind": t.remind,
                // D139: an export is self-contained (D12, D37), so the gauge
                // travels with the task it belongs to.
                "budget_tokens": t.budget_tokens,
                "depends_on": kept,
                // D138: an export is self-contained (D12, D37), so the criteria
                // travel with the task like its annotations do.
                "checks": snapshot.checks,
                "annotations": snapshot.annotations,
                "urgency": urgency::score_at(t.priority, t.due.as_deref(), &t.created, now_ts),
                "created": t.created,
                "modified": t.modified,
                "completed": t.completed,
                "_rev": t.rev,
        });
        // Three OPTIONAL keys follow, all conditional for one reason:
        // `IMPORT_TASK_KEYS` is a closed gate, so an always-present key would
        // make every new export a `bad_request` in an older tasqx — and the D12
        // byte-identical round trip holds only while the §3 shape of a task
        // that carries none of this is exactly what it always was. Each is
        // emitted only for the tasks the fact is actually true of, which is the
        // same rule `status_unrecognized` follows below.

        // D42: emitted only when non-zero. The stored form is emitted verbatim
        // (an i64 of seconds, like the column), not the ISO spelling `task.get`
        // publishes: this is the restore path, and it must not gain a way to
        // fail parsing.
        if t.tracked_seconds != 0 {
            out["tracked_seconds"] = json!(t.tracked_seconds);
        }
        // D166: the net of the `task.adjust_tracked` corrections inside
        // `tracked_seconds`, on the same conditional rule — absent when none.
        if t.tracked_adjustment_seconds != 0 {
            out["tracked_adjustment_seconds"] = json!(t.tracked_adjustment_seconds);
        }
        // D42: the open interval's anchor, present only while the task is
        // `active`, and emitted for the same reason D12 exists: an export that
        // drops it is not self-contained. The alternative — reconstructing an
        // anchor at import from `created` — silently bills every second since
        // the task was created to the next `stop`, which is the same class of
        // fabricated total this key was added to prevent.
        if let Some(anchor) = &t.active_since {
            out["active_since"] = json!(anchor);
        }
        // Absent, not `[]`, when a task has no measurements: an always-empty
        // key on every task would change the §3 export shape for stores that
        // never recorded a token.
        if !snapshot.tokens.is_empty() {
            out["tokens"] = json!(snapshot.tokens);
        }
        // D165: the pinned delivery note, present only on a task a completion
        // pinned one on — conditional for the closed-gate reason above.
        if let Some(pin) = &t.delivered_annotation_id {
            out["delivered_annotation_id"] = json!(pin);
        }
        // D170: by uuid, like `depends_on` here — only on a recurrence spawn.
        // Not trimmed to `present`: it is provenance, not an edge, and
        // `task.get` reads a predecessor the store does not hold as null.
        if let Some(from) = &snapshot.spawned_from {
            out["spawned_from"] = json!(from);
        }
        // D236: the claim as stored, expired or not — liveness is a read-time
        // question the importing store answers against its own clock.
        if let Some((by, until)) = &snapshot.claim {
            out["claimed_by"] = json!(by);
            out["claim_expires"] = json!(until);
        }
        // Last, and exactly once. It only ever ADDS `status_unrecognized`, so
        // wrapping the literal or the finished object is the same document —
        // wrapping last is the spelling that stays correct as conditional keys
        // are added above it.
        flag_unrecognized_status(t, out)
    }

    // ---- store.import --------------------------------------------------------

    /// `store.import` — load an export document. Params: `tasks` (required),
    /// `projects`, `default_project`, `docs`, `dry_run`.
    ///
    /// The one method whose params are a DOCUMENT, not a request (the `document`
    /// flag in [`crate::PARAMS`]): an export written by a newer tasqx must stay
    /// readable here, so an unrecognized top-level key is a future field rather
    /// than a typo. That tolerance is only safe because `tasks` is required — a
    /// misspelled `taskss` is still refused, by absence.
    ///
    /// D184: `dry_run` (default false) runs the import exactly as below and
    /// rolls the transaction back instead of committing it. There is no
    /// second, predictive code path — every rule, every refusal and every
    /// renumbering decision runs for real, against this store, inside the
    /// same `BEGIN IMMEDIATE`; only the very last step differs.
    pub fn store_import(&self, p: &Value) -> Result<Value, ApiError> {
        // D201: the document from a file, for one too big for the daemon's
        // 1 MiB frame. How it is applied still comes from the params alone.
        if let Some(path) = opt_str(p, "path")? {
            return self.store_import(&import_document_from(&path, p)?);
        }
        let dry_run = opt_bool(p, "dry_run")?.unwrap_or(false);
        // D185: default false, so a restore keeps D138's wholesale replace.
        // True turns a KNOWN task's child tables into unions and its scalars
        // into D3's per-field last-writer-wins, which is what makes two live
        // stores mergeable in either direction.
        let merge = opt_bool(p, "merge")?.unwrap_or(false);
        let tasks = req_array(p, "tasks").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — store.import requires a `tasks` array",
                e.message
            ))
        })?;

        // D37: the projects half of the document, optional so an export written
        // by an older tasqx — which had no such section — still imports. Its
        // PRESENCE is load-bearing, not just its contents: a payload that
        // declares its projects is claiming to be self-contained, and is held to
        // it below; one that does not is a legacy document whose projects can
        // only be inferred from the tasks. `opt_array` distinguishes the two,
        // which `unwrap_or_default` would have flattened.
        let declared = opt_array(p, "projects")?.cloned();
        // Read before the transaction so a malformed default is refused without
        // taking the write lock. Validated below either way — whether a document
        // is coherent is a property of the document, not of where it lands.
        let want_default = opt_str_nonempty(p, "default_project")?;

        let mut st = ImportState {
            merge,
            ..ImportState::default()
        };
        let tx = self.begin_mutation()?;
        // #1116: what the log held before, so the rows this import writes
        // about ITSELF can be told from the ones it carried in.
        let event_count = |tx: &rusqlite::Transaction| -> Result<i64, ApiError> {
            Ok(tx.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?)
        };
        let events_before = event_count(&tx)?;

        // Pass 0: projects, before any task, so a task's `project` can be checked
        // against the document's own records rather than against whatever the
        // destination happened to already hold.
        st.import_projects(&tx, declared.as_deref())?;
        st.import_docs(&tx, p)?;
        st.import_notes(&tx, p)?;
        st.import_events(&tx, p)?;
        preflight_tasks(&tx, tasks)?;
        for tv in tasks {
            let (id, short_id) = st.import_task(&tx, tv, declared.as_deref())?;
            insert_event(
                &tx,
                Entity::Task,
                &id,
                "import",
                &json!({ "short_id": short_id }),
            )?;
            st.imported += 1;
        }

        // Pass 2: wire the edges now that every task in the payload exists.
        // A target may live in the payload *or* already in the store (importing
        // one filtered slice on top of another is a normal workflow); anything
        // else is a dangling pointer and the import fails naming it. Silently
        // inserting it — the old behaviour — produced an edge no reader could
        // see and no `undep` could remove, which detonated the moment the target
        // finally arrived. Same transaction, so a reject writes nothing at all.
        st.wire_edges(&tx)?;
        // Pass 2b, D181: the graph's edges, after every task, annotation, doc
        // and project the document carries has been written — a link spans all
        // four kinds, and there is no FOREIGN KEY to lean on, because the
        // endpoint columns are polymorphic. Optional, so a document written
        // before this section existed still imports with nothing to restore.
        let link_remap = st.import_links(&tx, p)?;
        // Pass 2c, D181: the link events the events pass held back, now that
        // `link_remap` knows which row each payload link landed on. Same
        // `INSERT OR IGNORE` on the event's own id, and counted the same way —
        // only the entity_id passes through the table.
        st.replay_link_events(&tx, &link_remap)?;

        // Pass 3: the default, last, because it must be checked against the
        // projects this very transaction wrote. D21's rule — nothing silently
        // steals the default — applies here more than anywhere else: import is
        // the only write that can carry SOMEONE ELSE'S default in its payload,
        // and redirecting where a bare `add` lands is the invisible-write bug
        // D21 exists to kill. So the document's default is honoured only by a
        // store that has none; otherwise the standing one wins. It is validated
        // either way, so the same document is not coherent in one store and
        // incoherent in another.
        let default_project = import_default_project(&tx, want_default)?;
        // D191: two stores that both completed one recurring occurrence each
        // spawned its successor; fold every pair of copies into one.
        let deduplicated = recur_dedupe::fold_duplicate_occurrences(&tx, &st.payload_task_events)?;
        // #1116: the import's own record of itself — an `import` per task and
        // project, a `memory.add` per doc, whatever a fold logged — which
        // `store.export` never carries, so a restore's log is the document's
        // `events` plus exactly this many.
        let events_logged = event_count(&tx)? - events_before - st.events_imported;
        // D184: the whole import above ran for real, inside this one
        // transaction; `dry_run` only decides whether it is kept. A rollback
        // undoes every row this call wrote AND every event it inserted, so
        // nothing survives to be listed by `event.list` or seen by another
        // connection.
        if dry_run {
            tx.rollback()?;
        } else {
            tx.commit()?;
        }

        Ok(st.report(events_logged, default_project, dry_run, deduplicated))
    }
}

type StagedEvent = (String, String, String, String, String, Option<String>);

/// The state `store.import`'s passes share inside its one transaction.
#[derive(Default)]
struct ImportState {
    merge: bool,
    imported: i64,
    projects_imported: i64,
    // Names minted by inference rather than sent as records. A write the
    // caller did not ask for must be visible, so these are reported.
    projects_created: Vec<String>,
    // (task_id, its validated `depends_on` ids) — typed at collection time so
    // pass 2 cannot inherit a silently-dropped edge from a wrong-typed value.
    edges: Vec<(String, Vec<String>)>,
    // Task ids this payload has already written, so an id repeated in one
    // document (#180) is refused rather than applied twice and counted
    // twice.
    written: HashSet<String>,
    // D177: every task whose number this store was already using, and the
    // number it took instead. Always reported, empty when nothing moved.
    renumbered: Vec<Value>,
    // D185: one entry per task this store ALREADY held when `merge` was
    // asked for — `(id, took, rev_target, changed)`. `took` names which
    // side's scalars stand, and the last two carry the deferred `rev`
    // bump: the edges only land in pass 2, so a merge that added nothing
    // but an edge cannot know it changed anything until after that pass.
    // Always reported (as `{id, took}`), empty when `merge` is false or
    // the document held nothing this store had seen — `renumbered`'s rule.
    merged: Vec<MergedTask>,
    // D190: `{name, dropped}` per project this store already held whose
    // own non-empty description the import kept — a project carries no
    // `modified` stamp (unlike a task, D185), so there is no later-wins
    // call to make and the destination's own text always wins over the
    // payload's. Always present, empty when nothing was dropped.
    project_description_conflicts: Vec<Value>,
    // D181: payload id -> the id that row actually landed under, per node
    // kind, filled by the passes that write those rows and read by the
    // links pass. It holds the kinds whose stored id CAN differ from the
    // document's — a project, because `upsert_project` keys on NAME and
    // keeps the destination's own row when it already knows that name, and
    // a doc, which is where #782's source-merge will land one. A kind (or
    // an id) the table does not name resolves as itself, which is what
    // every task and annotation does: D177 moves a task's `short_id` and
    // never its id.
    remap: HashMap<(NodeType, String), String>,
    // D197: on a merge, every removal either log holds is applied where it
    // is the latest word on its row. `gone` collects the doc and
    // annotation nodes that removal took, so pass 2b drops a payload link
    // to one instead of refusing it as a dangling end.
    gone: HashSet<(NodeType, String)>,
    docs_declared: bool,
    docs_imported: i64,
    // D183: every doc that landed on a row this store already held under
    // the same `source`. Always reported, empty when nothing merged — the
    // rule `renumbered` and `projects_created` already follow, and for
    // their reason: an id the import dropped is a write the caller did not
    // ask for.
    docs_merged: Vec<Value>,
    notes_imported: i64,
    notes_renumbered: Vec<Value>,
    events_imported: i64,
    // D181: the link events, held back until pass 2b below has written the
    // links and knows which stored row each payload link landed on — an
    // edge this store already holds under another id keeps ITS row, and an
    // event filed under the payload's id would then name a link nobody
    // here has. Staged rather than run after that pass outright, because a
    // link's ends are the tasks, docs and projects this method has not
    // written yet, so pass 2b cannot move up here. `(id, entity_id, op,
    // payload, ts, actor)`, the row's own columns minus the entity.
    link_events: Vec<StagedEvent>,
    // D189: the payload's own task events, per task, and the ids of those
    // this store did not already hold — decided HERE, by the insert that
    // adds them, because once the union has run the store's log can no
    // longer tell its own history from what this document just brought.
    // A merge compares the payload's log against the store's own, which is
    // the store's log minus the second set.
    payload_task_events: HashMap<String, Vec<field_merge::LoggedEvent>>,
    fresh_events: HashSet<String>,
    links_imported: i64,
}

/// One `docs` entry of a `store.import` document, read and validated.
struct ImportedDoc {
    payload_id: Option<String>,
    did: String,
    title: String,
    body: String,
    source: Option<String>,
    created: String,
    modified: String,
    project: Option<String>,
    rev: i64,
    standing: bool,
    origin_path: Option<String>,
    origin_mtime: Option<i64>,
    origin_size: Option<i64>,
    search_body: String,
}

/// One `tasks` entry of a `store.import` document, read and validated.
struct ImportedTask {
    id: String,
    short_id: i64,
    title: String,
    status: &'static str,
    priority: Option<&'static str>,
    project: Option<String>,
    now_ts: Timestamp,
    due: Option<String>,
    scheduled: Option<String>,
    wait: Option<String>,
    estimate: Option<String>,
    recurrence: Option<String>,
    budget_tokens: Option<i64>,
    delivered_annotation_id: Option<String>,
    spawned_from: Option<String>,
    claimed_by: Option<String>,
    claim_expires: Option<String>,
    remind: Option<String>,
    created: String,
    modified: String,
    completed: Option<String>,
    rev: i64,
    tracked_seconds: Option<i64>,
    tracked_adjustment_seconds: Option<i64>,
    active_since: Option<String>,
    urgency: f64,
}

/// What the task upsert writes: the payload's row, or on a merge the
/// fields each side won.
struct TaskWrite {
    w: field_merge::Scalars,
    tracked: Option<i64>,
    adjustment: Option<i64>,
    created: String,
    modified: String,
    urgency: f64,
    write: bool,
}

/// Which side a merged task's differing fields came from, and how far its
/// tracked total moved: `(took, from_payload, from_store, tracked_delta)`.
type MergeOutcome = (&'static str, Vec<&'static str>, Vec<&'static str>, i64);

impl ImportState {
    fn import_projects(
        &mut self,
        tx: &rusqlite::Transaction,
        declared: Option<&[Value]>,
    ) -> Result<(), ApiError> {
        if let Some(rows) = declared {
            for pv in rows {
                let pv = import_shape("", "project", pv)?;
                // D36/D28: a LOOKUP-strength read, not `req_str`. A store written
                // before D23 can hold a whitespace-named project, its export says
                // so, and refusing the name here would make that document — the
                // escape hatch out of exactly such a store — impossible to
                // restore. `""` is still refused.
                let name = req_str_lookup(pv, "name").map_err(|e| {
                    ApiError::bad_request(format!(
                        "{} — each imported project requires a string `name`",
                        e.message
                    ))
                })?;
                import_keys(
                    &format!("project {name}, "),
                    "project",
                    pv,
                    IMPORT_PROJECT_KEYS,
                )?;
                let description = import_field(
                    "project",
                    &name,
                    "description",
                    opt_str_nonempty(pv, "description"),
                )?;
                let archived =
                    import_field("project", &name, "archived", opt_bool(pv, "archived"))?
                        .unwrap_or(false);
                let created =
                    import_field("project", &name, "created", opt_str_nonempty(pv, "created"))?
                        .unwrap_or_else(now);
                let payload_id = import_field("project", &name, "id", opt_str_nonempty(pv, "id"))?;
                let (row_id, dropped_description) = upsert_project(
                    tx,
                    &name,
                    description.as_deref(),
                    archived,
                    &created,
                    payload_id.as_deref(),
                )?;
                // D190: the destination's own description, not the payload's,
                // stood — named here rather than left for the caller to notice
                // only by diffing, the same reason `renumbered` and `merged`
                // are always reported.
                if let Some(dropped) = dropped_description {
                    self.project_description_conflicts.push(json!({
                        "name": name,
                        "dropped": dropped,
                    }));
                }
                // D181: the one remap entry that is routinely NOT the identity
                // — a destination that already knows this name kept its own row
                // and its own id, so a link naming the payload's project id has
                // to follow the row here.
                if let Some(payload_id) = payload_id {
                    self.remap
                        .insert((NodeType::Project, payload_id), row_id.clone());
                }
                insert_event(
                    tx,
                    Entity::Project,
                    &row_id,
                    "import",
                    &json!({ "name": name, "archived": archived }),
                )?;
                self.projects_imported += 1;
            }
        }
        Ok(())
    }

    fn import_docs(&mut self, tx: &rusqlite::Transaction, p: &Value) -> Result<(), ApiError> {
        let doc_removals = if self.merge {
            let log = union_log(
                Engine::stored_entity_events(tx, Entity::Doc)?,
                payload_entity_events(p, Entity::Doc),
            );
            let ledger = merge_removals::doc_ledger(&log);
            self.gone.extend(Engine::delete_removed_docs(tx, &ledger)?);
            ledger
        } else {
            merge_removals::Ledger::default()
        };

        // D41 memory docs: optional, so a pre-D41 document still imports.
        // Upsert by id via ON CONFLICT DO UPDATE — the UPDATE path fires
        // docs_fts_au, so the search index follows (the same trigger rule the
        // annotation upsert below learned from the review).
        // #179: PRESENCE, not just contents — a document that declares an
        // empty `docs` array is a legitimate "no memory docs" answer, while
        // one that omits the key entirely never claimed to be self-contained
        // on this axis. `opt_array` (not `unwrap_or_default`) is what lets the
        // two be told apart, the same distinction `declared` draws for
        // `projects` above.
        let docs_param = opt_array(p, "docs")?.cloned();
        self.docs_declared = docs_param.is_some();
        // #800(a): a payload `docs` array naming one non-empty source twice
        // would insert the first entry and merge the second onto it (D183),
        // so the document imports order-dependently and `docs_imported`
        // counts both — the same fault `memory.import` already refuses for
        // its own `docs` array, in the same words (D174). Checked over the
        // whole array before any doc is written.
        if let Some(rows) = &docs_param {
            let mut seen = HashSet::new();
            // #801(a): a second set of sources ALREADY reported, so a source
            // repeated three or more times pushes onto `twice` once instead
            // of `twice.contains()` scanning it on every further repeat —
            // linear in the payload instead of quadratic in its duplicates.
            let mut reported = HashSet::new();
            let mut twice: Vec<&str> = Vec::new();
            let sources = rows.iter().filter_map(|d| d.get("source")?.as_str());
            for src in sources.filter(|s| !s.is_empty()) {
                if !seen.insert(src) && reported.insert(src) {
                    twice.push(src);
                }
            }
            if !twice.is_empty() {
                return Err(ApiError::bad_request(format!(
                    "store.import names the same source more than once: {} — a source \
                     names one doc (D174), so send each file once",
                    twice.join(", ")
                )));
            }
        }
        if let Some(rows) = docs_param {
            for dv in &rows {
                self.import_doc(tx, dv, &doc_removals)?;
            }
        }
        Ok(())
    }

    fn import_doc(
        &mut self,
        tx: &rusqlite::Transaction,
        dv: &Value,
        doc_removals: &merge_removals::Ledger,
    ) -> Result<(), ApiError> {
        let doc = parse_import_doc(dv)?;
        // D183, before the `_rev` guard and before D174's refusal,
        // because neither one is about this case. Two machines that
        // each ran `tasqx memory import docs/` hold one file under one
        // `source` (D179) and two ids, because each store minted its
        // own — and D174 already says the source IS the doc's
        // identity, so the arriving row is that doc, not a second
        // holder of its source. It merges onto the stored row the way
        // D177's task takes a free number: the id this store addresses
        // the doc by is kept, the payload's is dropped, and the remap
        // carries every link and event that named it onto the survivor.
        //
        // The `_rev` guard cannot decide which copy is newer here: the
        // two counters were minted independently, on two stores that
        // never saw each other's writes, so a payload at `_rev` 99 says
        // nothing about a stored row at 3. `modified` is the one field
        // that means the same thing on both machines, so the later edit
        // carries the text — and a tie keeps the store's copy, which is
        // what makes importing the same document twice a no-op.
        // D197: a doc whose removal is the latest word on it, in
        // either log, is not written back.
        if self.merge
            && doc_removals
                .removal(&merge_removals::doc_keys(&doc.did, doc.source.as_deref()))
                .is_some()
        {
            self.gone.insert((NodeType::Memory, doc.did));
            return Ok(());
        }
        let held: Option<(String, String, Option<String>)> =
            match doc.source.as_deref().filter(|s| !s.is_empty()) {
                Some(s) => tx
                    .query_row(
                        // `source <> ''` restates the D174 index's
                        // predicate so the planner can use it.
                        "SELECT id, modified, project FROM docs \
                         WHERE source = ?1 AND source <> ''",
                        params![s],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?,
                None => None,
            };
        if let Some((kept_id, held_modified, held_project)) =
            held.filter(|(id, _, _)| *id != doc.did)
        {
            return self.merge_doc_onto_held(tx, &doc, kept_id, held_modified, held_project);
        }
        self.write_doc(tx, &doc)
    }

    fn merge_doc_onto_held(
        &mut self,
        tx: &rusqlite::Transaction,
        doc: &ImportedDoc,
        kept_id: String,
        held_modified: String,
        held_project: Option<String>,
    ) -> Result<(), ApiError> {
        let ImportedDoc {
            payload_id,
            did,
            title,
            body,
            source,
            modified,
            project,
            standing,
            search_body,
            ..
        } = doc;
        // D257: a source is one file's identity only inside one
        // project. Pre-D203 keys were bare (`README.md`), so two
        // projects' files share one; folding them would overwrite
        // the stored body and project with the other file's.
        if let (Some(a), Some(b)) = (&held_project, &project) {
            if a != b {
                let s = source.as_deref().unwrap_or_default();
                // D203 keys lead with the checkout directory, not
                // the project, so the remedy is the key the stored
                // doc's own file gets, when this machine has it.
                let origin: Option<String> = tx
                    .query_row(
                        "SELECT origin_path FROM docs WHERE id = ?1",
                        params![kept_id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                let remedy = match origin
                    .as_deref()
                    .map(std::path::Path::new)
                    // Outside a git work tree the key depends on
                    // this process's cwd, as in `rekey_target`.
                    .filter(|p| {
                        std::fs::canonicalize(p)
                            .is_ok_and(|c| crate::memory_doc::git_toplevel(&c).is_some())
                    }) {
                    Some(p) => format!(
                        "`tasqx memory update {kept_id} --source {}`",
                        crate::memory_doc::import_source(p)
                    ),
                    None => format!(
                        "run `tasqx memory refresh` on the machine that holds \
                         the file (it re-keys it), or `tasqx memory update \
                         {kept_id} --source <checkout dir>/{s}`"
                    ),
                };
                return Err(ApiError::conflict(format!(
                    "store.import: source {s:?} is held by doc {kept_id} (project \
                     {a}) and carried by doc {did} (project {b}) — two different \
                     files sharing one legacy key, which D183 will not fold. Give \
                     the stored one its own key and import again: {remedy}"
                )));
            }
        }
        // #800(b): the lookup above matched on `source`, not on
        // `did` — so `did` can itself already be a LIVE doc here,
        // under some other source, the destination's own second
        // identity for a different file. Merging it onto
        // `kept_id` would fold two files into one row and drop
        // whichever text lost the race, so this is refused
        // before anything moves.
        let did_is_live: bool = tx
            .query_row("SELECT 1 FROM docs WHERE id = ?1", params![did], |_| Ok(()))
            .optional()?
            .is_some();
        if did_is_live {
            let s = source.as_deref().unwrap_or_default();
            return Err(ApiError::conflict(format!(
                "store.import: doc {did} carries source {s:?}, which doc \
                 {kept_id} already holds, and {did} is itself a different doc \
                 here — two identities for one file cannot be merged (update \
                 one of them first)"
            )));
        }
        let took = if parse_ts(modified) > parse_ts(&held_modified) {
            // D143's rule for a text-changing write: the KEPT row's
            // own counter, one past where it stands, never the
            // payload's. `origin_*` is left alone — D180 says it
            // describes one machine's read of one file, and this
            // row was read on the other machine.
            tx.execute(
                "UPDATE docs SET title = ?2, body = ?3, search_body = ?4, \
                 project = ?5, standing = ?6, modified = ?7, rev = rev + 1 \
                 WHERE id = ?1",
                params![
                    kept_id,
                    title,
                    body,
                    search_body,
                    project,
                    standing,
                    modified
                ],
            )?;
            "payload"
        } else {
            "store"
        };
        self.docs_merged.push(json!({
            "source": source,
            "kept_id": kept_id,
            "dropped_id": payload_id,
            "took": took,
        }));
        // D181's seam, used for the first time: the payload's id is
        // not a row here, so a link or an event naming it has to be
        // re-pointed at the doc that kept the source.
        self.remap
            .insert((NodeType::Memory, did.clone()), kept_id.clone());
        insert_event(
            tx,
            Entity::Doc,
            &kept_id,
            "memory.add",
            &json!({ "title": title, "source": source, "via": "store.import" }),
        )?;
        self.docs_imported += 1;
        Ok(())
    }

    fn write_doc(&mut self, tx: &rusqlite::Transaction, doc: &ImportedDoc) -> Result<(), ApiError> {
        let &ImportedDoc {
            ref did,
            ref title,
            ref body,
            ref source,
            ref created,
            ref modified,
            ref project,
            rev,
            standing,
            ref origin_path,
            origin_mtime,
            origin_size,
            ref search_body,
            ..
        } = doc;
        // #84: the doc counterpart of the #177 guard above. An older
        // payload would rewind the doc's body and rev, reopening D143's
        // stale-`expected_rev` clobber; same or higher rev still passes (D12).
        let stored: Option<(i64, String)> = tx
            .query_row(
                "SELECT rev, modified FROM docs WHERE id = ?1",
                params![did],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((_, held_modified)) = stored.as_ref().filter(|_| self.merge) {
            // D243: on a merge the two `_rev`s were minted on stores
            // that never saw each other's writes, so neither the guard
            // nor the plain upsert below may decide; D183's rule does —
            // the later `modified` carries the text onto the row's own
            // counter (D143), and a tie or an older payload writes nothing.
            if parse_ts(modified) > parse_ts(held_modified) {
                tx.execute(
                    "UPDATE docs SET title = ?2, body = ?3, search_body = ?4, \
                     project = ?5, standing = ?6, modified = ?7, rev = rev + 1 \
                     WHERE id = ?1",
                    params![did, title, body, search_body, project, standing, modified],
                )?;
            }
        } else if let Some(held) = stored.map(|(r, _)| r).filter(|s| *s > rev) {
            return Err(ApiError::conflict(format!(
                "store.import: doc {did} carries _rev {rev}, but the store already \
                     holds it at _rev {held} — this payload is older than what is \
                     already here, and importing it would roll its title and body back \
                     to a stale copy (run `tasqx export` first for a merge target, or \
                     drop this doc from the payload)"
            )));
        } else {
            super::memory::refuse_source_held_elsewhere(tx, source.as_deref(), did)?;
            tx.execute(
                "INSERT INTO docs \
             (id, source, title, body, search_body, project, rev, standing, \
              created, modified, origin_path, origin_mtime, origin_size) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) \
             ON CONFLICT(id) DO UPDATE SET \
             source=excluded.source, title=excluded.title, body=excluded.body, \
             search_body=excluded.search_body, project=excluded.project, \
             rev=excluded.rev, standing=excluded.standing, \
             created=excluded.created, modified=excluded.modified, \
             origin_path=excluded.origin_path, origin_mtime=excluded.origin_mtime, \
             origin_size=excluded.origin_size",
                params![
                    did,
                    source,
                    title,
                    body,
                    search_body,
                    project,
                    rev,
                    standing,
                    created,
                    modified,
                    origin_path,
                    origin_mtime,
                    origin_size
                ],
            )?;
        }
        // D181: the identity today — the upsert keys on the doc's own
        // id — and stated through the table anyway, so #782's
        // source-merge has one place to say otherwise.
        self.remap
            .insert((NodeType::Memory, did.clone()), did.clone());
        insert_event(
            tx,
            Entity::Doc,
            did,
            "memory.add",
            &json!({ "title": title, "source": source, "via": "store.import" }),
        )?;
        self.docs_imported += 1;
        Ok(())
    }

    fn import_notes(&mut self, tx: &rusqlite::Transaction, p: &Value) -> Result<(), ApiError> {
        // D241: notes, optional so a document written before them still
        // imports. On a merge, a removal in either log that is the latest word
        // on a note deletes it here and keeps it from being written back.
        let note_removals = if self.merge {
            let log = union_log(
                Engine::stored_entity_events(tx, Entity::Note)?,
                payload_entity_events(p, Entity::Note),
            );
            let ledger = merge_removals::note_ledger(&log);
            super::notes::delete_removed_notes(tx, &ledger)?;
            ledger
        } else {
            merge_removals::Ledger::default()
        };
        (self.notes_imported, self.notes_renumbered) = match opt_array(p, "notes")? {
            Some(rows) => super::notes::import_notes(tx, rows, self.merge, &note_removals)?,
            None => (0, Vec::new()),
        };
        Ok(())
    }

    fn import_events(&mut self, tx: &rusqlite::Transaction, p: &Value) -> Result<(), ApiError> {
        // #176: the event log half of a restore, optional so a document
        // written before it existed still imports. Faithfully replays the
        // ORIGINAL rows — their own id, op and timestamp — which is what lets
        // a restored store answer `chart heatmap`/`chart throughput` the way
        // the original did instead of starting its history from today.
        // `INSERT OR IGNORE` keyed on the original `id`: re-importing a
        // document already replayed here is a no-op, the same rule every
        // other section in this method follows, and it is also what keeps
        // two stores that both replay one shared history from duplicating it.
        if let Some(rows) = opt_array(p, "events")?.cloned() {
            for ev in &rows {
                let ev = import_shape("", "event", ev)?;
                import_keys("", "event", ev, IMPORT_EVENT_KEYS)?;
                let eid = opt_str_nonempty(ev, "id")?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                let entity_raw = req_str(ev, "entity").map_err(|e| {
                    ApiError::bad_request(format!(
                        "{} — each imported event requires an `entity`",
                        e.message
                    ))
                })?;
                let entity = Entity::parse(&entity_raw).ok_or_else(|| {
                    ApiError::bad_request(format!(
                        "store.import: event {eid} has entity {entity_raw:?} — expected one of {}",
                        Entity::accepted()
                    ))
                })?;
                let entity_id = req_str(ev, "entity_id").map_err(|e| {
                    ApiError::bad_request(format!(
                        "{} — each imported event requires an `entity_id`",
                        e.message
                    ))
                })?;
                let op = req_str(ev, "op").map_err(|e| {
                    ApiError::bad_request(format!(
                        "{} — each imported event requires an `op`",
                        e.message
                    ))
                })?;
                let payload = ev.get("payload").cloned().unwrap_or(Value::Null);
                let ts = opt_str_nonempty(ev, "ts")?.unwrap_or_else(now);
                let actor = opt_str_nonempty(ev, "actor")?;
                if entity == Entity::Link {
                    self.link_events
                        .push((eid, entity_id, op, payload.to_string(), ts, actor));
                    continue;
                }
                // D183: a doc event naming an id this import merged away lands
                // under the doc that kept the source, the way a link event
                // passes through `link_remap` below. Nothing is staged for it:
                // the docs pass runs ABOVE this one, so the table already knows
                // where every doc in this document landed.
                let entity_id = match entity {
                    Entity::Doc => self
                        .remap
                        .get(&(NodeType::Memory, entity_id.clone()))
                        .cloned()
                        .unwrap_or(entity_id),
                    _ => entity_id,
                };
                let n = tx.execute(
                    "INSERT OR IGNORE INTO events (id, entity, entity_id, op, payload, ts, actor) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        eid,
                        entity.as_str(),
                        entity_id,
                        op,
                        payload.to_string(),
                        ts,
                        actor
                    ],
                )?;
                self.events_imported += n as i64;
                if entity == Entity::Task {
                    if n > 0 {
                        self.fresh_events.insert(eid.clone());
                    }
                    // D189: an `import` is bookkeeping `store.export` never
                    // carries, so a merge reads neither side's.
                    if op == "import" {
                        continue;
                    }
                    self.payload_task_events.entry(entity_id).or_default().push(
                        field_merge::LoggedEvent {
                            id: eid,
                            op,
                            payload,
                            ts,
                        },
                    );
                }
            }
        }
        Ok(())
    }

    fn import_task(
        &mut self,
        tx: &rusqlite::Transaction,
        tv: &Value,
        declared: Option<&[Value]>,
    ) -> Result<(String, i64), ApiError> {
        // Shape first, fields second: a non-object entry used to be
        // diagnosed by `req_str` as "missing required field: id", sending
        // the reader to hunt for a key in a value that cannot hold one.
        let tv = import_shape("", "task", tv)?;
        let ImportedTask {
            id,
            short_id,
            title,
            status,
            priority,
            project,
            now_ts,
            due,
            scheduled,
            wait,
            estimate,
            recurrence,
            budget_tokens,
            delivered_annotation_id,
            spawned_from,
            claimed_by,
            claim_expires,
            remind,
            created,
            modified,
            completed,
            rev,
            tracked_seconds,
            tracked_adjustment_seconds,
            active_since,
            urgency,
        } = self.parse_task(tx, tv, declared)?;
        let id = id.as_str();
        let short_id = self.resolve_short_id(tx, id, short_id)?;

        // #177: a task ALREADY in this store, at a HIGHER `_rev` than the
        // payload's, means the payload is a stale copy of this very task —
        // annotations, tags and dependency edges added since the export
        // was taken are about to be replaced wholesale by the
        // DELETE+reinsert every child table below uses, and the caller
        // finds out only by noticing they are gone afterwards. `_rev` is
        // exported on every task for exactly this comparison (D13's
        // `expected_rev` guard already trusts it as one) and nothing here
        // ever consulted it. Refused by name, the same shape the short_id
        // collision just above already gets; a payload at or ahead of the
        // stored rev still passes, which is what keeps re-importing a
        // store's own export (D12's round trip) a no-op rather than a
        // refusal.
        //
        // D185: `merge` skips it outright for this task, and `modified`
        // decides instead. The two counters were minted independently, on
        // stores that never saw each other's writes, so a payload at a
        // lower `_rev` is not a stale copy of this task but a different
        // count of a different history — D183's reasoning for a doc's
        // `rev`, one table over — and nothing is discarded either way,
        // because every child table below is a union on a merge.
        let stored = stored_rev_and_modified(tx, id)?;
        let merging = self.merge && stored.is_some();
        // D185's task-level comparison: `modified` is the one stamp both
        // machines mean the same thing by. A tie keeps the store's copy.
        // D189 narrowed it to a fallback — the scalars follow each field
        // group's own latest event below, and this decides only a group
        // neither log touched, a copy with no log at all, and (D185) a
        // note both stores hold under one id.
        let take_payload = match &stored {
            Some((_, held)) => parse_ts(&modified) > parse_ts(held),
            None => true,
        };
        let stored_rev = stored.as_ref().map(|(r, _)| *r);
        if let Some(stored) = stored_rev.filter(|_| !merging) {
            refuse_older_payload(id, rev, stored)?;
        }

        // Upsert by id.
        // Both timing columns are driven by the payload's STATUS, not
        // written blindly:
        //
        // `active_since` — an open interval belongs to an `active` task and
        // to no other. Importing a terminal status over a running task used
        // to leave the live anchor in place (the SET list omitted the
        // column), producing a `done` task with an open interval: a state no
        // sequence of API calls can reach, that `task.reopen` does not
        // clear, that `task.stop` refuses to touch, and that the active
        // sweep never sees because it selects `WHERE status='active'`.
        // COALESCE prefers the payload's anchor, falls back to the one
        // already stored (so re-importing a store's own export while a timer
        // runs is a no-op), and only then to now.
        //
        // `tracked_seconds` — COALESCE, never a plain bind: a legacy export
        // has no such key, and reading absent as zero would wipe the live
        // total on every merge-import.
        //
        // `tracked_adjustment_seconds` travels with the total it is part
        // of: absent beside a present `tracked_seconds` means the payload's
        // total carries no correction (0); absent beside an absent total
        // keeps what the store holds, as the total itself does.
        //
        // D185: on a merge the row already exists and the scalars follow
        // the later `modified`, so this statement runs only when the
        // PAYLOAD is that side; when the store is, nothing here is
        // touched at all and only the child unions below happen. The
        // `rev` it writes is `max(stored, payload) + 1` — one past
        // whichever counter was higher, so neither store's own
        // `expected_rev` guard (D13) reads the merge as a rewind.
        let rev_target = match stored_rev.filter(|_| merging) {
            Some(held) => held.max(rev).saturating_add(1),
            None => rev,
        };
        let children_before = if merging {
            Engine::child_row_count(tx, id)?
        } else {
            0
        };
        // D189: what the upsert below writes. Outside a merge, and for a
        // task new to this store, that is the payload's row, as it always
        // was. On a merge each field group is taken from the side whose
        // latest event touched it, and the tracked pair is counted from
        // the union of both logs plus the larger unexplained residual.
        let mut tw = TaskWrite {
            w: field_merge::Scalars(HashMap::from([
                ("title", json!(title)),
                ("status", json!(status)),
                ("priority", json!(priority)),
                ("project", json!(project)),
                ("due", json!(due)),
                ("scheduled", json!(scheduled)),
                ("wait", json!(wait)),
                ("estimate", json!(estimate)),
                ("recurrence", json!(recurrence)),
                ("remind", json!(remind)),
                ("completed", json!(completed)),
                (
                    "active_since",
                    json!(active_since.as_ref().filter(|_| status == "active")),
                ),
                ("budget_tokens", json!(budget_tokens)),
                ("delivered_annotation_id", json!(delivered_annotation_id)),
                ("spawned_from", json!(spawned_from)),
                ("claimed_by", json!(claimed_by)),
                ("claim_expires", json!(claim_expires)),
            ])),
            tracked: tracked_seconds,
            adjustment: tracked_adjustment_seconds,
            created: created.clone(),
            modified: modified.clone(),
            urgency,
            write: !merging || take_payload,
        };
        let outcome = if merging {
            Some(self.merge_task_scalars(
                tx,
                id,
                take_payload,
                now_ts,
                (&modified, tracked_seconds, tracked_adjustment_seconds),
                &mut tw,
            )?)
        } else {
            None
        };
        let write = tw.write;
        if write {
            upsert_task_row(tx, id, short_id, rev_target, &tw)?;
        }

        let (checks_updated, refs_updated, removals_applied) =
            self.import_task_children(tx, id, tv, merging, take_payload, now_ts)?;
        if let Some((took, from_payload, from_store, tracked_delta)) = outcome {
            // An upsert reports a row affected even when it rewrote the
            // same bytes, so "did this merge add anything" is counted from
            // the child rows themselves — plus the one change a count
            // cannot see, a check both stores held taking the payload's
            // state on its own `modified`. Pass 2 finishes the answer with
            // the edges it inserts.
            let changed = write
                || checks_updated
                || refs_updated
                || removals_applied
                || Engine::child_row_count(tx, id)? != children_before;
            self.merged.push(MergedTask {
                id: id.to_string(),
                took,
                from_payload,
                from_store,
                tracked_delta,
                rev_target,
                written: write,
                changed,
            });
        }
        Ok((id.to_string(), short_id))
    }

    fn import_task_children(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merging: bool,
        take_payload: bool,
        now_ts: Timestamp,
    ) -> Result<(bool, bool, bool), ApiError> {
        // D197: the child rows whose removal is the latest word on them
        // in the union of both logs — the events pass above already wrote
        // the payload's half into this store's.
        let removals = match merging {
            true => Some(merge_removals::task_ledger(&Engine::stored_task_events(
                tx,
                id,
                &HashSet::new(),
            )?)),
            false => None,
        };
        let removed = |key: String| {
            removals
                .as_ref()
                .is_some_and(|l| l.removal(&[key]).is_some())
        };

        // Replace tags — or union them, on a merge: a tag set is D3's
        // "already commutes" case, so both sides' labels stand.
        if !merging {
            tx.execute("DELETE FROM task_tags WHERE task_id = ?1", params![id])?;
        }
        for tg in import_field(
            "task",
            id,
            "tags",
            opt_str_array(tv, "tags").and_then(normalize_tags),
        )? {
            if !removed(merge_removals::tag_key(&tg)) {
                ensure_tag_link(tx, id, &tg)?;
            }
        }

        Engine::import_annotations(tx, id, tv, merging, take_payload, &removed)?;
        let checks_updated = Engine::import_checks(tx, id, tv, merging, now_ts, &removed)?;
        let refs_updated = super::git::import_refs(tx, id, tv, merging, now_ts)?;
        Engine::import_token_measurements(tx, id, tv, merging)?;

        // Edges are deferred to pass 2: a payload may list a target *after*
        // its dependent, and the FOREIGN KEY would reject it here. A merge
        // keeps the destination's own edges and lets the payload's join
        // them, the way its tags do — pass 2's `INSERT OR IGNORE` already
        // makes the union idempotent, and the cycle and self-dependency
        // guards there run on the union rather than on the payload alone.
        if !merging {
            tx.execute("DELETE FROM dependencies WHERE task_id = ?1", params![id])?;
        }
        let mut depends_on =
            import_field("task", id, "depends_on", opt_str_array(tv, "depends_on"))?;
        depends_on.retain(|d| !removed(merge_removals::dependency_key(d)));
        self.edges.push((id.to_string(), depends_on));
        let removals_applied = match &removals {
            Some(ledger) => Engine::apply_task_removals(tx, id, ledger, &mut self.gone)?,
            None => false,
        };
        Ok((checks_updated, refs_updated, removals_applied))
    }

    fn merge_task_scalars(
        &self,
        tx: &rusqlite::Transaction,
        id: &str,
        take_payload: bool,
        now_ts: Timestamp,
        payload: (&str, Option<i64>, Option<i64>),
        tw: &mut TaskWrite,
    ) -> Result<MergeOutcome, ApiError> {
        let (modified, tracked_seconds, tracked_adjustment_seconds) = payload;
        let TaskWrite {
            w,
            tracked: w_tracked,
            adjustment: w_adjustment,
            created: w_created,
            modified: w_modified,
            urgency: w_urgency,
            write,
        } = tw;
        let held = Engine::stored_scalars(tx, id)?;
        let store_events = Engine::stored_task_events(tx, id, &self.fresh_events)?;
        let payload_events: &[field_merge::LoggedEvent] = self
            .payload_task_events
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        // Only two logs that both hold the task's `add` are its
        // history. A legacy export, a hand-written document, or a
        // store the task reached through one (whose log is a lone
        // `import`) has nothing to read a field's last writer from,
        // so D185's whole-row rule stands.
        let per_field = field_merge::both_hold_the_add(&store_events, payload_events);
        let fallback = if take_payload {
            field_merge::Side::Payload
        } else {
            field_merge::Side::Store
        };
        let mut chosen = held.scalars.clone();
        let (mut from_payload, mut from_store) = (Vec::new(), Vec::new());
        for (group, fields) in field_merge::GROUPS {
            let side = if per_field {
                let tie = field_merge::tie_side(
                    &held.modified,
                    modified,
                    &fields
                        .iter()
                        .map(|f| held.scalars.get(f))
                        .collect::<Vec<_>>(),
                    &fields.iter().map(|f| w.get(f)).collect::<Vec<_>>(),
                );
                field_merge::group_winner(&store_events, payload_events, group, tie)
            } else {
                fallback
            };
            for f in *fields {
                if held.scalars.get(f) != w.get(f) {
                    match side {
                        field_merge::Side::Payload => from_payload.push(*f),
                        field_merge::Side::Store => from_store.push(*f),
                    }
                }
                if side == field_merge::Side::Payload {
                    chosen.0.insert(f, w.get(f).clone());
                }
            }
        }
        let payload_pair = (
            tracked_seconds.unwrap_or(0),
            tracked_adjustment_seconds.unwrap_or(0),
        );
        let (tracked_to, adjustment_to) = if per_field {
            // The timer each copy, and the merged row, keeps running:
            // an interval nobody closed is not banked when it is
            // that timer.
            let running = |row: &field_merge::Scalars| {
                (row.get("status") == "active")
                    .then(|| row.text("active_since"))
                    .flatten()
                    .and_then(|s| parse_ts(&s))
            };
            field_merge::merged_tracked(
                (held.tracked, held.adjustment),
                payload_pair,
                &store_events,
                payload_events,
                &field_merge::Running {
                    stored: running(&held.scalars),
                    payload: running(w),
                    merged: running(&chosen),
                },
            )
        } else if take_payload {
            // The upsert's own COALESCE rule, spelled out so the
            // report can say what moved.
            (
                tracked_seconds.unwrap_or(held.tracked),
                tracked_adjustment_seconds.unwrap_or(if tracked_seconds.is_none() {
                    held.adjustment
                } else {
                    0
                }),
            )
        } else {
            (held.tracked, held.adjustment)
        };
        if per_field {
            // `modified` is merged too — the later of the two — so
            // both directions leave the same stamp; a copy already
            // holding it and every merged value writes nothing.
            let later_stamp = parse_ts(modified) > parse_ts(&held.modified);
            *write = chosen != held.scalars
                || tracked_to != held.tracked
                || adjustment_to != held.adjustment
                || later_stamp;
            *w_urgency = urgency::score_at(
                chosen.text("priority").as_deref().and_then(Priority::parse),
                chosen.text("due").as_deref(),
                &held.created,
                now_ts,
            );
            *w = chosen;
            (*w_tracked, *w_adjustment) = (Some(tracked_to), Some(adjustment_to));
            *w_created = held.created;
            if !later_stamp {
                *w_modified = held.modified;
            }
        }
        // Which copy supplied the fields that differed: both is
        // `mixed`, and nothing differing names D185's side.
        let took = match (from_payload.is_empty(), from_store.is_empty()) {
            (false, true) => "payload",
            (true, false) => "store",
            (false, false) => "mixed",
            (true, true) if take_payload => "payload",
            (true, true) => "store",
        };
        Ok((
            took,
            from_payload,
            from_store,
            tracked_to.saturating_sub(held.tracked),
        ))
    }

    fn parse_task(
        &mut self,
        tx: &rusqlite::Transaction,
        tv: &Value,
        declared: Option<&[Value]>,
    ) -> Result<ImportedTask, ApiError> {
        let id = req_str(tv, "id").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — each imported task requires a string `id`",
                e.message
            ))
        })?;
        let id = id.as_str();
        // After `id`, so the error can name the task the caller must edit —
        // one bad field in a thousand-line export is useless without it.
        import_keys(&format!("task {id}, "), "task", tv, IMPORT_TASK_KEYS)?;
        // #180: a repeated primary `id` in one payload is the same fault
        // the short_id check above refuses one field over — two entries
        // claim to be the same task, and the upsert's `ON CONFLICT(id) DO
        // UPDATE` would otherwise apply both and silently keep only the
        // LAST, while `imported` still counted every entry it read rather
        // than every row it actually wrote. Checked here, before any of
        // this task's other fields are parsed, so a document with this
        // fault is refused without the wasted work of validating an entry
        // that could never be written anyway. `written` is a set, not a
        // scan of `edges`, so a 10k-task import pays one hash insert per
        // task rather than 10k² comparisons for a check that almost never
        // fires.
        if !self.written.insert(id.to_string()) {
            return Err(ApiError::conflict(format!(
                "store.import: task {id} appears more than once in this document's `tasks` \
                 array — one id addresses exactly one task, so this document cannot be \
                 restored anywhere"
            )));
        }
        let short_id = import_field("task", id, "short_id", req_i64(tv, "short_id"))?;
        // D17's rule where the value ENTERS: `short_id` is untrusted i64 and
        // the mint floor is `short_id + 1`, which panicked in debug and
        // wrapped in release at `i64::MAX` — leaving a floor of `i64::MIN`, so
        // the next `add` re-minted a live short_id and broke D4. The counter
        // starts at 1 and only advances, so anything outside 1..i64::MAX is a
        // value no minter could have produced. The floor itself is raised
        // once, above the whole payload, before the loop (D177); this is the
        // range check that makes that addition safe, kept HERE because only
        // here can the error name the task the caller must edit.
        if short_id < 1 || short_id.checked_add(1).is_none() {
            return Err(ApiError::bad_request(format!(
                "store.import: task {id} has short_id {short_id} — expected an integer \
                 from 1 to {}",
                i64::MAX - 1
            )));
        }
        // D35 + D16: `task.add` refuses an empty title through `req_str`, so
        // import does too. `title: ""` used to store a titleless task that
        // `add` cannot create and every listing renders as a blank row.
        let title = import_field("task", id, "title", req_str(tv, "title"))?;
        // Validated, not carried verbatim: an unrecognized status used to be
        // written to the row as-is and then laundered back to `pending` by
        // `map_task_row`, so a `done` task with a mis-cased status resurfaced
        // as open work while still carrying `completed`. Reject like D12 does
        // for a bad reference, and store the canonical spelling so the reader
        // never has to guess.
        let raw_status = import_field("task", id, "status", opt_str_nonempty(tv, "status"))?
            .unwrap_or_else(|| "pending".to_string());
        let raw_status = raw_status.as_str();
        let status = Status::parse(raw_status)
            .ok_or_else(|| {
                ApiError::bad_request(format!(
                    "store.import: task {id} has status {raw_status:?} — expected one of {}",
                    Status::ALL.map(Status::as_str).join(", ")
                ))
            })?
            .as_str();
        let priority = match import_field("task", id, "priority", opt_str_nonempty(tv, "priority"))?
        {
            Some(raw) => Some(Priority::parse(&raw).map(Priority::as_str).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "store.import: task {id} has priority {raw:?} — expected one of {}",
                    Priority::ALL.map(Priority::as_str).join(", ")
                ))
            })?),
            None => None,
        };
        // D35: D18's rule on the import path — `project: ""` used to become
        // NULL, the ghost-bucket state D18 exists to prevent.
        let project = import_field("task", id, "project", opt_str_nonempty(tv, "project"))?;
        self.ensure_task_project(tx, id, &project, declared)?;
        // The same gate the CLI, the JSON API and MCP pass, called on the
        // import payload itself rather than restated here: these four fields
        // used to be read raw into the INSERT, so `due whenever` entered a
        // store no reader downstream can compare, sort or render. Prefixing
        // the validator's own message is all the import layer adds — one
        // failing task out of a thousand-line export is useless without its
        // id and column.
        let now_ts = crate::clock::now();
        let due = import_field("task", id, "due", opt_when(tv, "due", now_ts))?;
        let scheduled = import_field("task", id, "scheduled", opt_when(tv, "scheduled", now_ts))?;
        let wait = import_field("task", id, "wait", opt_when(tv, "wait", now_ts))?;
        // The EXTRACTION is wrapped as well as the parse. These three read
        // their value outside `import_field`, so `estimate:""` was refused
        // by a message that never said which of a thousand exported tasks
        // held it, while `estimate:"3 fortnights"` — the same field, one
        // error path over — named it. Both doors now go through the wrapper
        // that exists for exactly this reason.
        let estimate = match import_field("task", id, "estimate", opt_str_nonempty(tv, "estimate"))?
        {
            Some(s) => Some(import_field(
                "task",
                id,
                "estimate",
                datetime::parse_duration(&s),
            )?),
            None => None,
        };
        // The last two fields D28 skipped, now through the SAME two parsers
        // `task.add` and `task.modify` already call — parse-then-normalize,
        // not a second spelling of the rule. Carried verbatim, these let a
        // payload write `remind:"sometime"` that `add` rejects, and then
        // re-export it to every downstream store (D16); unparseable, neither
        // field ever schedules, so the user is simply never reminded and
        // nothing says why. "Re-normalizing perturbs the round trip" was a
        // code comment, never a decision: normalization runs the same
        // functions that WROTE the stored form, so it is idempotent on
        // anything an export produced (D12 stays byte-identical).
        let recurrence =
            match import_field("task", id, "recurrence", opt_str_nonempty(tv, "recurrence"))? {
                Some(s) => Some(
                    import_field("task", id, "recurrence", recur::parse_rule(&s))
                        .map(|r| recur::rule_to_string(&r))?,
                ),
                None => None,
            };
        // `parse_remind` validates the SHAPE without collapsing it: an
        // offset stays the symbolic `-1h` that re-anchors when `due` moves,
        // and only the absolute branch resolves — exactly as on `add`.
        // D139. Absent on a legacy export, which is NULL — no threshold,
        // which is the same thing the store said before the column existed.
        let budget_tokens =
            match import_field("task", id, "budget_tokens", opt_i64(tv, "budget_tokens"))? {
                Some(n) if n < 0 => {
                    return Err(ApiError::bad_request(format!(
                        "task {id}: budget_tokens must be a non-negative integer"
                    )))
                }
                other => other,
            };
        // D165. Absent is NULL: no pin, and the card falls back to the
        // newest note, exactly as on a task completed before the pin.
        let delivered_annotation_id = import_field(
            "task",
            id,
            "delivered_annotation_id",
            opt_str_nonempty(tv, "delivered_annotation_id"),
        )?;
        let spawned_from = import_field(
            "task",
            id,
            "spawned_from",
            opt_str_nonempty(tv, "spawned_from"),
        )?;
        // D236: a claim is a pair, so half of one is refused.
        let claimed_by =
            import_field("task", id, "claimed_by", opt_str_nonempty(tv, "claimed_by"))?;
        let claim_expires = import_field(
            "task",
            id,
            "claim_expires",
            opt_when(tv, "claim_expires", now_ts),
        )?;
        if claimed_by.is_some() != claim_expires.is_some() {
            return Err(ApiError::bad_request(format!(
                "store.import: task {id}, claimed_by and claim_expires: a claim is a pair; \
                 send both, or neither"
            )));
        }
        let remind = match import_field("task", id, "remind", opt_str_nonempty(tv, "remind"))? {
            Some(s) => Some(
                import_field("task", id, "remind", remind::parse_remind(&s, now_ts))
                    .map(|r| remind::spec_to_string(&r))?,
            ),
            None => None,
        };
        // Through the SAME gate as due/scheduled/wait above, not a second
        // spelling of it. B2 closed those four and left these three, so
        // `"created":"not-a-date"` still imported with rc=0 and came back out
        // of the next export verbatim — and `created` feeds `urgency::score`
        // three lines down, so the garbage silently flattened the ranking
        // every list is sorted by. The store writes all six as RFC3339, which
        // `parse_when` short-circuits on, so D12's byte-identical round trip
        // is untouched.
        let created = import_field("task", id, "created", opt_when(tv, "created", now_ts))?
            .unwrap_or_else(now);
        let modified = import_field("task", id, "modified", opt_when(tv, "modified", now_ts))?
            .unwrap_or_else(now);
        let completed = import_field("task", id, "completed", opt_when(tv, "completed", now_ts))?;
        let rev = import_field("task", id, "_rev", opt_i64(tv, "_rev"))?.unwrap_or(1);
        // Stays `Option` all the way to the bind: absent is not zero. A
        // negative total is refused rather than stored, because it would
        // make `report.summary`'s `tracked_total` subtract time.
        let tracked_seconds = import_field(
            "task",
            id,
            "tracked_seconds",
            opt_i64(tv, "tracked_seconds").and_then(|v| match v {
                Some(n) if n < 0 => Err(ApiError::bad_request(format!(
                    "tracked_seconds must not be negative, got {n}"
                ))),
                other => Ok(other),
            }),
        )?;
        // D166: signed, since a correction goes either way.
        let tracked_adjustment_seconds = import_field(
            "task",
            id,
            "tracked_adjustment_seconds",
            opt_i64(tv, "tracked_adjustment_seconds"),
        )?;
        // Through the same date gate as created/modified/completed, so a
        // malformed anchor is named rather than stored.
        let active_since = import_field(
            "task",
            id,
            "active_since",
            opt_when(tv, "active_since", now_ts),
        )?;
        let urgency = urgency::score_at(
            priority.and_then(Priority::parse),
            due.as_deref(),
            &created,
            now_ts,
        );
        Ok(ImportedTask {
            id: id.to_string(),
            short_id,
            title,
            status,
            priority,
            project,
            now_ts,
            due,
            scheduled,
            wait,
            estimate,
            recurrence,
            budget_tokens,
            delivered_annotation_id,
            spawned_from,
            claimed_by,
            claim_expires,
            remind,
            created,
            modified,
            completed,
            rev,
            tracked_seconds,
            tracked_adjustment_seconds,
            active_since,
            urgency,
        })
    }

    fn ensure_task_project(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        project: &Option<String>,
        declared: Option<&[Value]>,
    ) -> Result<(), ApiError> {
        // D37 / N3b: D23 closed this for `task.add` and `task.modify` — "an
        // unknown --project exits 4 naming it, because a typo lost the task
        // silently" — and left import open, so a payload could mint a task in
        // a bucket no project surface has ever heard of. What "closed" means
        // depends on what the document claimed:
        //
        //   * It declared its projects → it is authoritative, and naming a
        //     project it did not define is an incoherent document. Refuse,
        //     naming the task and the value, exactly as D23 does at the other
        //     two doors. This is the only way a typo in a hand-edited export
        //     is ever caught.
        //   * It declared none (an older tasqx) → there is nothing to be
        //     incoherent WITH, and refusing would make every legacy export
        //     unrestorable. Infer the row instead, so the store still ends up
        //     coherent — the name the import accepted is a name `add`
        //     accepts — and report the mint, because a record the caller did
        //     not send is not something to write silently.
        //
        // Existence only, never archived state: an export legitimately holds
        // done work in a retired project (D22 puts a project out of rotation
        // for NEW work), and refusing to restore history is not what that
        // rule says.
        if let Some(name) = project {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE name = ?1)",
                params![name],
                |r| r.get(0),
            )?;
            if !exists {
                if declared.is_some() {
                    return Err(ApiError::bad_request(format!(
                        "store.import: task {id} names project {name:?}, which the payload's \
                         `projects` section does not define and the store does not have — \
                         add it to `projects`, or create it first with `tasqx init {name}`"
                    )));
                }
                let (row_id, _) = upsert_project(tx, name, None, false, &now(), None)?;
                insert_event(
                    tx,
                    Entity::Project,
                    &row_id,
                    "import",
                    &json!({ "name": name, "inferred": true }),
                )?;
                self.projects_created.push(name.clone());
            }
        }
        Ok(())
    }

    fn resolve_short_id(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        short_id: i64,
    ) -> Result<i64, ApiError> {
        // D4/D177: `short_id` is the handle the whole CLI addresses a task
        // by, and the column is NOT NULL UNIQUE — so a payload carrying a
        // number some OTHER task in this store already holds cannot be
        // written under it. The upsert keys on `id`, which never noticed, and
        // the raw UNIQUE violation came back through `From<rusqlite::Error>`
        // as `internal` / exit 1: the code §4 reserves for "internal bug;
        // safe to retry-report", with a message naming neither task. It was
        // then a `conflict` whose only remedy was a store nobody had —
        // merging two machines' stores, or restoring a filtered export on
        // top of live work, is the normal case, not a user error.
        //
        // So the arriving task keeps its id and takes a fresh number
        // instead, and the move is reported. Nothing keys on `short_id`:
        // dependencies, annotations, checks, links and events all key on the
        // id, so the only thing a move costs is what a human wrote down.
        //
        // A task this store ALREADY holds does not go through any of it: it
        // keeps the number it is addressed by HERE, whatever the document
        // says. That is the rule that makes importing one document twice a
        // no-op rather than a walk up the counter, and it is why the stored
        // number is read FIRST — with the row already present, the owner
        // query below would only ever find the payload's number held by some
        // third task, which is no collision at all.
        let stored_short_id: Option<i64> = tx
            .query_row(
                "SELECT short_id FROM tasks WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let short_id = match stored_short_id {
            Some(stored) => stored,
            // `.optional()`: no row is the normal case, and `query_row`
            // would otherwise raise `QueryReturnedNoRows`. The id is new
            // here, so any owner of the number is a DIFFERENT task.
            None => {
                let owner: Option<String> = tx
                    .query_row(
                        "SELECT id FROM tasks WHERE short_id = ?1",
                        params![short_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                match owner {
                    None => short_id,
                    // Whoever holds the number here — a task that was
                    // already in this store, or one an earlier row of this
                    // payload just wrote — the arriving task is new and the
                    // number is taken, so it moves. The OTHER fault, a
                    // document that hands one number to two tasks, was
                    // settled over the whole payload before this loop
                    // started (#796); by here there is nothing left to tell
                    // apart.
                    Some(_) => {
                        let minted = alloc_short_id(tx)?;
                        self.renumbered.push(json!({
                            "id": id,
                            "from": short_id,
                            "to": minted,
                        }));
                        minted
                    }
                }
            }
        };
        Ok(short_id)
    }

    fn wire_edges(&mut self, tx: &rusqlite::Transaction) -> Result<(), ApiError> {
        for (id, deps) in &self.edges {
            for d in deps {
                let d = d.as_str();
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
                    params![d],
                    |r| r.get(0),
                )?;
                if !exists {
                    return Err(ApiError::bad_request(format!(
                        "store.import: task {id} depends on {d}, which is neither in the \
                         payload nor in the store (export the dependency too, or drop the edge)"
                    )));
                }
                // Import is not a back door around the graph invariants that
                // `dependency.add` enforces. Without these two guards a payload
                // could mint a task blocked by itself, or a mutual cycle that
                // silently empties the working set — states the API itself calls
                // a conflict, and which re-export verbatim so the corruption
                // outlives the store that created it. The FOREIGN KEY above
                // constrains existence, not acyclicity.
                if d == id {
                    return Err(ApiError::conflict(format!(
                        "store.import: task {id} depends on itself — a task cannot depend on itself"
                    )));
                }
                // Same DFS `dependency.add` uses, on the transaction's own
                // write-locked snapshot: if the target already reaches the
                // dependent, this edge closes a cycle.
                if reaches(tx, d, id)? {
                    return Err(ApiError::conflict(format!(
                        "store.import: dependency would create a cycle: \
                         {d} already depends on {id}"
                    )));
                }
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) VALUES (?1,?2)",
                    params![id, d],
                )?;
                // D185: an edge the destination did not have is the one change
                // a merge can make after the task loop already asked itself
                // whether anything changed.
                if inserted > 0 {
                    if let Some(e) = self.merged.iter_mut().find(|m| &m.id == id) {
                        e.changed = true;
                    }
                }
            }
        }
        // D185: the deferred half of the `rev` bump. A merge that moved a
        // scalar already wrote `max(stored, payload) + 1` in the upsert above;
        // one that moved none did not write to `tasks` at all, so the counter
        // moves here — and only when the union actually brought something in,
        // which is what keeps merging one document twice a no-op rather than
        // a walk up the counter.
        for m in &self.merged {
            if !m.written && m.changed {
                tx.execute(
                    "UPDATE tasks SET rev = ?2 WHERE id = ?1",
                    params![m.id, m.rev_target],
                )?;
            }
        }
        Ok(())
    }

    fn import_links(
        &mut self,
        tx: &rusqlite::Transaction,
        p: &Value,
    ) -> Result<HashMap<String, String>, ApiError> {
        // D181: payload link id -> the stored row that edge actually landed on.
        // Its own table rather than an entry in `remap`, because a link is not
        // a [`NodeType`] — nothing links TO a link — and only the staged link
        // events below read it.
        let mut link_remap: HashMap<String, String> = HashMap::new();
        // Link ids this payload has already written, so an id repeated in one
        // document (#180's rule for `tasks`, at this door too) is refused
        // rather than applied twice by the upsert below — which keeps only the
        // LAST while `links_imported` counts both. Only the PAYLOAD's own
        // repeats: an id already in the STORE is a re-import, which the upsert
        // answers as the no-op every other section here answers it as.
        let mut seen_links: HashSet<String> = HashSet::new();
        // D197: the links whose removal is the latest word on them, over this
        // store's link events and the payload's staged ones, their memory
        // ends already on the rows the docs pass kept. The stored ones go
        // first, so the twin lookup below never lands on a row about to go.
        let link_removals = if self.merge {
            let staged = self
                .link_events
                .iter()
                .map(|(eid, entity_id, op, payload, ts, _)| {
                    let payload = remap_memory_ends(payload, &self.remap);
                    (
                        entity_id.clone(),
                        field_merge::LoggedEvent {
                            id: eid.clone(),
                            op: op.clone(),
                            payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
                            ts: ts.clone(),
                        },
                    )
                });
            let log = union_log(
                Engine::stored_entity_events(tx, Entity::Link)?,
                staged.collect(),
            );
            let ledger = merge_removals::link_ledger(&log);
            Engine::delete_removed_links(tx, &ledger)?;
            ledger
        } else {
            merge_removals::Ledger::default()
        };
        if let Some(rows) = opt_array(p, "links")?.cloned() {
            // #88's date gate for `created_at` below, on one instant for the
            // whole pass, as the task and doc passes read theirs.
            let now_ts = crate::clock::now();
            for lv in &rows {
                let lv = import_shape("", "link", lv)?;
                import_keys("", "link", lv, IMPORT_LINK_KEYS)?;
                let lid = opt_str_nonempty(lv, "id")?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                // Checked before this link's other fields are parsed, the order
                // the `tasks` pass checks its own duplicate in, and for its
                // reason: a document with this fault can never be restored
                // anywhere, so validating the rest of the entry is wasted work.
                if !seen_links.insert(lid.clone()) {
                    return Err(ApiError::conflict(format!(
                        "store.import: link {lid} appears more than once in this document's \
                         `links` array — one id addresses exactly one link, and the same \
                         payload cannot state two, so this document cannot be restored anywhere"
                    )));
                }
                let (from_ref, to_ref) = (req_str(lv, "from")?, req_str(lv, "to")?);
                // D197: an end a removal took on this merge — a doc, or an
                // annotation now a tombstone — takes the link with it, as
                // `memory.remove` cascades a doc's links.
                if self.merge
                    && [&from_ref, &to_ref]
                        .iter()
                        .any(|r| end_is_gone(r, &self.remap, &self.gone))
                {
                    continue;
                }
                let from = import_link_end(tx, &lid, "from", &from_ref, &self.remap)?;
                let to = import_link_end(tx, &lid, "to", &to_ref, &self.remap)?;
                // `link_add`'s invariant, restated here because import is not a
                // back door around it: an edge from a node to itself carries no
                // information and every traversal would have to special-case
                // it. Checked on the RESOLVED ends, so a payload naming one
                // node by two ids the remap folds together is caught too.
                if from == to {
                    return Err(ApiError::bad_request(format!(
                        "store.import: link {lid}: a node cannot link to itself ({})",
                        node_id(&from)
                    )));
                }
                // The closed vocabulary `link.add` enforces, on the same terms
                // every other import gate applies one (D16): carrying an
                // unknown relation verbatim would let one bad payload
                // re-export the corruption to every downstream store.
                let relation = req_str(lv, "relation")?;
                if !LINK_RELATIONS.contains(&relation.as_str()) {
                    return Err(ApiError::bad_request(format!(
                        "store.import: link {lid} has relation {relation:?} — expected one of {}",
                        LINK_RELATIONS.join(", ")
                    )));
                }
                // `link.add`'s rule, restated at this door and for its reason:
                // the caller's own JSON, stored verbatim, and a non-object
                // refused rather than wrapped.
                let metadata = match lv.get("metadata") {
                    None | Some(Value::Null) => None,
                    Some(v) if v.is_object() => Some(v.to_string()),
                    Some(other) => {
                        return Err(ApiError::bad_request(format!(
                            "store.import: link {lid}, metadata must be an object, but {} was \
                             given ({other})",
                            crate::params::type_of(other)
                        )))
                    }
                };
                // The date gate every other imported stamp passes (#88): a
                // `created_at` no reader can parse used to be written to the
                // column verbatim, so `link.list` handed it straight back as
                // garbage. `now()` only when the key is absent, which is what
                // lets a hand-written link omit it.
                let created = import_field(
                    "link",
                    &lid,
                    "created_at",
                    opt_when(lv, "created_at", now_ts),
                )?
                .unwrap_or_else(now);
                if self.merge
                    && link_removals
                        .removal(&merge_removals::link_keys(
                            &lid,
                            &node_id(&from),
                            &node_id(&to),
                            &relation,
                        ))
                        .is_some()
                {
                    continue;
                }

                // The table's OTHER uniqueness — (from, to, relation) — which
                // an `ON CONFLICT(id)` upsert cannot see: a payload stating an
                // edge this store already holds under a different id is
                // stating something already true, so the stored row stands and
                // the import counts it rather than raising the raw constraint
                // violation as `internal`. Idempotence for the same reason
                // `link.add` answers `created: false` instead of erroring.
                let twin: Option<String> = tx
                    .query_row(
                        "SELECT id FROM links WHERE from_type = ?1 AND from_id = ?2 \
                           AND to_type = ?3 AND to_id = ?4 AND relation = ?5",
                        params![from.0.as_str(), from.1, to.0.as_str(), to.1, relation],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(other) = twin.filter(|other| *other != lid) {
                    // The one link remap that is not the identity, and the
                    // reason the table exists: the payload's link EVENTS name
                    // the payload's id, and the row this import kept is the
                    // store's. Filed under the payload's id they would describe
                    // a link nobody here holds, so `event.list` on the kept row
                    // answered nothing about what the import brought.
                    link_remap.insert(lid, other);
                    self.links_imported += 1;
                    continue;
                }
                // ON CONFLICT DO UPDATE, never INSERT OR REPLACE: the rule the
                // annotations upsert above states in full. Nothing writes
                // `created_by` here, so re-importing a row leaves whatever the
                // store holds and a new one takes the column's `'user'`
                // default — the value `link.add` is the only writer of.
                tx.execute(
                    "INSERT INTO links \
                     (id, from_type, from_id, to_type, to_id, relation, metadata, created) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8) \
                     ON CONFLICT(id) DO UPDATE SET \
                     from_type=excluded.from_type, from_id=excluded.from_id, \
                     to_type=excluded.to_type, to_id=excluded.to_id, \
                     relation=excluded.relation, metadata=excluded.metadata, \
                     created=excluded.created",
                    params![
                        lid,
                        from.0.as_str(),
                        from.1,
                        to.0.as_str(),
                        to.1,
                        relation,
                        metadata,
                        created
                    ],
                )?;
                self.links_imported += 1;
            }
        }
        Ok(link_remap)
    }

    fn replay_link_events(
        &mut self,
        tx: &rusqlite::Transaction,
        link_remap: &HashMap<String, String>,
    ) -> Result<(), ApiError> {
        for (eid, entity_id, op, payload, ts, actor) in std::mem::take(&mut self.link_events) {
            let entity_id = link_remap.get(&entity_id).unwrap_or(&entity_id);
            // #800(c): `entity_id` above is the LINK's own remap; the event's
            // `payload` names its ends as free-standing `from`/`to` strings
            // that remap never touches. A doc end D183's merge folded away
            // still spells the dropped id there unless it is rewritten too.
            let payload = remap_memory_ends(&payload, &self.remap);
            let n = tx.execute(
                "INSERT OR IGNORE INTO events (id, entity, entity_id, op, payload, ts, actor) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    eid,
                    Entity::Link.as_str(),
                    entity_id,
                    op,
                    payload,
                    ts,
                    actor
                ],
            )?;
            self.events_imported += n as i64;
        }
        Ok(())
    }

    fn report(
        self,
        events_logged: i64,
        default_project: Option<String>,
        dry_run: bool,
        deduplicated: Vec<Value>,
    ) -> Value {
        // All ten always present: a machine consumer must be able to tell "no
        // projects in the document" from "this build does not report them", the
        // same reason `dropped_dependencies` and `default_cleared` are never
        // omitted.
        //
        // `docs_declared` is #179: `docs_imported: 0` alone cannot tell "the
        // document had an empty `docs` section" from "the document had none at
        // all", and a human surface rendering "0" only in the first case made
        // the two indistinguishable on the one command whose entire job is
        // telling the caller what came back. This is the same PRESENCE-vs-
        // absence distinction `declared` already draws for `projects` above.
        json!({
            "imported": self.imported,
            "projects_imported": self.projects_imported,
            "projects_created": self.projects_created,
            "docs_imported": self.docs_imported,
            "docs_declared": self.docs_declared,
            "events_imported": self.events_imported,
            "events_logged": events_logged,
            // D181: how many of the document's links this store now holds —
            // including one it already held under another id, which is the
            // same edge stated twice, not a second one.
            "links_imported": self.links_imported,
            "default_project": default_project,
            "renumbered": self.renumbered,
            // D190: every project this store already held that kept its own
            // description over the payload's. Always present, empty when
            // nothing was dropped — `renumbered`'s rule.
            "project_description_conflicts": self.project_description_conflicts,
            // D183: every doc that merged onto a row this store already held
            // under the same `source`, and which copy's text won.
            "docs_merged": self.docs_merged,
            // D241: how many notes the document carried in.
            "notes_imported": self.notes_imported,
            // D241: `{id, from, to}` per note whose short id another note here
            // held — the D177 rule, under its own key so `renumbered` stays
            // about tasks.
            "notes_renumbered": self.notes_renumbered,
            // D185: every task this store already held that `merge` unioned
            // rather than replaced. Always present, empty when `merge` was not
            // asked for or the document carried nothing this store had seen.
            // D189: which side each differing field came from, and how far
            // the tracked total moved.
            "merged": self
                    .merged
                .iter()
                .map(|m| json!({
                    "id": m.id,
                    "took": m.took,
                    "from_payload": m.from_payload,
                    "from_store": m.from_store,
                    "tracked_delta_seconds": m.tracked_delta,
                }))
                .collect::<Vec<Value>>(),
            // D184: always present, false on a real run — the same rule every
            // other additive result field in this answer already follows.
            "dry_run": dry_run,
            // D191: every recurrence occurrence folded into an older copy of
            // itself. Always present, empty when nothing was folded.
            "deduplicated": deduplicated,
        })
    }
}

fn parse_import_doc(dv: &Value) -> Result<ImportedDoc, ApiError> {
    let dv = import_shape("", "doc", dv)?;
    import_keys("", "doc", dv, IMPORT_DOC_KEYS)?;
    // #801(b): whether the PAYLOAD named an id, kept apart from
    // `did` (which always holds one, minted here when it did
    // not) — a merge below reports `dropped_id` from this, not
    // from `did`, so a doc without an id reports `null` rather
    // than a mint that D184's rollback then discards, which is
    // what let a dry run and the real run disagree.
    let payload_id = opt_str_nonempty(dv, "id")?;
    let did = payload_id
        .clone()
        .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
    let title = req_str(dv, "title").map_err(|e| {
        ApiError::bad_request(format!(
            "{} — each imported doc requires a `title`",
            e.message
        ))
    })?;
    let body = req_str(dv, "body").map_err(|e| {
        ApiError::bad_request(format!(
            "{} — each imported doc requires a `body`",
            e.message
        ))
    })?;
    let source = opt_str_nonempty(dv, "source")?;
    // #88: the task branch's date gate, so a foreign stamp lands in
    // canonical form for D144's sort; RFC3339 short-circuits (D12).
    let now_ts = crate::clock::now();
    let created =
        import_field("doc", &did, "created", opt_when(dv, "created", now_ts))?.unwrap_or_else(now);
    let modified = import_field("doc", &did, "modified", opt_when(dv, "modified", now_ts))?
        .unwrap_or_else(now);
    // #134/#135: additive, so a legacy export (or hand-written
    // import) carrying neither key still imports — an unscoped
    // doc at rev 0, exactly what a fresh `memory.add` would mint.
    let project = opt_str_nonempty(dv, "project")?;
    let rev = opt_i64(dv, "_rev")?.unwrap_or(0);
    // #101: additive on the same terms — an export written before
    // the flag existed carries no `standing` key, and its docs
    // restore as ordinary memory rather than as standing orders
    // nobody issued.
    let standing = opt_bool(dv, "standing")?.unwrap_or(false);
    // #788/D180: additive again — a legacy export carries no
    // origin, and its docs restore with none rather than with one
    // invented for them.
    let origin_path = opt_str_nonempty(dv, "origin_path")?;
    let origin_mtime = opt_i64(dv, "origin_mtime")?;
    let origin_size = opt_i64(dv, "origin_size")?;
    // D135: `search_body` is derived, never carried by the export
    // itself (it is not part of the exported doc shape) — always
    // recomputed here from the imported `body`, the same way
    // `memory.add`/`memory.import` compute it at their own write
    // doors, so a restored store's index matches its content.
    let search_body = crate::frontmatter::flatten(&body).into_owned();
    Ok(ImportedDoc {
        payload_id,
        did,
        title,
        body,
        source,
        created,
        modified,
        project,
        rev,
        standing,
        origin_path,
        origin_mtime,
        origin_size,
        search_body,
    })
}

fn upsert_task_row(
    tx: &rusqlite::Transaction,
    id: &str,
    short_id: i64,
    rev_target: i64,
    tw: &TaskWrite,
) -> Result<(), ApiError> {
    let TaskWrite {
        w,
        tracked: w_tracked,
        adjustment: w_adjustment,
        created: w_created,
        modified: w_modified,
        urgency: w_urgency,
        ..
    } = tw;
    tx.execute(
        "INSERT INTO tasks (id, short_id, title, status, priority, project, due, \
     scheduled, wait, estimate, recurrence, urgency, active_since, tracked_seconds, \
     rev, created, modified, completed, remind, budget_tokens, \
     delivered_annotation_id, tracked_adjustment_seconds, spawned_from, \
     claimed_by, claim_expires) \
     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12, \
     CASE WHEN ?4 = 'active' THEN COALESCE(?18,?19) ELSE NULL END, \
     COALESCE(?20,0),?13,?14,?15,?16,?17,?21,?22,COALESCE(?23,0),?24,?25,?26) \
     ON CONFLICT(id) DO UPDATE SET \
     title=?3, status=?4, priority=?5, project=?6, due=?7, \
     scheduled=?8, wait=?9, estimate=?10, recurrence=?11, urgency=?12, \
     active_since = CASE WHEN ?4 = 'active' \
     THEN COALESCE(?18, active_since, ?19) ELSE NULL END, \
     tracked_seconds = COALESCE(?20, tracked_seconds), \
     rev=?13, created=?14, modified=?15, completed=?16, remind=?17, \
     budget_tokens=?21, delivered_annotation_id=?22, \
     tracked_adjustment_seconds = COALESCE(?23, \
     CASE WHEN ?20 IS NULL THEN tracked_adjustment_seconds ELSE 0 END), \
     spawned_from=?24, claimed_by=?25, claim_expires=?26",
        params![
            id,
            short_id,
            w.text("title"),
            w.text("status"),
            w.text("priority"),
            w.text("project"),
            w.text("due"),
            w.text("scheduled"),
            w.text("wait"),
            w.text("estimate"),
            w.text("recurrence"),
            w_urgency,
            rev_target,
            w_created,
            w_modified,
            w.text("completed"),
            w.text("remind"),
            w.text("active_since"),
            now(),
            w_tracked,
            w.int("budget_tokens"),
            w.text("delivered_annotation_id"),
            w_adjustment,
            w.text("spawned_from"),
            w.text("claimed_by"),
            w.text("claim_expires")
        ],
    )?;
    Ok(())
}

fn preflight_tasks(tx: &rusqlite::Transaction, tasks: &[Value]) -> Result<(), ApiError> {
    // D177: the mint floor is raised above the WHOLE payload before a single
    // task is written, because a renumbered task mints from the same counter
    // and a number a LATER row in this document still claims would only move
    // the collision one row down — and renumber a task that had no conflict
    // at all. `bump_short_id_floor` never lowers the counter, so a payload
    // below it changes nothing. A number outside the mintable range is
    // skipped here and refused by name, with the task that carries it, in
    // the loop below; `checked_add` for the reason `alloc_short_id` has one.
    //
    // #796: the same pass answers the other whole-document question, for
    // the same reason it has to be asked before the first row lands. Two
    // payload tasks claiming one number is an incoherent DOCUMENT, not a
    // collision to renumber, and it is a property of the payload alone —
    // deciding it inside the loop, from the ids already written, made the
    // answer depend on the row order and on what the destination happened
    // to hold: a new task carrying the number a KNOWN task was renumbered
    // to here was refused as a same-payload duplicate one way round and
    // renumbered the other, while two new tasks both claiming a number the
    // destination holds were both quietly renumbered and accepted.
    let mut claims: HashMap<i64, String> = HashMap::new();
    let mut floor: Option<i64> = None;
    for tv in tasks {
        // Unreadable values are skipped, not diagnosed: `import_shape` and
        // the typed reads in the loop below refuse them by name, with the
        // task that carries them.
        let Ok(Some(short_id)) = opt_i64(tv, "short_id") else {
            continue;
        };
        floor = floor.max(Some(short_id));
        let Ok(Some(id)) = opt_str(tv, "id") else {
            continue;
        };
        // Keyed on the id, so a payload that repeats one task verbatim is
        // left to the `written` check below, which names that fault.
        let claimed = claims.entry(short_id).or_insert_with(|| id.clone());
        if *claimed != id {
            return Err(ApiError::conflict(format!(
                "store.import: task {id} carries short_id {short_id}, which task {claimed} \
                     in the same payload already claims — one short_id addresses exactly one \
                     task, so this document cannot be restored anywhere"
            )));
        }
    }
    if let Some(above) = floor.and_then(|n| n.checked_add(1)) {
        bump_short_id_floor(tx, above)?;
    }
    // #803: same pass, same reason — an annotation or check id claimed by
    // a task other than its actual owner is a property of the payload
    // against the store as it stood before this call, not something the
    // write loop below should discover task by task.
    preflight_child_claims(tx, tasks, "annotations", "annotation")?;
    preflight_child_claims(tx, tasks, "checks", "check")?;
    Ok(())
}

fn import_default_project(
    tx: &rusqlite::Transaction,
    want_default: Option<String>,
) -> Result<Option<String>, ApiError> {
    let standing = get_config(tx, DEFAULT_PROJECT_KEY)?;
    if let Some(name) = &want_default {
        let row: Option<i64> = tx
            .query_row(
                "SELECT archived FROM projects WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        match row {
            None => {
                return Err(ApiError::bad_request(format!(
                    "store.import: `default_project` names {name:?}, which the payload's \
                     `projects` section does not define and the store does not have"
                )))
            }
            // D22: archived is out of rotation, so a default aimed at one is
            // a state no live sequence of calls can reach and the D23
            // open-time repair would undo on the next open anyway.
            Some(a) if a != 0 => {
                return Err(ApiError::bad_request(format!(
                    "store.import: `default_project` names {name:?}, which is archived \
                     (an archived project cannot be the default)"
                )))
            }
            Some(_) => {}
        }
        if standing.is_none() {
            set_config(tx, DEFAULT_PROJECT_KEY, name)?;
        }
    }
    let default_project = standing.or_else(|| want_default.clone());
    Ok(default_project)
}

/// D185/D189: one task this store already held that `merge` folded in.
struct MergedTask {
    id: String,
    /// `payload`, `store` or `mixed`: which copy supplied the fields that
    /// differed. With none differing, the side D185's `modified` favoured.
    took: &'static str,
    /// The scalar columns that differed and were taken from each side.
    from_payload: Vec<&'static str>,
    from_store: Vec<&'static str>,
    /// Merged tracked total minus the stored one, in seconds.
    tracked_delta: i64,
    /// `max(stored, payload) + 1`, written when anything changed.
    rev_target: i64,
    /// The upsert ran, so `rev_target` is already on the row.
    written: bool,
    changed: bool,
}

/// D189: the stored copy of a known task, in the shape [`field_merge`]
/// compares against the payload's.
struct HeldRow {
    scalars: field_merge::Scalars,
    tracked: i64,
    adjustment: i64,
    created: String,
    modified: String,
}

impl Engine {
    /// The row `store.import` is about to merge onto, read inside its own
    /// transaction.
    fn stored_scalars(tx: &rusqlite::Transaction, id: &str) -> Result<HeldRow, ApiError> {
        const COLS: [&str; 17] = [
            "title",
            "status",
            "priority",
            "project",
            "due",
            "scheduled",
            "wait",
            "estimate",
            "recurrence",
            "remind",
            "completed",
            "active_since",
            "budget_tokens",
            "delivered_annotation_id",
            "spawned_from",
            "claimed_by",
            "claim_expires",
        ];
        let sql = format!(
            "SELECT {}, tracked_seconds, tracked_adjustment_seconds, created, modified \
             FROM tasks WHERE id = ?1",
            COLS.join(", ")
        );
        Ok(tx.query_row(&sql, params![id], |r| {
            let mut scalars = HashMap::new();
            for (i, col) in COLS.iter().enumerate() {
                let v = match r.get::<_, SqlValue>(i)? {
                    SqlValue::Integer(n) => json!(n),
                    SqlValue::Text(s) => json!(s),
                    _ => Value::Null,
                };
                scalars.insert(*col, v);
            }
            Ok(HeldRow {
                scalars: field_merge::Scalars(scalars),
                tracked: r.get(COLS.len())?,
                adjustment: r.get(COLS.len() + 1)?,
                created: r.get(COLS.len() + 2)?,
                modified: r.get(COLS.len() + 3)?,
            })
        })?)
    }

    /// This store's own log for task `id`: every task event except the ones
    /// this import just added (`fresh`), which belong to the payload's side,
    /// and its `import` events, which `store.export` never carries — so the
    /// store's log reads exactly as the other machine will read it, and the
    /// two directions of a merge see the same two logs.
    fn stored_task_events(
        tx: &rusqlite::Transaction,
        id: &str,
        fresh: &HashSet<String>,
    ) -> Result<Vec<field_merge::LoggedEvent>, ApiError> {
        let mut stmt = tx.prepare(
            "SELECT id, op, payload, ts FROM events \
             WHERE entity = 'task' AND entity_id = ?1 AND op <> 'import'",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(field_merge::LoggedEvent {
                id: r.get(0)?,
                op: r.get(1)?,
                payload: r
                    .get::<_, Option<String>>(2)?
                    .and_then(|p| serde_json::from_str(&p).ok())
                    .unwrap_or(Value::Null),
                ts: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for ev in rows {
            let ev = ev?;
            if !fresh.contains(&ev.id) {
                out.push(ev);
            }
        }
        Ok(out)
    }

    /// D197: every `entity` event this store holds, as `(entity_id, event)`.
    fn stored_entity_events(
        tx: &rusqlite::Transaction,
        entity: Entity,
    ) -> Result<Vec<(String, field_merge::LoggedEvent)>, ApiError> {
        let mut stmt =
            tx.prepare("SELECT id, entity_id, op, payload, ts FROM events WHERE entity = ?1")?;
        let rows = stmt.query_map(params![entity.as_str()], |r| {
            Ok((
                r.get::<_, String>(1)?,
                field_merge::LoggedEvent {
                    id: r.get(0)?,
                    op: r.get(2)?,
                    payload: r
                        .get::<_, Option<String>>(3)?
                        .and_then(|p| serde_json::from_str(&p).ok())
                        .unwrap_or(Value::Null),
                    ts: r.get(4)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// D197: delete every stored doc whose removal is the latest word on it
    /// in `ledger`, through `memory.remove`'s own write, and answer the nodes
    /// that went.
    fn delete_removed_docs(
        tx: &rusqlite::Transaction,
        ledger: &merge_removals::Ledger,
    ) -> Result<Vec<(NodeType, String)>, ApiError> {
        let mut candidates: HashSet<(String, Option<String>)> = HashSet::new();
        for (sql, named) in [
            (
                "SELECT id, source FROM docs WHERE id = ?1",
                ledger.removed_under("doc:").collect::<Vec<_>>(),
            ),
            (
                "SELECT id, source FROM docs WHERE source = ?1 AND source <> ''",
                ledger.removed_under("source:").collect(),
            ),
        ] {
            for key in named {
                let row = tx
                    .query_row(sql, params![key], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                candidates.extend(row);
            }
        }
        let mut gone = Vec::new();
        for (id, source) in candidates {
            let keys = merge_removals::doc_keys(&id, source.as_deref());
            if ledger.removal(&keys).is_some() && super::memory::delete_doc(tx, &id)? {
                gone.push((NodeType::Memory, id));
            }
        }
        Ok(gone)
    }

    /// D197: delete every stored link whose removal is the latest word on it
    /// in `ledger`, found by its id or by its edge.
    fn delete_removed_links(
        tx: &rusqlite::Transaction,
        ledger: &merge_removals::Ledger,
    ) -> Result<(), ApiError> {
        const EDGE: &str = "SELECT id, from_type || ':' || from_id, to_type || ':' || to_id, \
                            relation FROM links";
        let row = |r: &rusqlite::Row| -> rusqlite::Result<(String, String, String, String)> {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        };
        let mut candidates = HashSet::new();
        for id in ledger.removed_under("link:") {
            candidates.extend(
                tx.query_row(&format!("{EDGE} WHERE id = ?1"), params![id], row)
                    .optional()?,
            );
        }
        for edge in ledger.removed_under("edge:") {
            let Some((from, to, relation)) = merge_removals::split_edge(edge) else {
                continue;
            };
            candidates.extend(
                tx.query_row(
                    &format!(
                        "{EDGE} WHERE from_type || ':' || from_id = ?1 \
                         AND to_type || ':' || to_id = ?2 AND relation = ?3"
                    ),
                    params![from, to, relation],
                    row,
                )
                .optional()?,
            );
        }
        for (id, from, to, relation) in candidates {
            let keys = merge_removals::link_keys(&id, &from, &to, &relation);
            if ledger.removal(&keys).is_some() {
                tx.execute("DELETE FROM links WHERE id = ?1", params![id])?;
            }
        }
        Ok(())
    }

    /// D197: apply to task `id`'s stored child rows every removal that is the
    /// latest word on its row in `ledger` — a tag, a check or a dependency
    /// edge is deleted, and an annotation takes D113's scrub, its tombstone
    /// stamped with the removal's own `ts`. Every removed annotation joins
    /// `gone`. Answers whether a row changed, which moves the task's `rev`.
    fn apply_task_removals(
        tx: &rusqlite::Transaction,
        id: &str,
        ledger: &merge_removals::Ledger,
        gone: &mut HashSet<(NodeType, String)>,
    ) -> Result<bool, ApiError> {
        let mut changed = false;
        let stands = |key: String| ledger.removal(&[key]).is_some();
        for tag in ledger.removed_under("tag:") {
            if stands(merge_removals::tag_key(tag)) {
                changed |= tx.execute(
                    "DELETE FROM task_tags WHERE task_id = ?1 \
                     AND tag_id = (SELECT id FROM tags WHERE name = ?2)",
                    params![id, tag],
                )? > 0;
            }
        }
        for check in ledger.removed_under("check:") {
            if stands(merge_removals::check_key(check)) {
                changed |= tx.execute(
                    "DELETE FROM checks WHERE id = ?1 AND task_id = ?2",
                    params![check, id],
                )? > 0;
            }
        }
        for dep in ledger.removed_under("dependency:") {
            if stands(merge_removals::dependency_key(dep)) {
                changed |= tx.execute(
                    "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
                    params![id, dep],
                )? > 0;
            }
        }
        for note in ledger.removed_under("annotation:") {
            let key = merge_removals::annotation_key(note);
            let Some(ts) = ledger.removal(&[key]) else {
                continue;
            };
            gone.insert((NodeType::Annotation, note.to_string()));
            let live: Option<bool> = tx
                .query_row(
                    "SELECT removed IS NULL FROM annotations WHERE id = ?1 AND task_id = ?2",
                    params![note, id],
                    |r| r.get(0),
                )
                .optional()?;
            // A tombstone already here is scrubbed again all the same: the
            // events pass may just have written an older copy's `add` or
            // `update` carrying the text.
            if let Some(live) = live {
                super::relationships::scrub_annotation(tx, note, ts)?;
                changed |= live;
            }
        }
        Ok(changed)
    }
}

/// D197: the payload's `entity` events as `(entity_id, event)`, read
/// tolerantly — the events pass refuses a malformed one by name, in the same
/// transaction, so one skipped here never reaches a commit.
fn payload_entity_events(p: &Value, entity: Entity) -> Vec<(String, field_merge::LoggedEvent)> {
    let text = |ev: &Value, key: &str| ev[key].as_str().map(str::to_string);
    p["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|ev| ev["entity"] == entity.as_str())
        .filter_map(|ev| {
            Some((
                text(ev, "entity_id")?,
                field_merge::LoggedEvent {
                    id: text(ev, "id")?,
                    op: text(ev, "op")?,
                    payload: ev["payload"].clone(),
                    ts: text(ev, "ts")?,
                },
            ))
        })
        .collect()
}

/// D197: the union of two logs, one row per event id, the store's copy
/// first — the rule the events pass's `INSERT OR IGNORE` applies.
fn union_log(
    store: Vec<(String, field_merge::LoggedEvent)>,
    payload: Vec<(String, field_merge::LoggedEvent)>,
) -> Vec<(String, field_merge::LoggedEvent)> {
    let mut seen: HashSet<String> = store.iter().map(|(_, e)| e.id.clone()).collect();
    let mut out = store;
    out.extend(
        payload
            .into_iter()
            .filter(|(_, e)| seen.insert(e.id.clone())),
    );
    out
}

/// D197: whether a link end names a node a removal took on this merge,
/// after the remap the docs and projects passes built.
fn end_is_gone(
    reference: &str,
    remap: &HashMap<(NodeType, String), String>,
    gone: &HashSet<(NodeType, String)>,
) -> bool {
    let Some((ty, id)) = reference
        .split_once(':')
        .and_then(|(ty, id)| Some((NodeType::parse(ty)?, id.to_string())))
    else {
        return false;
    };
    let id = remap.get(&(ty, id.clone())).cloned().unwrap_or(id);
    gone.contains(&(ty, id))
}

/// The `_rev` and `modified` of the task row already stored under `id`.
fn stored_rev_and_modified(
    tx: &rusqlite::Transaction,
    id: &str,
) -> Result<Option<(i64, String)>, ApiError> {
    Ok(tx
        .query_row(
            "SELECT rev, modified FROM tasks WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Refuse a replacing import of a task whose payload `_rev` is older than
/// the stored one: it would discard every child row added since.
fn refuse_older_payload(id: &str, rev: i64, stored: i64) -> Result<(), ApiError> {
    if stored > rev {
        return Err(ApiError::conflict(format!(
            "store.import: task {id} carries _rev {rev}, but the store already holds \
             it at _rev {stored} — this payload is older than what is already here, \
             and importing it would discard every annotation, tag and dependency \
             edge added since (run `tasqx export` first for a merge target, or drop \
             this task from the payload)"
        )));
    }
    Ok(())
}

/// `include_unscoped` (D171), refused on an unfiltered export, where there is
/// no scope for it to widen from.
fn include_unscoped_param(p: &Value, filter: &Filter) -> Result<bool, ApiError> {
    // D171: widen a scoped export back to docs/projects with no project at
    // all. Refused, not silently ignored, on an UNFILTERED export — the
    // same "a value that changes nothing is refused" rule `memory.search`
    // already applies to its own `include_unscoped`: there is no scope
    // there to widen FROM, the whole store comes back either way, and a
    // caller who sent this believes a scope is being applied.
    let include_unscoped = opt_bool(p, "include_unscoped")?.unwrap_or(false);
    if include_unscoped && filter.is_unfiltered() {
        return Err(ApiError::bad_request(
            "`include_unscoped` widens a filtered export's docs/projects to ones that \
             carry no project — an unfiltered export already carries all of them, so \
             it needs a filter to widen from",
        ));
    }
    Ok(include_unscoped)
}

/// The projects a filtered export needs (D171): every project its filter
/// names and every project a selected task references. `None` on an
/// unfiltered export, which carries every project.
fn needed_projects<'a>(
    filter: &'a Filter,
    selected: &'a [TaskSnapshot],
) -> Option<HashSet<&'a str>> {
    if filter.is_unfiltered() {
        None
    } else {
        let mut set: HashSet<&str> = filter.project_names().into_iter().collect();
        for snapshot in selected {
            if let Some(name) = snapshot.task.project.as_deref() {
                set.insert(name);
            }
        }
        Some(set)
    }
}

/// The ids, per node kind, that an export carries (D181): what both ends of
/// a link are checked against. A selected task's live annotations count.
fn carried_nodes<'a>(
    present: &HashSet<&'a str>,
    doc_ids: &HashSet<&'a str>,
    project_ids: &HashSet<&'a str>,
    selected: &'a [TaskSnapshot],
) -> HashSet<(NodeType, &'a str)> {
    let mut carried: HashSet<(NodeType, &str)> = HashSet::new();
    carried.extend(present.iter().map(|id| (NodeType::Task, *id)));
    carried.extend(doc_ids.iter().map(|id| (NodeType::Memory, *id)));
    carried.extend(project_ids.iter().map(|id| (NodeType::Project, *id)));
    for snapshot in selected {
        carried.extend(
            snapshot
                .annotations
                .iter()
                .filter_map(|a| a["id"].as_str())
                .map(|id| (NodeType::Annotation, id)),
        );
    }
    carried
}

/// What decides whether a doc's, link's or note's removal travels in a
/// (possibly filtered) export (D197): the row is gone from this store, and it
/// was in the export's scope — the leak rule D171 and D181 set.
struct RemovalScope<'a> {
    live_docs: HashSet<String>,
    live_links: HashSet<String>,
    live_notes: HashSet<String>,
    needed_projects: Option<&'a HashSet<&'a str>>,
    include_unscoped: bool,
    carried: &'a HashSet<(NodeType, &'a str)>,
}

impl RemovalScope<'_> {
    fn travels(&self, entity: Entity, entity_id: &str, payload: &Value) -> bool {
        match entity {
            Entity::Doc => {
                !self.live_docs.contains(entity_id)
                    && doc_in_scope(
                        self.needed_projects,
                        self.include_unscoped,
                        payload["project"].as_str(),
                    )
            }
            Entity::Link => {
                let carries = |end: &Value| {
                    end.as_str()
                        .and_then(|e| e.split_once(':'))
                        .and_then(|(ty, id)| Some((NodeType::parse(ty)?, id)))
                        .is_some_and(|node| self.carried.contains(&node))
                };
                !self.live_links.contains(entity_id)
                    && (self.needed_projects.is_none()
                        || (carries(&payload["from"]) && carries(&payload["to"])))
            }
            Entity::Note => {
                !self.live_notes.contains(entity_id)
                    && doc_in_scope(
                        self.needed_projects,
                        self.include_unscoped,
                        payload["project"].as_str(),
                    )
            }
            _ => false,
        }
    }
}

/// Whether a doc in `project` belongs in an export scoped to `needed`
/// (D171): every doc when unfiltered, a scoped doc when its project is
/// needed, and an unscoped one only when `include_unscoped` asks.
fn doc_in_scope(
    needed: Option<&HashSet<&str>>,
    include_unscoped: bool,
    project: Option<&str>,
) -> bool {
    match (needed, project) {
        (None, _) => true,
        (Some(set), Some(name)) => set.contains(name),
        (Some(_), None) => include_unscoped,
    }
}

/// The task already holding child row `child_id` in `table` — `None` when
/// nothing does, and a refusal when it is a task other than `task` (#802).
///
/// Annotation and check ids are global primary keys, so a payload can name one
/// another task owns, and the upserts above would MOVE the row: the owner
/// loses a note or a criterion it still lists, and its search index entry or
/// its evidence follows the thief. One annotation, and one check, belongs to
/// exactly one task — `import_token_measurements` has refused the same theft
/// at its own door since it was written, and this is that refusal at the other
/// two. `table`, `field` and `noun` are literals from the two call sites,
/// never anything the payload supplies.
fn child_owner(
    tx: &rusqlite::Transaction,
    table: &str,
    field: &str,
    noun: &str,
    task: &str,
    child_id: &str,
) -> Result<Option<String>, ApiError> {
    let holder: Option<String> = tx
        .query_row(
            &format!("SELECT task_id FROM {table} WHERE id = ?1"),
            params![child_id],
            |r| r.get(0),
        )
        .optional()?;
    match &holder {
        Some(other) if other != task => Err(ApiError::bad_request(format!(
            "store.import: task {task}, {field} {child_id} already belongs to task {other} in \
             this store — one {noun} belongs to exactly one task (drop it from the payload, or \
             give it a fresh id)"
        ))),
        _ => Ok(holder),
    }
}

/// #803 (Qodo review of PR #129): refuse a payload `annotations[].id` or
/// `checks[].id` that belongs to a DIFFERENT task, walked once against the
/// store as it stood before a single task in this payload was written.
///
/// `child_owner` above already refuses this theft — but it was only ever
/// called from inside `import_annotations`/`import_checks`, per task, as the
/// write loop reached it. By then the non-merge path had already DELETEd
/// the CURRENT task's own children, so an owner listed earlier in the
/// payload WITHOUT this child left the id reading as free the moment a
/// later payload task claimed it: the theft this door exists to catch went
/// through, and the guard's answer depended on payload order rather than on
/// who actually holds the row. Run here, in the same pre-loop pass that
/// builds the short_id claims map and raises the mint floor (D177), for the
/// same reason: a property of the payload — and of the payload against the
/// store as it stood before this call — is decided once, before anything
/// moves. The in-loop `child_owner` calls stay: a merge still needs `Some`
/// to compare a check's `modified` or skip an annotation whose task already
/// holds it, and by the time they run this pass has already ruled out every
/// case where the holder they see is a task other than the one asking.
///
/// A same-payload double-claim — two different payload tasks naming one id
/// — is refused too, the same shape the short_id claims loop above uses:
/// `table` doubles as the task's own array field name (`"annotations"` /
/// `"checks"`), which is also every call site's literal.
fn preflight_child_claims(
    tx: &rusqlite::Transaction,
    tasks: &[Value],
    table: &str,
    noun: &str,
) -> Result<(), ApiError> {
    let field = format!("{table}[].id");
    let mut claims: HashMap<String, String> = HashMap::new();
    for tv in tasks {
        let Ok(Some(id)) = opt_str(tv, "id") else {
            continue;
        };
        let Ok(Some(rows)) = opt_array(tv, table) else {
            continue;
        };
        for row in rows {
            let Ok(Some(cid)) = opt_str_nonempty(row, "id") else {
                continue;
            };
            child_owner(tx, table, &field, noun, &id, &cid)?;
            let claimant = claims.entry(cid.clone()).or_insert_with(|| id.clone());
            if *claimant != id {
                return Err(ApiError::conflict(format!(
                    "store.import: task {id}, {field} {cid} is also claimed by task {claimant} \
                     in the same payload — one {noun} belongs to exactly one task, so this \
                     document cannot be restored anywhere"
                )));
            }
        }
    }
    Ok(())
}

/// Resolve one end of an imported link to the row it names HERE (D181).
///
/// Three steps, in order: the `<type>:<uuid>` grammar `link.list` emits, then
/// the remap table (`store_import`'s `remap` — payload id to the id that row
/// actually landed under), then existence. A node the store does not hold after
/// all three is refused by name, the shape a dangling `depends_on` already
/// gets: an edge to an unknown id means the operator exported the wrong slice,
/// and inventing the node or dropping the edge would hide that (D12).
///
/// The reference is NOT resolved through `parse_node_ref_on`: that grammar
/// accepts a short id and a project NAME, which would silently re-point an
/// imported edge at whatever this store happens to hold under the same number
/// or name. A document states ids.
fn import_link_end(
    tx: &rusqlite::Transaction,
    link_id: &str,
    side: &str,
    reference: &str,
    remap: &HashMap<(NodeType, String), String>,
) -> Result<(NodeType, String), ApiError> {
    let malformed = || {
        ApiError::bad_request(format!(
            "store.import: link {link_id}, {side}: {reference:?} is not a node reference — \
             expected `<type>:<uuid>`, where type is {}",
            NodeType::accepted()
        ))
    };
    let (ty, payload_id) = reference.split_once(':').ok_or_else(malformed)?;
    let ty = NodeType::parse(ty).ok_or_else(malformed)?;
    let id = remap
        .get(&(ty, payload_id.to_string()))
        .map(String::as_str)
        .unwrap_or(payload_id);
    if !node_exists(tx, ty, id)? {
        return Err(ApiError::bad_request(format!(
            "store.import: link {link_id} points at {}:{id}, which is neither in the payload \
             nor in the store (export the {} too, or drop the link)",
            ty.as_str(),
            ty.as_str()
        )));
    }
    Ok((ty, id.to_string()))
}

/// #800(c): rewrite a staged link event's `payload` so a `memory` end D183's
/// docs pass merged away names the row it landed on, not the id the merge
/// dropped.
///
/// `entity_id` above is `store_import`'s pass 2c re-pointing the EVENT ROW
/// itself through `link_remap` — a different table, for a different reason
/// (the twin-link branch). This is one field over: `from`/`to` are
/// free-standing `<type>:<uuid>` strings INSIDE the payload's own JSON,
/// which no remap touches on its way to the `events` table. Only a `memory`
/// end with an id `remap` actually names is rewritten; any other shape —
/// unparsable JSON, no `from`/`to`, a task or project end, an id `remap`
/// does not carry — is passed through byte for byte, because this only ever
/// tightens a doc end onto the row the docs pass already merged it onto.
fn remap_memory_ends(payload: &str, remap: &HashMap<(NodeType, String), String>) -> String {
    let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(payload) else {
        return payload.to_string();
    };
    for key in ["from", "to"] {
        let Some((ty, id)) = obj
            .get(key)
            .and_then(Value::as_str)
            .and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        if ty != NodeType::Memory.as_str() {
            continue;
        }
        if let Some(kept) = remap.get(&(NodeType::Memory, id.to_string())) {
            obj.insert(key.to_string(), json!(format!("memory:{kept}")));
        }
    }
    Value::Object(obj).to_string()
}

/// A path param the engine reads or writes: absolute, because through a
/// daemon a relative one would resolve against the daemon's working
/// directory, not the caller's (D201).
fn absolute_param(key: &str, raw: &str) -> Result<std::path::PathBuf, ApiError> {
    let path = std::path::PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(ApiError::bad_request(format!(
            "`{key}` must be an absolute path, got {raw:?}"
        )));
    }
    Ok(path)
}

/// `store.export`'s `out_path` (D201): write the document, never over an
/// existing file, and answer with what a caller needs without reading it.
fn write_export_file(out: &std::path::Path, doc: &Value) -> Result<Value, ApiError> {
    use std::io::Write;
    let bytes = serde_json::to_vec(doc)
        .map_err(|e| ApiError::internal(format!("cannot encode the export: {e}")))?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                ApiError::bad_request(format!(
                    "{} already exists; `out_path` never overwrites a file",
                    out.display()
                ))
            } else {
                ApiError::bad_request(format!("cannot create {}: {e}", out.display()))
            }
        })?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", out.display())))?;
    let mut summary = json!({
        "out_path": out.to_string_lossy(),
        "bytes": bytes.len(),
        "tasks": opt_array(doc, "tasks")?.map_or(0, Vec::len),
    });
    for (k, v) in doc.as_object().into_iter().flatten() {
        if k.starts_with("dropped_") || k == "default_project" {
            summary[k] = v.clone();
        }
    }
    Ok(summary)
}

/// `store.import`'s `path` (D201): the document read from the file, with the
/// params' own `merge` and `dry_run` on it — a document says what it
/// carries, never how it is applied.
fn import_document_from(raw: &str, p: &Value) -> Result<Value, ApiError> {
    let path = absolute_param("path", raw)?;
    if p.get("tasks").is_some() {
        return Err(ApiError::bad_request(
            "store.import takes the document inline (`tasks`, …) or from `path`, not both",
        ));
    }
    let bytes = std::fs::read(&path)
        .map_err(|e| ApiError::bad_request(format!("cannot read {}: {e}", path.display())))?;
    let mut doc: Value = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::bad_request(format!("{} is not JSON: {e}", path.display())))?;
    if doc.is_array() {
        doc = json!({ "tasks": doc });
    }
    let Some(obj) = doc.as_object_mut() else {
        return Err(ApiError::bad_request(format!(
            "{} is not an export document: expected an object with `tasks`",
            path.display()
        )));
    };
    obj.remove("path");
    for key in ["merge", "dry_run"] {
        match p.get(key) {
            Some(v) => obj.insert(key.into(), v.clone()),
            None => obj.remove(key),
        };
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    /// A file-backed store, so a second connection can hold the write lock
    /// against it. `:memory:` is private to one connection, so the snapshot
    /// guarantees below are simply not observable there.
    struct TempStore {
        path: std::path::PathBuf,
    }

    impl TempStore {
        fn new(label: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            TempStore {
                path: std::env::temp_dir().join(format!(
                    "tasqx-transfer-{label}-{}-{n}.db",
                    std::process::id()
                )),
            }
        }

        fn open_engine(&self) -> Engine {
            Engine::open(self.path.to_str().expect("UTF-8 temp path")).expect("open test store")
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            // -wal/-shm too: WAL leaves both beside the database file.
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
            }
        }
    }

    fn exported_task_count(e: &Engine) -> usize {
        e.store_export(&json!({})).expect("export")["tasks"]
            .as_array()
            .expect("tasks array")
            .len()
    }

    /// D177: a payload short_id that a DIFFERENT task in the destination already
    /// holds is not a fault to refuse — the id is the key, the number is a
    /// display handle, so the arriving task keeps its id, takes a fresh number
    /// and the move is reported. It used to hit the raw `tasks.short_id` UNIQUE
    /// constraint (`internal` / exit 1, naming no task), then a `conflict` whose
    /// only remedy was a store nobody had.
    #[test]
    fn store_import_renumbers_a_short_id_another_task_already_holds() {
        let e = Engine::open_in_memory().expect("open");
        let mine = e
            .task_add(&json!({ "title": "already here" }))
            .expect("add");
        let mine_id = mine["id"].as_str().expect("id").to_string();
        let taken = mine["short_id"].as_i64().expect("short_id");

        const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000beef";
        let r = e
            .store_import(&json!({ "tasks": [
                { "id": THEIRS, "short_id": taken, "title": "from the other store" },
            ] }))
            .expect("a number this store already uses must move, not refuse");

        assert_eq!(r["imported"], json!(1), "{r}");
        let moved = r["renumbered"]
            .as_array()
            .expect("renumbered is always present");
        assert_eq!(moved.len(), 1, "exactly the one task that moved: {r}");
        assert_eq!(moved[0]["id"], json!(THEIRS), "{r}");
        assert_eq!(moved[0]["from"], json!(taken), "{r}");
        let to = moved[0]["to"].as_i64().expect("the number it took");
        assert_ne!(to, taken, "the whole point is that it moved: {r}");

        // The arriving task keeps its ID and is addressable under the new
        // number; the task already here keeps the number it was addressed by.
        let theirs = e
            .task_get(&json!({ "ref": THEIRS }))
            .expect("the imported task exists under its own id");
        assert_eq!(theirs["short_id"], json!(to), "{theirs}");
        let ours = e.task_get(&json!({ "ref": mine_id })).expect("get ours");
        assert_eq!(
            ours["short_id"],
            json!(taken),
            "an import must never move a number the destination was using: {ours}"
        );
    }

    /// The minted number must clear the WHOLE payload, not just what the store
    /// holds: minting into a number a LATER task in the same document still
    /// claims would only move the collision one row down, and the cascade would
    /// renumber tasks that had no conflict at all.
    #[test]
    fn store_import_mints_above_every_payload_short_id() {
        let e = Engine::open_in_memory().expect("open");
        e.task_add(&json!({ "title": "one" })).expect("add");
        e.task_add(&json!({ "title": "two" })).expect("add");

        const A: &str = "0193aaaa-0000-7000-8000-0000000000aa";
        const B: &str = "0193aaaa-0000-7000-8000-0000000000bb";
        let r = e
            .store_import(&json!({ "tasks": [
                { "id": A, "short_id": 1, "title": "collides" },
                { "id": B, "short_id": 50, "title": "free" },
            ] }))
            .expect("import");

        let a_now = e.task_get(&json!({ "ref": A })).expect("get a")["short_id"]
            .as_i64()
            .expect("short_id");
        assert!(
            a_now > 50,
            "a mint at or below 50 would collide with B: {a_now}"
        );
        assert_eq!(
            e.task_get(&json!({ "ref": B })).expect("get b")["short_id"],
            json!(50),
            "a number nothing holds is kept — only the collision moves"
        );
        assert_eq!(
            r["renumbered"],
            json!([{ "id": A, "from": 1, "to": a_now }]),
            "only the task that moved is reported: {r}"
        );

        // And the counter is left above the document, so the next `add` cannot
        // re-mint a number this import just wrote (D4).
        let next = e.task_add(&json!({ "title": "after" })).expect("add")["short_id"]
            .as_i64()
            .expect("short_id");
        assert!(next > a_now, "the next mint must clear the import: {next}");
    }

    /// A task this store already holds keeps the number it is addressed by here,
    /// whatever the document says — which is what makes importing one document
    /// twice a no-op instead of a second renumbering that walks the task's
    /// number up on every run.
    #[test]
    fn store_import_keeps_the_stored_short_id_for_a_known_id() {
        let e = Engine::open_in_memory().expect("open");
        e.task_add(&json!({ "title": "already here" }))
            .expect("add");

        const X: &str = "0193aaaa-0000-7000-8000-0000000000cc";
        // Stamps and rev spelled out, as a real export carries them: without
        // them the second import would write a fresh `modified` and the
        // comparison below would be measuring the clock, not the rule.
        let payload = json!({ "tasks": [{
            "id": X,
            "short_id": 1,
            "title": "from the other store",
            "created": "2026-09-10T08:00:00Z",
            "modified": "2026-09-10T08:00:00Z",
            "_rev": 1,
        }] });

        let first = e.store_import(&payload).expect("import");
        let n = first["renumbered"][0]["to"]
            .as_i64()
            .expect("the number it took");
        let before = e.task_get(&json!({ "ref": X })).expect("get");

        let again = e.store_import(&payload).expect("second import");
        assert_eq!(
            again["renumbered"],
            json!([]),
            "a task this store already holds has nothing to move: {again}"
        );
        let after = e.task_get(&json!({ "ref": X })).expect("get");
        assert_eq!(after["short_id"], json!(n), "the stored number stands");
        assert_eq!(
            after, before,
            "re-importing the same document must change nothing at all, `_rev` included"
        );
        assert_eq!(exported_task_count(&e), 2, "and mint no second row");
    }

    /// Nothing keys on `short_id`: a dependency edge is stored by id, so both
    /// ends of it can move in one import and the graph still reads.
    #[test]
    fn store_import_dependencies_survive_renumbering() {
        let e = Engine::open_in_memory().expect("open");
        e.task_add(&json!({ "title": "one" })).expect("add");
        e.task_add(&json!({ "title": "two" })).expect("add");

        const A: &str = "0193aaaa-0000-7000-8000-0000000000a1";
        const B: &str = "0193aaaa-0000-7000-8000-0000000000b2";
        let r = e
            .store_import(&json!({ "tasks": [
                { "id": A, "short_id": 1, "title": "dependent", "depends_on": [B] },
                { "id": B, "short_id": 2, "title": "blocker" },
            ] }))
            .expect("import");
        assert_eq!(
            r["renumbered"].as_array().map(Vec::len),
            Some(2),
            "both numbers were taken here: {r}"
        );

        let b_now = e.task_get(&json!({ "ref": B })).expect("get b")["short_id"]
            .as_i64()
            .expect("short_id");
        let a = e.task_get(&json!({ "ref": A })).expect("get a");
        assert_eq!(
            a["depends_on"],
            json!([b_now]),
            "the edge must follow the id and be read back under the NEW number: {a}"
        );
        assert_eq!(a["blocked"], json!(true), "{a}");
    }

    /// #796: the second round trip between two machines. X was renumbered HERE
    /// by an earlier import, so the payload's number for it is stale and the
    /// stored one stands (D177) — and a LATER new task carrying the number X
    /// now holds is a plain destination collision, not a payload that claims
    /// one number twice. Deciding that from the ids this import had already
    /// written made the answer depend on row order: refused one way round,
    /// renumbered the other.
    #[test]
    fn store_import_renumbers_a_new_task_whose_number_a_known_task_holds_in_either_row_order() {
        const X: &str = "0193aaaa-0000-7000-8000-0000000000f1";
        const Z: &str = "0193aaaa-0000-7000-8000-0000000000f2";

        // Two stores set up identically, so the only difference between them is
        // the order of the second payload's rows.
        let prepare = || {
            let e = Engine::open_in_memory().expect("open");
            e.task_add(&json!({ "title": "already here" }))
                .expect("add");
            let first = e
                .store_import(&json!({ "tasks": [
                    { "id": X, "short_id": 1, "title": "from the other store" },
                ] }))
                .expect("import");
            let n = first["renumbered"][0]["to"]
                .as_i64()
                .expect("X took a fresh number here");
            (e, n)
        };
        let (forward, n) = prepare();
        let (reversed, n_again) = prepare();
        assert_eq!(n, n_again, "the two stores must start identical");
        assert_ne!(n, 3, "the stale number below must not be X's own");

        // X carries the number its OWN store still uses; Z, new here, carries
        // the number X was given on this machine.
        let x_row = json!({ "id": X, "short_id": 3, "title": "from the other store" });
        let z_row = json!({ "id": Z, "short_id": n, "title": "new over there" });
        let mut seen = Vec::new();
        for (e, tasks) in [
            (&forward, json!([x_row, z_row])),
            (&reversed, json!([z_row, x_row])),
        ] {
            let r = e
                .store_import(&json!({ "tasks": tasks }))
                .expect("a number a KNOWN task holds is a collision to renumber, not a refusal");
            assert_eq!(r["imported"], json!(2), "{r}");
            let x_now = e.task_get(&json!({ "ref": X })).expect("get x")["short_id"]
                .as_i64()
                .expect("short_id");
            assert_eq!(x_now, n, "a known task keeps its stored number (D177): {r}");
            let z_now = e.task_get(&json!({ "ref": Z })).expect("get z")["short_id"]
                .as_i64()
                .expect("short_id");
            assert!(
                z_now > n,
                "Z must take a fresh number above the payload: {r}"
            );
            assert_eq!(
                r["renumbered"],
                json!([{ "id": Z, "from": n, "to": z_now }]),
                "only the new task moved: {r}"
            );
            seen.push((x_now, z_now));
        }
        assert_eq!(
            seen[0], seen[1],
            "the same document in either row order must land the same numbers"
        );
    }

    /// Two payload tasks claiming one number is an incoherent document whatever
    /// the DESTINATION holds: when the number is also taken here, both used to
    /// be quietly renumbered and accepted, because each looked like an ordinary
    /// collision with the store. Checked over the whole payload before any row
    /// is written, so neither lands.
    #[test]
    fn store_import_refuses_two_new_tasks_claiming_a_number_the_destination_holds() {
        let e = Engine::open_in_memory().expect("open");
        let taken = e
            .task_add(&json!({ "title": "already here" }))
            .expect("add")["short_id"]
            .as_i64()
            .expect("short_id");

        const A: &str = "0193aaaa-0000-7000-8000-0000000000e1";
        const B: &str = "0193aaaa-0000-7000-8000-0000000000e2";
        let err = e
            .store_import(&json!({ "tasks": [
                { "id": A, "short_id": taken, "title": "first claimant" },
                { "id": B, "short_id": taken, "title": "second claimant" },
            ] }))
            .expect_err("one short_id cannot address two tasks");

        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(err.message.contains(A), "{}", err.message);
        assert!(err.message.contains(B), "{}", err.message);
        assert_eq!(
            e.task_get(&json!({ "ref": A })).unwrap_err().code,
            ErrorCode::NotFound,
            "a refused document writes nothing"
        );
        assert_eq!(
            e.task_get(&json!({ "ref": B })).unwrap_err().code,
            ErrorCode::NotFound,
            "a refused document writes nothing"
        );
        assert_eq!(exported_task_count(&e), 1);
    }

    /// The same guard, one step earlier: two payload tasks claiming one short_id
    /// is an incoherent document, caught over the whole `tasks` array before any
    /// row is written. A DIFFERENT fault from
    /// the one above, so it must not be diagnosed with the same sentence:
    /// "import into a fresh store" fixes nothing when both claimants arrived in
    /// the same payload.
    #[test]
    fn store_import_refuses_two_payload_tasks_sharing_one_short_id() {
        let e = Engine::open_in_memory().expect("open");
        const FIRST: &str = "0193aaaa-0000-7000-8000-000000000001";
        const SECOND: &str = "0193aaaa-0000-7000-8000-000000000002";
        let err = e
            .store_import(&json!({ "tasks": [
                { "id": FIRST, "short_id": 7, "title": "first" },
                { "id": SECOND, "short_id": 7, "title": "second" },
            ] }))
            .expect_err("one short_id cannot address two tasks");

        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(err.message.contains(FIRST), "{}", err.message);
        assert!(err.message.contains(SECOND), "{}", err.message);
        assert!(
            err.message.contains("same payload") && !err.message.contains("fresh store"),
            "a payload that contradicts itself is not fixed by importing it elsewhere: {}",
            err.message
        );
        assert_eq!(exported_task_count(&e), 0);
    }

    /// The guard is keyed on the OWNER, not on the number: re-importing a
    /// document over the store it came from updates each task in place, which is
    /// D12's round trip and the "restore on top of itself" workflow.
    #[test]
    fn store_import_still_accepts_a_task_reclaiming_its_own_short_id() {
        let e = Engine::open_in_memory().expect("open");
        e.task_add(&json!({ "title": "one" })).expect("add");
        e.task_add(&json!({ "title": "two" })).expect("add");
        let document = e.store_export(&json!({})).expect("export");

        let again = e
            .store_import(&document)
            .expect("re-import must still work");
        assert_eq!(again["imported"], 2);
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            document,
            "export -> import -> export stays identity"
        );
    }

    /// D109: `store.export`'s `filter` is the third of the three call sites
    /// sharing `validate_filter_projects` (`task.list`, `report.summary` are
    /// the other two). An unknown/wrong-case `project:` must refuse here too.
    #[test]
    fn store_export_refuses_a_project_filter_naming_no_live_project() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "work" }))
            .expect("create project");
        e.task_add(&json!({ "title": "t", "project": "work" }))
            .expect("add");

        let err = e
            .store_export(&json!({ "filter": "project:WORK" }))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert!(err.message.contains("WORK"), "{}", err.message);

        // The exact, correctly-cased name still exports, as always.
        let out = e
            .store_export(&json!({ "filter": "project:work" }))
            .expect("export");
        assert_eq!(out["tasks"].as_array().unwrap().len(), 1);
    }

    /// `store_export` must read all of its statements from ONE snapshot: in WAL
    /// each statement otherwise takes its own, so a writer committing between
    /// them tears the document (tasks read before a `done`, annotations after).
    /// Structural, because the interleaving point is inside SQLite and rusqlite's
    /// `hooks` feature — the only way to drive a write from between two of our
    /// reads — is not compiled in. The companion test below pins the two things
    /// about the guard that ARE observable.
    #[test]
    fn store_export_opens_its_snapshot_before_the_first_read() {
        let source = include_str!("transfer.rs");
        // Assembled, never written out literally: `dispatch`'s accepted-key
        // guard splits this same source at every `fn NAME(`, so a marker spelled
        // in full would register HERE as a second definition of the handler and
        // overwrite the real one — with a body that reads no params at all.
        let marker = format!("pub fn {}(", "store_export");
        let marker = marker.as_str();
        let start = source.find(marker).expect("store_export exists");
        let rest = &source[start..];
        let end = rest[marker.len()..]
            .find("\n    fn ")
            .map(|offset| marker.len() + offset)
            .unwrap_or(rest.len());
        // Comments out: this function's own prose names the two constructors it
        // deliberately does NOT use, and a scanner that cannot tell code from a
        // comment would read that as the defect it is warning about.
        let body: String = rest[..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = body.as_str();

        let guard = body
            .find("unchecked_transaction()")
            .expect("store_export must open a transaction so its reads share one snapshot");
        let first_read = body
            .find("self.load_task_snapshots_for(")
            .expect("store_export loads the task relation");
        assert!(
            guard < first_read,
            "the snapshot pins at the first read, so the transaction must be opened before it"
        );
        assert!(
            !body.contains("let _ = self.conn.unchecked_transaction"),
            "a `_` binding drops the transaction on the spot, making the guard a no-op"
        );
        // DEFERRED, never IMMEDIATE: an exporting reader that takes the write
        // lock blocks every writer for the length of the export, which is
        // exactly what §2's "concurrent readers never block" forbids.
        for forbidden in ["begin_mutation", "Immediate"] {
            assert!(
                !body.contains(forbidden),
                "store_export must not take the write lock ({forbidden})"
            );
        }
    }

    /// The two observable halves of the same guard: it must not take the write
    /// lock (or this export would wait out `busy_timeout` and fail while another
    /// process holds it), and it must be released when the export returns (a
    /// leaked transaction makes the next `BEGIN IMMEDIATE` fail outright).
    #[test]
    fn store_export_neither_takes_the_write_lock_nor_leaks_its_transaction() {
        let store = TempStore::new("export-snapshot");
        let e = store.open_engine();
        e.task_add(&json!({ "title": "one" })).expect("add");

        let blocker = Connection::open(&store.path).expect("second connection");
        blocker
            .execute_batch("BEGIN IMMEDIATE")
            .expect("hold the write lock");

        let exported = e
            .store_export(&json!({}))
            .expect("a read must not wait on a writer");
        assert_eq!(exported["tasks"].as_array().expect("tasks").len(), 1);

        blocker.execute_batch("ROLLBACK").expect("release");
        drop(blocker);

        e.task_add(&json!({ "title": "two" }))
            .expect("add after export");
        assert_eq!(exported_task_count(&e), 2);
    }

    /// #180: a payload with three task entries but only two distinct ids (the
    /// third repeats the second's id under a different title) used to be
    /// accepted last-write-wins — "task 2" silently discarded, the store left
    /// with 2 rows while the result claimed 3 imported. A repeated `id` is the
    /// same fault the short_id collision below already refuses, one field
    /// over.
    #[test]
    fn store_import_refuses_a_duplicate_task_id_in_one_payload() {
        let e = Engine::open_in_memory().expect("open");
        const FIRST: &str = "0193aaaa-0000-7000-8000-0000000000f1";
        const SECOND: &str = "0193aaaa-0000-7000-8000-0000000000f2";
        let err = e
            .store_import(&json!({ "tasks": [
                { "id": FIRST, "short_id": 1, "title": "task 1" },
                { "id": SECOND, "short_id": 2, "title": "task 2" },
                { "id": SECOND, "short_id": 3, "title": "dup second" },
            ] }))
            .expect_err("a repeated id must not be accepted");

        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(err.message.contains(SECOND), "{}", err.message);
        assert!(
            err.message.contains("more than once"),
            "the message must say the id repeats: {}",
            err.message
        );
        // Same transaction, so the refusal writes nothing — not even the
        // first, non-conflicting task.
        assert_eq!(exported_task_count(&e), 0);
    }

    /// #177: restoring an OLDER export over a store that has since gathered
    /// more annotations and a tag used to silently regress the task to the
    /// stale snapshot — the newer child rows are DELETEd and reinserted from
    /// the payload's own (older) list, with no refusal and no report of what
    /// was lost. `_rev` is exported on every task and bumped by every one of
    /// those writes (D13's `expected_rev` already trusts it as an optimistic-
    /// concurrency token); this pins that a stale payload is refused by name
    /// instead, and that the refusal writes NOTHING — the live annotations and
    /// tag survive exactly as they were.
    #[test]
    fn store_import_refuses_a_stale_rev_that_would_discard_newer_annotations_and_tags() {
        let e = Engine::open_in_memory().expect("open");
        let added = e.task_add(&json!({ "title": "the task" })).expect("add");
        let sid = added["short_id"].as_i64().expect("short_id");
        e.annotation_add(&json!({ "ref": sid, "body": "monday: original context" }))
            .expect("annotate");

        // The "monday" backup: _rev 2 (add, then one annotation).
        let monday = e.store_export(&json!({})).expect("export");
        assert_eq!(monday["tasks"][0]["_rev"], json!(2), "{monday}");

        // A week of work happens: two more annotations and a tag, each
        // bumping `_rev` past what the backup carries.
        e.annotation_add(&json!({ "ref": sid, "body": "tuesday: found the root cause" }))
            .expect("annotate");
        e.annotation_add(&json!({ "ref": sid, "body": "wednesday: fix landed" }))
            .expect("annotate");
        e.tag_add(&json!({ "ref": sid, "tags": ["shipped"] }))
            .expect("tag");
        let live = e.store_export(&json!({})).expect("export");
        assert_eq!(live["tasks"][0]["_rev"], json!(5), "{live}");
        assert_eq!(live["tasks"][0]["annotations"].as_array().unwrap().len(), 3);

        // Restoring the older backup must be refused, not silently applied.
        let err = e
            .store_import(&monday)
            .expect_err("an older _rev must not overwrite a newer task");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for needle in ["_rev 2", "_rev 5"] {
            assert!(err.message.contains(needle), "{}: {}", needle, err.message);
        }

        // The refusal wrote NOTHING: the annotations and tag from "the week
        // of work" are exactly as they were.
        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(after, live, "a refused import must not touch the store");
    }

    /// D185: the destination's own notes and checks survive a merge, and the
    /// payload's arrive beside them. Without `merge` the child tables are
    /// DELETEd and reinserted from the payload (D138), so whichever side's
    /// export lost the `_rev` race lost every note written since — the defect
    /// that made two live stores unmergeable in either direction.
    #[test]
    fn store_import_merge_keeps_notes_and_checks_written_on_both_sides() {
        let a = Engine::open_in_memory().expect("open a");
        let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
        let sid = added["short_id"].as_i64().expect("short_id");
        a.annotation_add(&json!({ "ref": sid, "body": "N0 the original context" }))
            .expect("N0");
        a.check_add(&json!({ "ref": sid, "body": "C0 the original criterion" }))
            .expect("C0");

        // One export seeds the second machine, so both hold the same task
        // under the same id, with the same annotation and check.
        let seed = a.store_export(&json!({})).expect("export the seed");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&seed).expect("seed b");

        a.annotation_add(&json!({ "ref": sid, "body": "NA written on machine A" }))
            .expect("NA");
        a.check_add(&json!({ "ref": sid, "body": "CA claimed on machine A" }))
            .expect("CA");
        b.annotation_add(&json!({ "ref": sid, "body": "NB written on machine B" }))
            .expect("NB");
        b.check_add(&json!({ "ref": sid, "body": "CB claimed on machine B" }))
            .expect("CB");

        let mut payload = a.store_export(&json!({})).expect("export a");
        payload["merge"] = json!(true);
        b.store_import(&payload).expect("a merge must not refuse");

        let after = b.store_export(&json!({})).expect("export b");
        let bodies: Vec<&str> = after["tasks"][0]["annotations"]
            .as_array()
            .expect("annotations")
            .iter()
            .filter_map(|a| a["body"].as_str())
            .collect();
        for note in [
            "N0 the original context",
            "NA written on machine A",
            "NB written on machine B",
        ] {
            assert_eq!(
                bodies.iter().filter(|b| **b == note).count(),
                1,
                "{note} must survive exactly once: {bodies:?}"
            );
        }
        assert_eq!(bodies.len(), 3, "and nothing else: {bodies:?}");

        let checks: Vec<&str> = after["tasks"][0]["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .filter_map(|c| c["body"].as_str())
            .collect();
        for claim in [
            "C0 the original criterion",
            "CA claimed on machine A",
            "CB claimed on machine B",
        ] {
            assert_eq!(
                checks.iter().filter(|c| **c == claim).count(),
                1,
                "{claim} must survive exactly once: {checks:?}"
            );
        }
        assert_eq!(checks.len(), 3, "and nothing else: {checks:?}");
    }

    /// Two stores holding one task, with one annotation under one id and two
    /// different bodies. The store is seeded from the payload, so the ids
    /// match; `payload_modified` then decides which side wrote last, and it
    /// is the TASK's stamp because an annotation carries only `created`.
    fn one_note_under_two_bodies(payload_modified: &str) -> (Engine, Value) {
        let a = Engine::open_in_memory().expect("open a");
        let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
        a.annotation_add(&json!({
            "ref": added["short_id"].clone(),
            "body": "the body the store holds",
        }))
        .expect("note");
        let mut payload = a.store_export(&json!({})).expect("export");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&payload).expect("seed b");
        payload["tasks"][0]["annotations"][0]["body"] = json!("the body the payload carries");
        payload["tasks"][0]["modified"] = json!(payload_modified);
        payload["merge"] = json!(true);
        (b, payload)
    }

    /// The annotations of the merged task, body-only, in export order.
    fn merged_note_bodies(b: &Engine) -> Vec<String> {
        b.store_export(&json!({})).expect("export b")["tasks"][0]["annotations"]
            .as_array()
            .expect("annotations")
            .iter()
            .map(|a| a["body"].as_str().expect("body").to_string())
            .collect()
    }

    /// D185 (task #802): an annotation carries `created` and nothing else, so
    /// there is no per-row stamp to resolve a note both stores hold under one
    /// id — it follows the task-level winner. The store won here, so an older
    /// replica's copy of the note does not overwrite the edit written since.
    #[test]
    fn store_import_merge_keeps_the_stored_note_body_when_the_store_won() {
        let (b, payload) = one_note_under_two_bodies("2000-01-01T00:00:00Z");
        b.store_import(&payload).expect("a merge must not refuse");
        assert_eq!(
            merged_note_bodies(&b),
            ["the body the store holds"],
            "one id is one note, and the store's copy is the later write"
        );
    }

    /// The other side of the same rule: the payload's task is the later write,
    /// so its copy of the note stands.
    #[test]
    fn store_import_merge_takes_the_payload_note_body_when_the_payload_won() {
        let (b, payload) = one_note_under_two_bodies("2099-01-01T00:00:00Z");
        b.store_import(&payload).expect("a merge must not refuse");
        assert_eq!(
            merged_note_bodies(&b),
            ["the body the payload carries"],
            "one id is one note, and the payload's copy is the later write"
        );
    }

    /// D185 (task #802): a check carries its OWN `modified`, so it resolves on
    /// that stamp rather than on the task-level winner. The payload's task is
    /// the later write here — its title lands — and its copy of the check is
    /// still the older one, so a `passed` this store recorded is not rolled
    /// back by a machine that never saw it pass. The reverse import proves the
    /// same stamp lets a newer check through while the store holds the task.
    #[test]
    fn store_import_merge_updates_a_check_only_when_its_own_modified_is_newer() {
        let a = Engine::open_in_memory().expect("open a");
        let added = a
            .task_add(&json!({ "title": "the title both stores start with" }))
            .expect("add");
        let sid = added["short_id"].clone();
        a.check_add(&json!({ "ref": sid, "body": "the criterion" }))
            .expect("check");
        let mut payload = a.store_export(&json!({})).expect("export");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&payload).expect("seed b");
        let cid = payload["tasks"][0]["checks"][0]["id"].clone();
        b.check_set(&json!({
            "ref": sid,
            "check_id": cid,
            "state": "passed",
            "evidence": "the proof only b saw",
        }))
        .expect("passed on b");

        payload["tasks"][0]["title"] = json!("the title the payload wrote later");
        payload["tasks"][0]["modified"] = json!("2099-01-01T00:00:00Z");
        payload["tasks"][0]["checks"][0]["evidence"] = json!("nothing was proven here");
        payload["tasks"][0]["checks"][0]["modified"] = json!("2000-01-01T00:00:00Z");
        // The title above is hand-written, with no `modify` event behind it;
        // a payload with no log falls back to D185's task-level `modified`
        // (D189), which is what makes the payload the task-level winner here.
        payload["events"] = json!([]);
        payload["merge"] = json!(true);
        b.store_import(&payload).expect("a merge must not refuse");

        let after = b.store_export(&json!({})).expect("export b");
        assert_eq!(
            after["tasks"][0]["title"],
            json!("the title the payload wrote later"),
            "precondition: the payload is the task-level winner: {after}"
        );
        assert_eq!(
            after["tasks"][0]["checks"][0]["state"],
            json!("passed"),
            "an older check must not roll the stored state back: {after}"
        );
        assert_eq!(
            after["tasks"][0]["checks"][0]["evidence"],
            json!("the proof only b saw"),
            "nor take its evidence: {after}"
        );

        // The reverse. The task's stamp is now a tie, so the STORE holds the
        // scalars, and the check still lands because its own stamp is later.
        payload["tasks"][0]["checks"][0]["modified"] = json!("2100-01-01T00:00:00Z");
        b.store_import(&payload).expect("a merge must not refuse");
        let after = b.store_export(&json!({})).expect("export b");
        assert_eq!(
            after["tasks"][0]["checks"][0]["state"],
            json!("open"),
            "a newer check is the later write, whoever holds the task: {after}"
        );
        assert_eq!(
            after["tasks"][0]["checks"][0]["evidence"],
            json!("nothing was proven here"),
            "and it carries its own evidence with it: {after}"
        );
    }

    /// #803 (Qodo review of PR #129): `checks[].created`/`modified` used to
    /// be read raw with `opt_str_nonempty`, so `parse_ts` turned a malformed
    /// value into `None` and the merge comparison above
    /// (`parse_ts(&modified) <= parse_ts(&held)`) read that as OLDER than
    /// anything the store already held — a check whose payload carried the
    /// newer body, state and evidence was silently skipped rather than the
    /// document refused. Routed through the same `opt_when` gate the task's
    /// own timestamps pass: a malformed value is refused by name, naming
    /// `checks[].modified`, and a genuinely later one still wins the merge as
    /// before.
    #[test]
    fn store_import_merge_refuses_a_malformed_check_modified_timestamp() {
        let a = Engine::open_in_memory().expect("open a");
        let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
        let sid = added["short_id"].clone();
        a.check_add(&json!({ "ref": sid, "body": "the criterion" }))
            .expect("check");
        let mut payload = a.store_export(&json!({})).expect("export");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&payload).expect("seed b");

        payload["tasks"][0]["modified"] = json!("2099-01-01T00:00:00Z");
        payload["tasks"][0]["checks"][0]["body"] = json!("a body a malformed stamp must not land");
        payload["tasks"][0]["checks"][0]["modified"] = json!("not a time");
        payload["merge"] = json!(true);
        let err = b.store_import(&payload).expect_err(
            "a malformed checks[].modified must be refused, not read as older than everything",
        );
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(err.message.contains("checks[].modified"), "{}", err.message);
        let after = b.store_export(&json!({})).expect("export b");
        assert_eq!(
            after["tasks"][0]["checks"][0]["body"],
            json!("the criterion"),
            "a refused import writes nothing: {after}"
        );

        // The same payload, a genuinely later stamp: the merge still applies it.
        payload["tasks"][0]["checks"][0]["modified"] = json!("2100-01-01T00:00:00Z");
        b.store_import(&payload)
            .expect("a valid later modified must merge");
        let after = b.store_export(&json!({})).expect("export b");
        assert_eq!(
            after["tasks"][0]["checks"][0]["body"],
            json!("a body a malformed stamp must not land"),
            "a genuinely later modified still wins: {after}"
        );
    }

    /// D185 (task #802): annotation ids are global primary keys, and one
    /// annotation belongs to exactly one task. A payload handing another
    /// task's note id to a task of its own is refused rather than silently
    /// moving the row — the owner would lose a note it still lists, and the
    /// search index would follow the thief. Same rule with `merge` and
    /// without; this is the plain restore path, and the check twin below is
    /// the merge one.
    #[test]
    fn store_import_refuses_an_annotation_id_that_belongs_to_another_task() {
        let e = Engine::open_in_memory().expect("open");
        let owner = e
            .task_add(&json!({ "title": "owns the note" }))
            .expect("add");
        let note = e
            .annotation_add(
                &json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }),
            )
            .expect("note")["annotation"]["id"]
            .as_str()
            .expect("annotation id")
            .to_string();
        let thief = e.task_add(&json!({ "title": "claims it" })).expect("add");

        let document = json!({ "tasks": [{
            "id": thief["id"],
            "short_id": thief["short_id"],
            "title": "claims it",
            "created": "2026-09-16T09:00:00Z",
            "modified": "2026-09-16T09:00:00Z",
            "_rev": 99,
            "annotations": [{ "id": note, "body": "the note, stolen" }],
        }] });
        let err = e
            .store_import(&document)
            .expect_err("one annotation belongs to exactly one task");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [note.as_str(), owner["id"].as_str().expect("id")] {
            assert!(
                err.message.contains(named),
                "the refusal must name the note and the task holding it ({named}): {}",
                err.message
            );
        }
        let after = e.store_export(&json!({})).expect("export");
        let held = after["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("the owner is still here")
            .clone();
        assert_eq!(
            held["annotations"][0]["body"],
            json!("the owner's note"),
            "a refused import moves nothing: {after}"
        );
    }

    /// The check twin of the annotation refusal above, through the `merge`
    /// door: a check id is a global primary key too, and a payload cannot hand
    /// one task's criterion — with its state and its evidence — to another.
    #[test]
    fn store_import_merge_refuses_a_check_id_that_belongs_to_another_task() {
        let e = Engine::open_in_memory().expect("open");
        let owner = e
            .task_add(&json!({ "title": "owns the criterion" }))
            .expect("add");
        let check = e
            .check_add(
                &json!({ "ref": owner["short_id"].clone(), "body": "the owner's criterion" }),
            )
            .expect("check")["check"]["id"]
            .as_str()
            .expect("check id")
            .to_string();
        let thief = e.task_add(&json!({ "title": "claims it" })).expect("add");

        let document = json!({ "merge": true, "tasks": [{
            "id": thief["id"],
            "short_id": thief["short_id"],
            "title": "claims it",
            "created": "2026-09-16T09:00:00Z",
            "modified": "2026-09-16T09:00:00Z",
            "_rev": 99,
            "checks": [{ "id": check, "body": "the criterion, stolen", "state": "passed" }],
        }] });
        let err = e
            .store_import(&document)
            .expect_err("one check belongs to exactly one task");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [check.as_str(), owner["id"].as_str().expect("id")] {
            assert!(
                err.message.contains(named),
                "the refusal must name the check and the task holding it ({named}): {}",
                err.message
            );
        }
        let after = e.store_export(&json!({})).expect("export");
        let held = after["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("the owner is still here")
            .clone();
        assert_eq!(
            held["checks"][0]["body"],
            json!("the owner's criterion"),
            "a refused import moves nothing: {after}"
        );
        assert_eq!(held["checks"][0]["state"], json!("open"), "{after}");
    }

    /// #803 (Qodo review of PR #129): the guard above used to run per task,
    /// inside `import_annotations`, AFTER the non-merge path had already
    /// DELETEd the current task's own children. The owner is listed FIRST in
    /// this payload, dropping the note as an ordinary wholesale edit (no
    /// `merge`) — which the old code let free the id before the claimant,
    /// listed second, was even read. Refused now, before either task is
    /// written, because the theft is decided against the store as it stood
    /// before this call, not against whatever the loop has deleted so far.
    #[test]
    fn store_import_refuses_an_annotation_the_owner_dropped_before_a_later_task_claims_it() {
        let e = Engine::open_in_memory().expect("open");
        let owner = e
            .task_add(&json!({ "title": "owns the note" }))
            .expect("add");
        let note = e
            .annotation_add(
                &json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }),
            )
            .expect("note")["annotation"]["id"]
            .as_str()
            .expect("annotation id")
            .to_string();
        let claimant = e.task_add(&json!({ "title": "claims it" })).expect("add");

        let export = e.store_export(&json!({})).expect("export");
        let exported = export["tasks"].as_array().expect("tasks");
        let mut owner_row = exported
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("owner exported")
            .clone();
        let mut claimant_row = exported
            .iter()
            .find(|t| t["id"] == claimant["id"])
            .expect("claimant exported")
            .clone();
        owner_row["annotations"] = json!([]);
        claimant_row["annotations"] = json!([{ "id": note, "body": "the note, stolen" }]);
        // Owner first, unchanged.
        let document = json!({ "tasks": [owner_row, claimant_row] });

        let err = e.store_import(&document).expect_err(
            "the owner dropping its own note must not let a later payload task claim the id",
        );
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [note.as_str(), owner["id"].as_str().expect("id")] {
            assert!(
                err.message.contains(named),
                "the refusal must name the note and the task holding it ({named}): {}",
                err.message
            );
        }
        let after = e.store_export(&json!({})).expect("export");
        let held = after["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("the owner is still here")
            .clone();
        assert_eq!(
            held["annotations"][0]["body"],
            json!("the owner's note"),
            "a refused import moves and deletes nothing: {after}"
        );
    }

    /// The mirror of the test above, row order reversed: the claimant is
    /// listed FIRST and the owner — still holding the note, unchanged —
    /// second. The old per-task guard caught this direction already, since
    /// the owner's delete had not run yet when the claimant was processed;
    /// the preflight refuses it the same way, before either task is written,
    /// so the answer no longer depends on which order the payload happens to
    /// list the two tasks in.
    #[test]
    fn store_import_refuses_an_annotation_a_task_claims_before_the_owner_is_read() {
        let e = Engine::open_in_memory().expect("open");
        let owner = e
            .task_add(&json!({ "title": "owns the note" }))
            .expect("add");
        let note = e
            .annotation_add(
                &json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }),
            )
            .expect("note")["annotation"]["id"]
            .as_str()
            .expect("annotation id")
            .to_string();
        let claimant = e.task_add(&json!({ "title": "claims it" })).expect("add");

        let export = e.store_export(&json!({})).expect("export");
        let exported = export["tasks"].as_array().expect("tasks");
        let owner_row = exported
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("owner exported")
            .clone();
        let mut claimant_row = exported
            .iter()
            .find(|t| t["id"] == claimant["id"])
            .expect("claimant exported")
            .clone();
        claimant_row["annotations"] = json!([{ "id": note, "body": "the note, stolen" }]);
        // Claimant first this time.
        let document = json!({ "tasks": [claimant_row, owner_row] });

        let err = e
            .store_import(&document)
            .expect_err("a claimant listed before its owner must still be refused");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(err.message.contains(note.as_str()), "{}", err.message);
        let after = e.store_export(&json!({})).expect("export");
        let held = after["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == owner["id"])
            .expect("the owner is still here")
            .clone();
        assert_eq!(
            held["annotations"][0]["body"],
            json!("the owner's note"),
            "a refused import moves nothing: {after}"
        );
    }

    /// Two DIFFERENT payload tasks naming the same annotation id — no store
    /// ever held it, so `child_owner`'s own-store check has nothing to say,
    /// and only a same-payload claims map catches it. The document is
    /// incoherent on its own terms, the same shape the `short_id` claims loop
    /// already refuses.
    #[test]
    fn store_import_refuses_two_payload_tasks_claiming_one_annotation_id() {
        let e = Engine::open_in_memory().expect("open");
        let a = e
            .task_add(&json!({ "title": "first claimant" }))
            .expect("add");
        let b = e
            .task_add(&json!({ "title": "second claimant" }))
            .expect("add");
        let shared = crate::clock::uuid_v7().to_string();

        let export = e.store_export(&json!({})).expect("export");
        let exported = export["tasks"].as_array().expect("tasks");
        let mut a_row = exported
            .iter()
            .find(|t| t["id"] == a["id"])
            .expect("a exported")
            .clone();
        let mut b_row = exported
            .iter()
            .find(|t| t["id"] == b["id"])
            .expect("b exported")
            .clone();
        a_row["annotations"] = json!([{ "id": shared, "body": "claimed by a" }]);
        b_row["annotations"] = json!([{ "id": shared, "body": "claimed by b" }]);
        let document = json!({ "tasks": [a_row, b_row] });

        let err = e
            .store_import(&document)
            .expect_err("one annotation id cannot address two tasks");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for named in [shared.as_str(), a["id"].as_str().expect("id")] {
            assert!(err.message.contains(named), "{}", err.message);
        }
        let after = e.store_export(&json!({})).expect("export");
        assert!(
            after["tasks"]
                .as_array()
                .expect("tasks")
                .iter()
                .all(|t| t["annotations"].as_array().expect("annotations").is_empty()),
            "a refused import writes nothing: {after}"
        );
    }

    /// D185 (task #802): a merge skips a measurement this task already holds,
    /// which is what makes importing one document twice a no-op — but the skip
    /// must not swallow a payload that lists one `tokens[].id` TWICE. That
    /// document cannot be applied: one measurement id is one row of spend, and
    /// taking the first silently drops the second.
    #[test]
    fn store_import_merge_refuses_a_token_id_repeated_in_one_payload() {
        let a = Engine::open_in_memory().expect("open a");
        let added = a
            .task_add(&json!({ "title": "spends tokens" }))
            .expect("add");
        a.token_add(&json!({
            "ref": added["short_id"].clone(),
            "tool": "claude-code",
            "source": "self-report",
            "confidence": "medium",
            "input_tokens": 100,
        }))
        .expect("token.add");
        let mut payload = a.store_export(&json!({})).expect("export");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&payload).expect("seed b");
        payload["merge"] = json!(true);

        let measurements = |e: &Engine| -> usize {
            e.store_export(&json!({})).expect("export")["tasks"][0]["tokens"]
                .as_array()
                .map_or(0, Vec::len)
        };
        b.store_import(&payload)
            .expect("the same measurement arriving again is a skip, not an error");
        assert_eq!(measurements(&b), 1, "and it is skipped exactly once");

        let m = payload["tasks"][0]["tokens"][0].clone();
        let mid = m["id"].as_str().expect("measurement id").to_string();
        payload["tasks"][0]["tokens"] = json!([m.clone(), m]);
        let err = b
            .store_import(&payload)
            .expect_err("one measurement id, one row");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(
            err.message.contains(&mid),
            "the refusal must name the repeated id: {}",
            err.message
        );
        assert_eq!(measurements(&b), 1, "a refused import writes nothing");
    }

    /// D185: tags and dependency edges are sets, so a merge unions them — the
    /// destination keeps what it tagged and wired, and the payload's arrive
    /// beside it. The cycle and self-dependency guards still run on the union.
    #[test]
    fn store_import_merge_unions_tags_and_edges() {
        let a = Engine::open_in_memory().expect("open a");
        let t = a
            .task_add(&json!({ "title": "the dependent" }))
            .expect("add");
        let u = a.task_add(&json!({ "title": "the blocker" })).expect("add");
        let t_sid = t["short_id"].as_i64().expect("short_id");
        let u_sid = u["short_id"].as_i64().expect("short_id");
        let t_id = t["id"].as_str().expect("id").to_string();

        let seed = a.store_export(&json!({})).expect("export the seed");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&seed).expect("seed b");

        a.tag_add(&json!({ "ref": t_sid, "tags": ["x"] }))
            .expect("x");
        a.dependency_add(&json!({ "ref": t_sid, "depends_on": u_sid }))
            .expect("edge");
        b.tag_add(&json!({ "ref": t_sid, "tags": ["y"] }))
            .expect("y");

        let mut payload = a.store_export(&json!({})).expect("export a");
        payload["merge"] = json!(true);
        b.store_import(&payload).expect("a merge must not refuse");

        let after = b.task_get(&json!({ "ref": t_id })).expect("get t");
        let mut tags: Vec<&str> = after["tags"]
            .as_array()
            .expect("tags")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        tags.sort_unstable();
        assert_eq!(tags, ["x", "y"], "both sides' tags must survive: {after}");
        assert_eq!(
            after["depends_on"],
            json!([u_sid]),
            "the payload's edge must be wired: {after}"
        );
    }

    /// D185 applies D3's per-field last-writer-wins at the import door: the
    /// scalars follow the later `modified`, the one stamp two independently
    /// minted stores mean the same thing by, and `merged` names which side won.
    #[test]
    fn store_import_merge_takes_scalars_from_the_later_modified_side() {
        let newer = Engine::open_in_memory().expect("open");
        let added = newer
            .task_add(&json!({ "title": "the stored title" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");

        let r = newer
            .store_import(&json!({
                "merge": true,
                "tasks": [{
                    "id": id,
                    "short_id": sid,
                    "title": "the payload title",
                    "modified": "2099-01-01T00:00:00Z",
                }],
            }))
            .expect("merge");
        assert_eq!(
            r["merged"],
            json!([{
                "id": id,
                "took": "payload",
                "from_payload": ["title"],
                "from_store": [],
                "tracked_delta_seconds": 0,
            }]),
            "a later payload wins the scalars, and says so: {r}"
        );
        let after = newer.task_get(&json!({ "ref": &id })).expect("get");
        assert_eq!(after["title"], json!("the payload title"), "{after}");

        // The same call with the stamps the other way round.
        let older = Engine::open_in_memory().expect("open");
        let added = older
            .task_add(&json!({ "title": "the stored title" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        let r = older
            .store_import(&json!({
                "merge": true,
                "tasks": [{
                    "id": id,
                    "short_id": sid,
                    "title": "the payload title",
                    "modified": "2000-01-01T00:00:00Z",
                }],
            }))
            .expect("merge");
        assert_eq!(
            r["merged"],
            json!([{
                "id": id,
                "took": "store",
                "from_payload": [],
                "from_store": ["title"],
                "tracked_delta_seconds": 0,
            }]),
            "an older payload leaves the scalars alone, and says so: {r}"
        );
        let after = older.task_get(&json!({ "ref": &id })).expect("get");
        assert_eq!(after["title"], json!("the stored title"), "{after}");
    }

    /// Two stores holding one task, B seeded from A's export so both carry
    /// the same `add` event. Returns `(a, b, id, short_id)`.
    fn one_task_on_two_machines() -> (Engine, Engine, String, i64) {
        let a = Engine::open_in_memory().expect("open a");
        let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&a.store_export(&json!({})).expect("export the seed"))
            .expect("seed b");
        (a, b, id, sid)
    }

    /// Wait until the clock reads past every event `stores` hold, so the
    /// next write is later in the log and not only in the source. A fixed
    /// pause is not enough: the wall clock can step backwards (a VM's time
    /// sync does), and a merge test that orders two machines' edits by their
    /// stamps then reads them the other way round.
    fn tick(stores: &[&Engine]) {
        let latest = stores
            .iter()
            .flat_map(|e| {
                let doc = e.store_export(&json!({})).expect("export");
                doc["events"]
                    .as_array()
                    .expect("events")
                    .iter()
                    .filter_map(|ev| ev["ts"].as_str().and_then(parse_ts))
                    .collect::<Vec<_>>()
            })
            .max();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(2));
            if latest.is_none_or(|l| crate::clock::now() > l) {
                break;
            }
        }
    }

    /// The exported row of task `id` in `e`.
    fn exported_row(e: &Engine, id: &str) -> Value {
        e.store_export(&json!({})).expect("export")["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == json!(id))
            .cloned()
            .unwrap_or_else(|| panic!("task {id} exported"))
    }

    /// `import --merge` of `from`'s export into `into`.
    fn merge_into(into: &Engine, from: &Engine) -> Value {
        let mut payload = from.store_export(&json!({})).expect("export");
        payload["merge"] = json!(true);
        into.store_import(&payload).expect("merge")
    }

    /// #766, D189: A completes the task and adjusts +10m; B, later, adjusts
    /// +20m. Folding B into A used to take B's whole row because B's
    /// `modified` was later — `pending` with 20m, A's completion and A's ten
    /// minutes both gone. The status follows the side whose event last
    /// touched it, and tracked time is A's total plus the deltas B's log
    /// carries that A had not seen.
    #[test]
    fn store_import_merge_keeps_a_status_change_and_sums_both_sides_tracked_time() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_done(&json!({ "ref": sid })).expect("done on a");
        a.task_adjust_tracked(&json!({ "ref": sid, "delta": "10m", "reason": "on a" }))
            .expect("adjust on a");
        tick(&[&a, &b]);
        b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
            .expect("adjust on b");

        let r = merge_into(&a, &b);
        let row = exported_row(&a, &id);
        assert_eq!(row["status"], json!("done"), "A's completion stands: {row}");
        assert!(row["completed"].is_string(), "{row}");
        assert_eq!(
            row["tracked_seconds"],
            json!(1800),
            "baseline + 10m + 20m: {row}"
        );
        assert_eq!(row["tracked_adjustment_seconds"], json!(1800), "{row}");
        assert_eq!(r["merged"][0]["tracked_delta_seconds"], json!(1200), "{r}");
    }

    /// D189: edits to different fields on the two machines both survive,
    /// whichever side's `modified` is later.
    #[test]
    fn store_import_merge_keeps_field_disjoint_edits_from_both_sides() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_modify(&json!({ "ref": sid, "set": { "title": "renamed on a" } }))
            .expect("title on a");
        tick(&[&a, &b]);
        b.task_modify(&json!({ "ref": sid, "set": { "due": "2031-05-01T00:00:00Z" } }))
            .expect("due on b");

        let r = merge_into(&a, &b);
        let row = exported_row(&a, &id);
        assert_eq!(row["title"], json!("renamed on a"), "{row}");
        assert_eq!(row["due"], json!("2031-05-01T00:00:00Z"), "{row}");
        let entry = &r["merged"][0];
        assert_eq!(entry["took"], json!("mixed"), "{r}");
        assert_eq!(entry["from_store"], json!(["title"]), "{r}");
        assert_eq!(entry["from_payload"], json!(["due"]), "{r}");
    }

    /// D236: A claims the task; B, which never saw the claim, starts it later.
    /// A start is not a write of the claim (a renewing start logs its own
    /// `renew`), so the merge keeps A's claim in both directions.
    #[test]
    fn store_import_merge_keeps_a_claim_over_a_later_unclaimed_start() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_claim(&json!({ "ref": sid, "actor": "agent-1" }))
            .expect("claim on a");
        tick(&[&a, &b]);
        b.task_start(&json!({ "ref": sid })).expect("start on b");

        merge_into(&a, &b);
        let row = exported_row(&a, &id);
        assert_eq!(row["claimed_by"], json!("agent-1"), "{row}");
        assert_eq!(row["status"], json!("active"), "B's start stands: {row}");
        merge_into(&b, &a);
        assert_eq!(exported_row(&b, &id)["claimed_by"], json!("agent-1"));
    }

    /// D236: A claims and completes; B pulls the completion; A undoes it.
    /// The undo's restored claim is written through a `renew` event, so the
    /// next merge carries it to B instead of keeping the completion's clear.
    #[test]
    fn store_import_merge_carries_a_claim_an_undo_restored() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_claim(&json!({ "ref": sid, "actor": "agent-1" }))
            .expect("claim on a");
        a.task_done(&json!({ "ref": sid, "actor": "agent-1" }))
            .expect("done on a");
        merge_into(&b, &a);
        assert!(exported_row(&b, &id).get("claimed_by").is_none());
        tick(&[&a, &b]);
        a.event_revert_with(&json!({})).expect("undo on a");
        // B touches the task after the undo, so its `modified` is the later
        // one: without an event of its own the restore would lose the tie.
        tick(&[&a, &b]);
        b.annotation_add(&json!({ "ref": sid, "body": "on b" }))
            .expect("note on b");
        merge_into(&b, &a);
        let row = exported_row(&b, &id);
        assert_eq!(row["claimed_by"], json!("agent-1"), "{row}");
        assert_eq!(row["status"], json!("pending"), "{row}");
    }

    /// D189: one field edited on both machines goes to the later event, in
    /// either direction of the merge.
    #[test]
    fn store_import_merge_takes_the_later_event_when_both_sides_edit_one_field() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_modify(&json!({ "ref": sid, "set": { "title": "earlier, on a" } }))
            .expect("title on a");
        tick(&[&a, &b]);
        b.task_modify(&json!({ "ref": sid, "set": { "title": "later, on b" } }))
            .expect("title on b");
        tick(&[&a, &b]);
        // A's `modified` is now the later one, which is what the old rule
        // read; the title's own events say B wrote it last.
        a.annotation_add(&json!({ "ref": sid, "body": "a note" }))
            .expect("note on a");

        merge_into(&a, &b);
        assert_eq!(exported_row(&a, &id)["title"], json!("later, on b"));
        merge_into(&b, &a);
        assert_eq!(exported_row(&b, &id)["title"], json!("later, on b"));
    }

    /// D215: A undoes a `done`/`cancel` after B already pulled the original.
    /// The undo is a later write of the status group, so B takes the reopened
    /// row, and the merge converges in both directions.
    #[test]
    fn store_import_merge_carries_an_undone_done_and_an_undone_cancel() {
        for cancel in [false, true] {
            let (a, b, id, sid) = one_task_on_two_machines();
            tick(&[&a, &b]);
            if cancel {
                a.task_cancel(&json!({ "ref": sid })).expect("cancel on a");
            } else {
                a.task_done(&json!({ "ref": sid })).expect("done on a");
            }
            tick(&[&a, &b]);
            merge_into(&b, &a);
            let closed = if cancel { "cancelled" } else { "done" };
            assert_eq!(exported_row(&b, &id)["status"], json!(closed));
            tick(&[&a, &b]);
            a.event_revert_with(&json!({})).expect("undo on a");
            tick(&[&a, &b]);
            // B's row is now the later one by `modified`, so only the undo's
            // own place in the status log can hand the group to A.
            b.annotation_add(&json!({ "ref": sid, "body": "unrelated, on b" }))
                .expect("note on b");

            merge_into(&b, &a);
            let row = exported_row(&b, &id);
            assert_eq!(row["status"], json!("pending"), "cancel={cancel}: {row}");
            assert_eq!(row["completed"], Value::Null, "cancel={cancel}: {row}");
            merge_into(&a, &b);
            assert_eq!(exported_row(&a, &id)["status"], json!("pending"));
        }
    }

    /// D215: an undone `modify` writes the restored fields back on the other
    /// store; and when that store changed the same field after the undo, the
    /// later write is the one both stores end on.
    #[test]
    fn store_import_merge_carries_an_undone_modify_and_yields_to_a_later_edit() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_modify(&json!({ "ref": sid, "set": { "title": "typo" } }))
            .expect("modify on a");
        tick(&[&a, &b]);
        merge_into(&b, &a);
        assert_eq!(exported_row(&b, &id)["title"], json!("typo"));
        tick(&[&a, &b]);
        a.event_revert_with(&json!({})).expect("undo on a");
        tick(&[&a, &b]);
        b.annotation_add(&json!({ "ref": sid, "body": "unrelated, on b" }))
            .expect("note on b");
        merge_into(&b, &a);
        assert_eq!(exported_row(&b, &id)["title"], json!("shared work"));

        // Same field again, the other way round: B edits after A's undo.
        tick(&[&a, &b]);
        a.task_modify(&json!({ "ref": sid, "set": { "title": "second typo" } }))
            .expect("modify on a");
        tick(&[&a, &b]);
        a.event_revert_with(&json!({})).expect("undo on a");
        tick(&[&a, &b]);
        b.task_modify(&json!({ "ref": sid, "set": { "title": "chosen on b" } }))
            .expect("modify on b");
        merge_into(&a, &b);
        merge_into(&b, &a);
        assert_eq!(exported_row(&a, &id)["title"], json!("chosen on b"));
        assert_eq!(exported_row(&b, &id)["title"], json!("chosen on b"));
    }

    /// D189: importing one document twice changes nothing the second time —
    /// every tracked delta in it is already in this store's log.
    #[test]
    fn store_import_merge_twice_does_not_double_tracked_time() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
            .expect("adjust on b");
        let mut payload = b.store_export(&json!({})).expect("export");
        payload["merge"] = json!(true);
        a.store_import(&payload).expect("first merge");
        let once = exported_row(&a, &id);
        assert_eq!(once["tracked_seconds"], json!(1200), "{once}");
        let r = a.store_import(&payload).expect("second merge");
        let twice = exported_row(&a, &id);
        assert_eq!(twice, once, "a second merge of one document is a no-op");
        assert_eq!(r["merged"][0]["tracked_delta_seconds"], json!(0), "{r}");
        assert_eq!(r["merged"][0]["took"], json!("store"), "{r}");
    }

    /// D189 changes nothing for a task the store does not hold: the payload's
    /// row lands whole, its tracked total included, never summed.
    #[test]
    fn store_import_merge_writes_a_new_task_whole() {
        let b = Engine::open_in_memory().expect("open b");
        let added = b.task_add(&json!({ "title": "only on b" })).expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
            .expect("adjust");
        b.task_done(&json!({ "ref": sid })).expect("done");
        let a = Engine::open_in_memory().expect("open a");
        let r = merge_into(&a, &b);
        assert_eq!(r["merged"], json!([]), "{r}");
        let mut want = exported_row(&b, &id);
        let mut got = exported_row(&a, &id);
        // `_rev` and the event log differ by the import itself; the row does not.
        for row in [&mut want, &mut got] {
            row.as_object_mut().expect("row").remove("_rev");
        }
        assert_eq!(got, want);
    }

    /// D189: A→B then B→A leaves both machines holding the same task.
    #[test]
    fn store_import_merge_round_trip_converges() {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        a.task_done(&json!({ "ref": sid })).expect("done on a");
        a.task_adjust_tracked(&json!({ "ref": sid, "delta": "10m", "reason": "on a" }))
            .expect("adjust on a");
        tick(&[&a, &b]);
        b.task_modify(&json!({ "ref": sid, "set": { "title": "retitled on b", "priority": "H" } }))
            .expect("modify on b");
        b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
            .expect("adjust on b");

        merge_into(&a, &b);
        merge_into(&b, &a);
        let (ra, rb) = (exported_row(&a, &id), exported_row(&b, &id));
        for key in [
            "title",
            "status",
            "completed",
            "priority",
            "due",
            "tracked_seconds",
            "tracked_adjustment_seconds",
            "delivered_annotation_id",
        ] {
            assert_eq!(ra[key], rb[key], "{key} diverged: a {ra} / b {rb}");
        }
        assert_eq!(ra["status"], json!("done"), "{ra}");
        assert_eq!(ra["title"], json!("retitled on b"), "{ra}");
        assert_eq!(ra["tracked_seconds"], json!(1800), "{ra}");
    }

    /// D189: a cancel (or a done) of a RUNNING task folds the open interval
    /// into tracked time without writing it on its event. The merge reads it
    /// back as the cancel's instant minus the start that opened the interval.
    #[test]
    fn store_import_merge_counts_the_interval_a_cancel_closed() {
        let (a, b, id, _) = one_task_on_two_machines();
        let mut payload = b.store_export(&json!({})).expect("export");
        let t = payload["tasks"]
            .as_array_mut()
            .expect("tasks")
            .iter_mut()
            .find(|t| t["id"] == json!(id))
            .expect("task");
        t["status"] = json!("cancelled");
        t["tracked_seconds"] = json!(3600);
        t["modified"] = json!("2099-01-01T01:00:00Z");
        let events = payload["events"].as_array_mut().expect("events");
        for (eid, op, ev, ts) in [
            (
                "0193aaaa-0000-7000-8000-00000000a001",
                "start",
                json!({ "interval_started": "2099-01-01T00:00:00Z" }),
                "2099-01-01T00:00:00Z",
            ),
            (
                "0193aaaa-0000-7000-8000-00000000a002",
                "cancel",
                json!({ "from": "active" }),
                "2099-01-01T01:00:00Z",
            ),
        ] {
            events.push(json!({
                "id": eid, "entity": "task", "entity_id": id, "op": op,
                "payload": ev, "ts": ts, "actor": "user",
            }));
        }
        payload["merge"] = json!(true);
        a.store_import(&payload).expect("merge");
        let row = exported_row(&a, &id);
        assert_eq!(row["status"], json!("cancelled"), "{row}");
        assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
    }

    // Crafted two-machine histories, so the intervals below are hours long
    // and every stamp is chosen rather than read off the clock.
    const TID: &str = "0193bbbb-0000-7000-8000-00000000f001";

    /// One machine's copy of the task and its log.
    type Machine = (Value, Vec<Value>);

    fn at(hm: &str) -> String {
        format!("2099-01-01T{hm}:00Z")
    }

    /// Task event number `n` (its id sorts by `n`), at `hm`.
    fn logged(n: u32, op: &str, payload: Value, hm: &str) -> Value {
        json!({
            "id": format!("0193bbbb-0000-7000-8000-{n:012}"),
            "entity": "task", "entity_id": TID, "op": op,
            "payload": payload, "ts": at(hm), "actor": "user",
        })
    }

    /// The `add` both machines share.
    fn added() -> Value {
        logged(1, "add", json!({ "title": "shared" }), "08:00")
    }

    fn started(n: u32, hm: &str) -> Value {
        logged(n, "start", json!({ "interval_started": at(hm) }), hm)
    }

    /// One copy of the task row, `fields` laid over a pending default.
    fn crafted_row(fields: Value) -> Value {
        let mut row = json!({
            "id": TID, "short_id": 1, "title": "shared", "status": "pending",
            "created": at("08:00"), "modified": at("08:00"),
        });
        for (k, v) in fields.as_object().expect("fields") {
            row[k] = v.clone();
        }
        row
    }

    /// A store holding exactly this copy and this log.
    fn machine(row: &Value, events: &[Value]) -> Engine {
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({ "tasks": [row], "events": events }))
            .expect("seed the machine");
        e
    }

    /// Merge the other machine's copy and log into `e`, then read the row.
    fn merged_with(e: &Engine, row: &Value, events: &[Value]) -> Value {
        e.store_import(&json!({ "merge": true, "tasks": [row], "events": events }))
            .expect("merge");
        exported_row(e, TID)
    }

    /// Both directions of one merge: A absorbing B, and B absorbing A.
    fn both_ways(a: (&Value, &[Value]), b: (&Value, &[Value])) -> (Value, Value) {
        let into_a = merged_with(&machine(a.0, a.1), b.0, b.1);
        let into_b = merged_with(&machine(b.0, b.1), a.0, a.1);
        (into_a, into_b)
    }

    /// D189: one interval, closed on both machines — B stopped it at
    /// 10:00, A at 11:00 — is one interval. It counts once, at the longer
    /// of its two closes, in both directions: 2h, not the 3h of both.
    #[test]
    fn store_import_merge_counts_an_interval_closed_on_both_sides_once() {
        let a_log = [
            added(),
            started(2, "09:00"),
            logged(3, "stop", json!({ "tracked": "PT2H" }), "11:00"),
        ];
        let a_row = crafted_row(json!({ "tracked_seconds": 7200, "modified": at("11:00") }));
        let b_log = [
            added(),
            started(2, "09:00"),
            logged(4, "stop", json!({ "tracked": "PT1H" }), "10:00"),
        ];
        let b_row = crafted_row(json!({ "tracked_seconds": 3600, "modified": at("10:00") }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        assert_eq!(x["tracked_seconds"], json!(7200), "into a: {x}");
        assert_eq!(y["tracked_seconds"], json!(7200), "into b: {y}");

        // A `done` that closed the same interval on B is the same case.
        let b_log = [
            added(),
            started(2, "09:00"),
            logged(4, "done", json!({ "completed": at("10:00") }), "10:00"),
        ];
        let b_row = crafted_row(json!({
            "status": "done", "completed": at("10:00"),
            "tracked_seconds": 3600, "modified": at("10:00"),
        }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        assert_eq!(x["tracked_seconds"], json!(7200), "into a: {x}");
        assert_eq!(y["tracked_seconds"], json!(7200), "into b: {y}");
        assert_eq!(x["status"], y["status"], "{x} / {y}");
    }

    /// D189: A's timer is still running when B, which never saw it
    /// start, completes the task at 10:00. The completion wins the status,
    /// and A's open hour is folded in up to it rather than dropped with the
    /// anchor — in both directions.
    #[test]
    fn store_import_merge_folds_an_open_interval_the_other_side_closed_the_task_over() {
        let a_log = [added(), started(2, "09:00")];
        let a_row = crafted_row(json!({
            "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
        }));
        let b_log = [
            added(),
            logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
        ];
        let b_row = crafted_row(json!({
            "status": "done", "completed": at("10:00"), "modified": at("10:00"),
        }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["status"], json!("done"), "{row}");
            assert_eq!(row["active_since"], Value::Null, "{row}");
            assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
        }
    }

    /// Both timers running at merge time. Two independent starts: the later
    /// one is the timer that keeps running, and the gap between the two
    /// starts is not banked — it was measured across two machines' clocks,
    /// which is how skew would become time. One shared start: still one
    /// running timer and nothing banked.
    #[test]
    fn store_import_merge_with_both_timers_running_converges() {
        let a_log = [added(), started(2, "09:00")];
        let a_row = crafted_row(json!({
            "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
        }));
        let b_log = [added(), started(6, "09:30")];
        let b_row = crafted_row(json!({
            "status": "active", "active_since": at("09:30"), "modified": at("09:30"),
        }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["status"], json!("active"), "{row}");
            assert_eq!(row["active_since"], json!(at("09:30")), "{row}");
            assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
        }

        let (x, y) = both_ways((&a_row, &a_log), (&a_row, &a_log));
        for row in [&x, &y] {
            assert_eq!(row["active_since"], json!(at("09:00")), "{row}");
            assert_eq!(row["tracked_seconds"], Value::Null, "nothing banked: {row}");
        }
    }

    /// D189: a task that reached this store through a plain import of a
    /// document with no events has only that import in its log — nothing to
    /// read a field's last writer from. The whole-row `modified` rule stands,
    /// so an OLDER payload that does carry a log does not take every field.
    #[test]
    fn store_import_merge_without_a_shared_add_falls_back_to_modified() {
        let stored = crafted_row(json!({ "title": "the stored title", "modified": at("12:00") }));
        let e = machine(&stored, &[]);
        let payload = crafted_row(json!({ "title": "the payload title" }));
        let row = merged_with(&e, &payload, &[added()]);
        assert_eq!(row["title"], json!("the stored title"), "{row}");
    }

    /// D189: time the merge banks is time the union history explains, so it
    /// survives the trip back. A's timer runs from 09:00; B, which never saw
    /// it start, completes the task at 10:00. A absorbs B and banks the hour
    /// up to the completion, then B absorbs A and ends at the same hour.
    #[test]
    fn store_import_merge_banked_time_survives_the_way_back() {
        let a = machine(
            &crafted_row(json!({
                "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
            })),
            &[added(), started(2, "09:00")],
        );
        let b_row = crafted_row(json!({
            "status": "done", "completed": at("10:00"), "modified": at("10:00"),
        }));
        let b_log = [
            added(),
            logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
        ];
        let b = machine(&b_row, &b_log);
        let a_after = merged_with(&a, &b_row, &b_log);
        assert_eq!(a_after["tracked_seconds"], json!(3600), "{a_after}");
        let mut doc = a.store_export(&json!({})).expect("export a");
        doc["merge"] = json!(true);
        b.store_import(&doc).expect("b absorbs a");
        let b_after = exported_row(&b, TID);
        assert_eq!(b_after["tracked_seconds"], json!(3600), "{b_after}");
        assert_eq!(b_after["status"], json!("done"), "{b_after}");
    }

    /// D189: banking an interval nobody closed never reaches past the next
    /// event its own machine wrote after the start, so the other machine's
    /// clock cannot stretch it. A's timer runs from 09:00 and A retitles the
    /// task at 09:10; B, which never saw the start, completes it at 10:00.
    #[test]
    fn store_import_merge_caps_banked_time_at_the_same_side_next_event() {
        let a_row = crafted_row(json!({
            "title": "retitled", "status": "active", "active_since": at("09:00"),
            "modified": at("09:10"),
        }));
        let a_log = [
            added(),
            started(2, "09:00"),
            logged(7, "modify", json!({ "title": "retitled" }), "09:10"),
        ];
        let b_row = crafted_row(json!({
            "status": "done", "completed": at("10:00"), "modified": at("10:00"),
        }));
        let b_log = [
            added(),
            logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
        ];
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(600), "{row}");
            assert_eq!(row["status"], json!("done"), "{row}");
        }
    }

    /// D189: the span banked for a timer nobody closed is read from the union
    /// alone, and clipped at the latest reset, so three stores folded into one
    /// in every order end on the same total. A runs a timer; B cancels and
    /// reopens without seeing it; C resets the total to 5m and cancels.
    #[test]
    fn store_import_merge_banks_the_same_span_in_every_merge_order() {
        let stores: [Machine; 3] = [
            (
                crafted_row(json!({
                    "status": "active", "active_since": at_s("09:08:12"),
                    "tracked_seconds": 600, "tracked_adjustment_seconds": 600,
                    "modified": at_s("09:08:12"),
                })),
                vec![
                    added(),
                    logged_s(
                        41,
                        "adjust_tracked",
                        json!({ "delta_seconds": 600 }),
                        "09:04:20",
                    ),
                    logged_s(
                        42,
                        "start",
                        json!({ "interval_started": at_s("09:08:12") }),
                        "09:08:12",
                    ),
                ],
            ),
            (
                crafted_row(json!({ "modified": at_s("09:24:00") })),
                vec![
                    added(),
                    logged_s(43, "cancel", json!({ "from": "pending" }), "09:08:31"),
                    logged_s(44, "reopen", json!({ "from": "cancelled" }), "09:24:00"),
                ],
            ),
            (
                crafted_row(json!({
                    "status": "cancelled", "tracked_seconds": 300,
                    "modified": at_s("09:16:12"),
                })),
                vec![
                    added(),
                    logged_s(45, "modify", json!({ "tracked": "5m" }), "09:13:06"),
                    logged_s(46, "cancel", json!({ "from": "pending" }), "09:16:12"),
                ],
            ),
        ];
        let mut totals = Vec::new();
        for [x, y, z] in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let e = machine(&stores[x].0, &stores[x].1);
            merged_with(&e, &stores[y].0, &stores[y].1);
            let row = merged_with(&e, &stores[z].0, &stores[z].1);
            totals.push(((x, y, z), row["tracked_seconds"].clone()));
        }
        for (order, total) in &totals {
            assert_eq!(total, &json!(300), "{order:?}: {totals:?}");
        }
    }

    /// D189: an `import` event is bookkeeping, not an event on the task's
    /// timeline — `store.export` never carries one, so the store's side of a
    /// merge would hold it and the payload's side would not. It bounds
    /// nothing: A's timer, running from 09:00, is banked up to B's 10:00
    /// completion in both directions, not cut off at an import A logged.
    #[test]
    fn store_import_merge_reads_no_import_event_as_part_of_the_timeline() {
        let a_row = crafted_row(json!({
            "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
        }));
        let a_log = [
            added(),
            started(2, "09:00"),
            logged(40, "import", json!({ "short_id": 1 }), "09:10"),
        ];
        let b_row = crafted_row(json!({
            "status": "done", "completed": at("10:00"), "modified": at("10:00"),
        }));
        let b_log = [
            added(),
            logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
        ];
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
        }
    }

    /// D189: A holds 5400s — a total it once took whole — and a log that
    /// explains an hour of it, ending in a stop at 10:30. B absorbing A ends
    /// where A is: the part A's log does not explain is carried, not lost.
    #[test]
    fn store_import_merge_after_a_banked_stop_converges() {
        let a_row = crafted_row(json!({ "tracked_seconds": 5400, "modified": at("10:30") }));
        let a_log = [
            added(),
            started(2, "09:00"),
            started(6, "09:30"),
            logged(9, "stop", json!({ "tracked": "PT1H" }), "10:30"),
        ];
        let b_row = crafted_row(json!({
            "status": "active", "active_since": at("09:30"), "modified": at("09:30"),
        }));
        let b_log = [added(), started(6, "09:30")];
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(5400), "{row}");
            assert_eq!(row["status"], json!("pending"), "{row}");
        }
    }

    /// D189: three stores, each starting its own timer, merged in different
    /// orders until each has seen the others, all end on the same row: the
    /// last start keeps running, and no gap between two machines' starts is
    /// banked.
    #[test]
    fn store_import_merge_of_three_stores_is_order_independent() {
        let copy = |since: &str| {
            crafted_row(json!({
                "status": "active", "active_since": at(since), "modified": at(since),
            }))
        };
        let seeds = [
            (copy("09:00"), vec![added(), started(2, "09:00")]),
            (copy("09:30"), vec![added(), started(6, "09:30")]),
            (copy("10:00"), vec![added(), started(10, "10:00")]),
        ];
        let absorb = |into: &Engine, from: &Engine| {
            let mut doc = from.store_export(&json!({})).expect("export");
            doc["merge"] = json!(true);
            into.store_import(&doc).expect("merge");
        };
        let mut finals = Vec::new();
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
            let stores: Vec<Engine> = seeds.iter().map(|(r, l)| machine(r, l)).collect();
            let [x, y, z] = order;
            absorb(&stores[x], &stores[y]);
            absorb(&stores[x], &stores[z]);
            absorb(&stores[y], &stores[x]);
            absorb(&stores[z], &stores[x]);
            for s in &stores {
                finals.push(exported_row(s, TID));
            }
        }
        for row in &finals {
            assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
            assert_eq!(row["active_since"], json!(at("10:00")), "{row}");
        }
    }

    /// D189: a total the history does not explain — a legacy row, or one that
    /// arrived by a plain import — keeps its unexplained part on both sides.
    /// It is carried once, as the larger of the two sides' residuals, so a
    /// store that already received it through an earlier import does not
    /// count it twice.
    #[test]
    fn store_import_merge_keeps_an_unexplained_total_once() {
        let a_row = crafted_row(json!({ "tracked_seconds": 5000 }));
        let a_log = [added()];
        let b_log = [
            added(),
            logged(
                11,
                "adjust_tracked",
                json!({ "delta_seconds": 1200 }),
                "09:00",
            ),
        ];
        let b_row = crafted_row(json!({
            "tracked_seconds": 1200, "tracked_adjustment_seconds": 1200,
            "modified": at("09:00"),
        }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(6200), "{row}");
            assert_eq!(row["tracked_adjustment_seconds"], json!(1200), "{row}");
        }

        // B already holding A's 5000 through an earlier import: still 6200.
        let b_row = crafted_row(json!({
            "tracked_seconds": 6200, "tracked_adjustment_seconds": 1200,
            "modified": at("09:00"),
        }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(6200), "{row}");
        }
    }

    /// D189: the adjustment is part of the total, so it is clamped with it.
    /// A corrected a finished hour away; B reset the total to zero before A's
    /// correction landed. The union applies the reset and then the -1h,
    /// which would take the total below zero: the total stops at zero and
    /// the correction by as much, on both machines.
    #[test]
    fn store_import_merge_clamps_the_adjustment_with_the_total() {
        let shared = [
            added(),
            started(2, "09:00"),
            logged(3, "stop", json!({ "tracked": "PT1H" }), "10:00"),
        ];
        let mut a_log = shared.to_vec();
        a_log.push(logged(
            12,
            "adjust_tracked",
            json!({ "delta_seconds": -3600 }),
            "11:00",
        ));
        let a_row = crafted_row(json!({
            "tracked_adjustment_seconds": -3600, "modified": at("11:00"),
        }));
        let mut b_log = shared.to_vec();
        b_log.push(logged(13, "modify", json!({ "tracked": "0m" }), "10:30"));
        let b_row = crafted_row(json!({ "modified": at("10:30") }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], Value::Null, "zero: {row}");
            assert_eq!(
                row["tracked_adjustment_seconds"],
                Value::Null,
                "zero: {row}"
            );
        }
    }

    /// D189's convergence, as a property over crafted history pairs: A
    /// absorbing B and B absorbing A leave the same row, every scalar and
    /// both tracked columns included.
    #[test]
    fn store_import_merge_is_symmetric_over_crafted_histories() {
        let active = |since: &str| {
            crafted_row(json!({
                "status": "active", "active_since": at(since), "modified": at(since),
            }))
        };
        let pending = |fields: Value| crafted_row(fields);
        let pairs: Vec<(Machine, Machine)> = vec![
            // Two independent starts.
            (
                (active("09:00"), vec![added(), started(2, "09:00")]),
                (active("09:30"), vec![added(), started(6, "09:30")]),
            ),
            // Running here, completed there without ever seeing the start.
            (
                (active("09:00"), vec![added(), started(2, "09:00")]),
                (
                    pending(json!({
                        "status": "done", "completed": at("10:00"), "modified": at("10:00"),
                    })),
                    vec![
                        added(),
                        logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
                    ],
                ),
            ),
            // One interval stopped on both sides.
            (
                (
                    pending(json!({ "tracked_seconds": 7200, "modified": at("11:00") })),
                    vec![
                        added(),
                        started(2, "09:00"),
                        logged(3, "stop", json!({ "tracked": "PT2H" }), "11:00"),
                    ],
                ),
                (
                    pending(json!({ "tracked_seconds": 3600, "modified": at("10:00") })),
                    vec![
                        added(),
                        started(2, "09:00"),
                        logged(4, "stop", json!({ "tracked": "PT1H" }), "10:00"),
                    ],
                ),
            ),
            // Disjoint field edits, a legacy residual and an adjustment.
            (
                (
                    pending(json!({
                        "title": "retitled", "tracked_seconds": 5000, "modified": at("09:00"),
                    })),
                    vec![
                        added(),
                        logged(7, "modify", json!({ "title": "retitled" }), "09:00"),
                    ],
                ),
                (
                    pending(json!({
                        "priority": "H", "due": at("12:00"), "tracked_seconds": 1200,
                        "tracked_adjustment_seconds": 1200, "modified": at("09:30"),
                    })),
                    vec![
                        added(),
                        logged(
                            8,
                            "modify",
                            json!({ "priority": "H", "due": at("12:00") }),
                            "09:15",
                        ),
                        logged(
                            11,
                            "adjust_tracked",
                            json!({ "delta_seconds": 1200 }),
                            "09:30",
                        ),
                    ],
                ),
            ),
            // A reset on one side, a stop and a cancel on the other.
            (
                (
                    pending(json!({ "tracked_seconds": 600, "modified": at("10:40") })),
                    vec![
                        added(),
                        logged(13, "modify", json!({ "tracked": "10m" }), "10:40"),
                    ],
                ),
                (
                    pending(json!({
                        "status": "cancelled", "tracked_seconds": 3600, "modified": at("11:00"),
                    })),
                    vec![
                        added(),
                        started(2, "09:00"),
                        logged(3, "stop", json!({ "tracked": "PT1H" }), "10:00"),
                        logged(14, "cancel", json!({ "from": "pending" }), "11:00"),
                    ],
                ),
            ),
        ];
        let fields = [
            "title",
            "status",
            "priority",
            "project",
            "due",
            "scheduled",
            "wait",
            "estimate",
            "recurrence",
            "remind",
            "completed",
            "active_since",
            "budget_tokens",
            "delivered_annotation_id",
            "spawned_from",
            "modified",
            "tracked_seconds",
            "tracked_adjustment_seconds",
        ];
        let absorb = |into: &Engine, from: &Engine| {
            let mut doc = from.store_export(&json!({})).expect("export");
            doc["merge"] = json!(true);
            into.store_import(&doc).expect("merge");
        };
        for ((ar, al), (br, bl)) in pairs.iter().chain(&skewed_pairs()) {
            let (a, b) = (machine(ar, al), machine(br, bl));
            let x = merged_with(&a, br, bl);
            let y = merged_with(&b, ar, al);
            for f in fields {
                assert_eq!(x[f], y[f], "{f} diverged: a<-b {x} / b<-a {y}");
            }
            // Both now hold the union: a merge that brings nothing new is a
            // no-op, whichever way it runs.
            let (a0, b0) = (exported_row(&a, TID), exported_row(&b, TID));
            absorb(&a, &b);
            absorb(&b, &a);
            assert_eq!(exported_row(&a, TID), a0, "a changed on a no-op merge");
            assert_eq!(exported_row(&b, TID), b0, "b changed on a no-op merge");
        }
    }

    /// An instant to the second, for the skewed histories below.
    fn at_s(hms: &str) -> String {
        format!("2099-01-01T{hms}Z")
    }

    /// Task event number `n` at the exact instant `hms`.
    fn logged_s(n: u32, op: &str, payload: Value, hms: &str) -> Value {
        json!({
            "id": format!("0193bbbb-0000-7000-8000-{n:012}"),
            "entity": "task", "entity_id": TID, "op": op,
            "payload": payload, "ts": at_s(hms), "actor": "user",
        })
    }

    /// A starts at 10:00:00. B takes that start in a merge and stops the
    /// task with a clock 50s slow, so its `stop` is stamped BEFORE the start
    /// it closes. Returns `(a, b)` as `(row, log)` pairs.
    fn a_start_and_a_slow_stop() -> (Machine, Machine) {
        let start = logged_s(
            2,
            "start",
            json!({ "interval_started": at_s("10:00:00") }),
            "10:00:00",
        );
        let a = (
            crafted_row(json!({
                "status": "active", "active_since": at_s("10:00:00"),
                "modified": at_s("10:00:00"),
            })),
            vec![added(), start.clone()],
        );
        let slow_stop = logged_s(
            20,
            "stop",
            json!({ "tracked": "PT0S", "interval_started": at_s("10:00:00") }),
            "09:59:10",
        );
        let b = (
            crafted_row(json!({ "modified": at_s("09:59:10") })),
            vec![added(), start, slow_stop],
        );
        (a, b)
    }

    /// Crafted pairs whose stamps are skewed or equal, which a real clock in
    /// a test never produces.
    fn skewed_pairs() -> Vec<(Machine, Machine)> {
        let (a, b) = a_start_and_a_slow_stop();
        let (_, mut later) = a_start_and_a_slow_stop();
        later.1.push(logged_s(
            21,
            "start",
            json!({ "interval_started": at_s("10:33:20") }),
            "10:33:20",
        ));
        later.1.push(logged_s(
            22,
            "stop",
            json!({ "tracked": "PT1M40S", "interval_started": at_s("10:33:20") }),
            "10:35:00",
        ));
        later.0 = crafted_row(json!({ "tracked_seconds": 100, "modified": at_s("10:35:00") }));
        // One log, two rows: the same latest event on both sides, but the
        // copies disagree (one took the other's row whole under D185).
        let shared = vec![
            added(),
            logged(7, "modify", json!({ "title": "from x" }), "09:00"),
            logged(8, "modify", json!({ "priority": "H" }), "09:10"),
        ];
        let equal = (
            (
                crafted_row(json!({ "priority": "H", "modified": at("09:10") })),
                shared.clone(),
            ),
            (
                crafted_row(json!({ "title": "from x", "modified": at("09:10") })),
                shared,
            ),
        );
        vec![(a.clone(), b), (a, later), equal]
    }

    /// D189: every event that closes a running interval names the instant it
    /// opened, so a merge can place the close after its start even when the
    /// closing machine's clock was slow.
    #[test]
    fn a_closing_event_names_the_interval_it_closed() {
        let e = Engine::open_in_memory().expect("open");
        type Close = fn(&Engine, &Value) -> Result<Value, ApiError>;
        let closers: [(&str, Close); 3] = [
            ("stop", Engine::task_stop),
            ("done", Engine::task_done),
            ("cancel", Engine::task_cancel),
        ];
        for (op, close) in closers {
            let sid = e.task_add(&json!({ "title": op })).expect("add")["short_id"].clone();
            let started = e.task_start(&json!({ "ref": sid })).expect("start");
            close(&e, &json!({ "ref": sid })).expect("close");
            let events = e.store_export(&json!({})).expect("export")["events"].clone();
            let closing = events
                .as_array()
                .expect("events")
                .iter()
                .rfind(|ev| ev["op"] == json!(op))
                .cloned()
                .unwrap_or_else(|| panic!("a {op} event"));
            assert_eq!(
                closing["payload"]["interval_started"], started["interval_started"],
                "{op}: {closing}"
            );
        }
        // An auto-stop names the interval it closed, too.
        let first = e.task_add(&json!({ "title": "first" })).expect("add")["short_id"].clone();
        let second = e.task_add(&json!({ "title": "second" })).expect("add")["short_id"].clone();
        let started = e.task_start(&json!({ "ref": first })).expect("start");
        e.task_start(&json!({ "ref": second }))
            .expect("start second");
        let events = e.store_export(&json!({})).expect("export")["events"].clone();
        let auto = events
            .as_array()
            .expect("events")
            .iter()
            .rfind(|ev| ev["op"] == json!("stop"))
            .cloned()
            .expect("the auto-stop");
        assert_eq!(auto["payload"]["reason"], json!("auto_stop"), "{auto}");
        assert_eq!(
            auto["payload"]["interval_started"], started["interval_started"],
            "{auto}"
        );
    }

    /// A's clock runs an hour ahead of B's. A starts the task; B takes it in
    /// a plain import, stops it, runs the timer for 2s, and starts it again.
    /// Neither machine ever closed more than 2s, and neither direction of the
    /// merge may book the hour between A's start and B's own starts.
    #[test]
    fn store_import_merge_books_no_clock_skew_as_time() {
        for (a_starts, stopped) in [("12:07:00", "PT0S"), ("10:07:00", "PT1H")] {
            let a_start = logged_s(
                2,
                "start",
                json!({ "interval_started": at_s(a_starts) }),
                a_starts,
            );
            let a = (
                crafted_row(json!({
                    "status": "active", "active_since": at_s(a_starts),
                    "modified": at_s(a_starts),
                })),
                vec![added(), a_start.clone()],
            );
            let b_log = vec![
                added(),
                a_start,
                logged_s(
                    30,
                    "stop",
                    json!({ "tracked": stopped, "interval_started": at_s(a_starts) }),
                    "11:07:00",
                ),
                logged_s(
                    31,
                    "start",
                    json!({ "interval_started": at_s("11:07:01") }),
                    "11:07:01",
                ),
                logged_s(
                    32,
                    "stop",
                    json!({ "tracked": "PT2S", "interval_started": at_s("11:07:01") }),
                    "11:07:03",
                ),
                logged_s(
                    33,
                    "start",
                    json!({ "interval_started": at_s("11:07:03") }),
                    "11:07:03",
                ),
            ];
            // B's own total: what its stop of A's interval recorded, plus 2s.
            let b_total = datetime_secs(stopped) + 2;
            let b = (
                crafted_row(json!({
                    "status": "active", "active_since": at_s("11:07:03"),
                    "tracked_seconds": b_total, "modified": at_s("11:07:03"),
                })),
                b_log,
            );
            let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
            for row in [&x, &y] {
                assert_eq!(row["tracked_seconds"], json!(b_total), "{a_starts}: {row}");
            }
            // Everything but `_rev`, which counts each store's own writes.
            let (mut x, mut y) = (x, y);
            for row in [&mut x, &mut y] {
                row.as_object_mut().expect("row").remove("_rev");
            }
            assert_eq!(x, y, "{a_starts}: both directions");
        }
    }

    fn datetime_secs(iso: &str) -> i64 {
        crate::datetime::duration_secs(iso).expect("an ISO duration")
    }

    /// A stop stamped before the start it closes (a slow clock) still closes
    /// it: the task ends pending on both machines, and the interval is zero.
    #[test]
    fn store_import_merge_orders_a_slow_clock_stop_after_its_start() {
        let (a, b) = a_start_and_a_slow_stop();
        let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
        for row in [&x, &y] {
            assert_eq!(row["status"], json!("pending"), "{row}");
            assert_eq!(row["active_since"], Value::Null, "{row}");
            assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
        }
    }

    /// After a slow-clock stop, B runs the timer 100s more. Merging A, which
    /// brings no event B lacks, leaves B exactly as it was — no phantom time
    /// from reading the slow stop before its start.
    #[test]
    fn store_import_merge_brings_no_phantom_time_from_a_slow_clock_stop() {
        let (a, mut b) = a_start_and_a_slow_stop();
        b.1.push(logged_s(
            21,
            "start",
            json!({ "interval_started": at_s("10:33:20") }),
            "10:33:20",
        ));
        b.1.push(logged_s(
            22,
            "stop",
            json!({ "tracked": "PT1M40S", "interval_started": at_s("10:33:20") }),
            "10:35:00",
        ));
        b.0 = crafted_row(json!({ "tracked_seconds": 100, "modified": at_s("10:35:00") }));
        let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(100), "{row}");
            assert_eq!(row["status"], json!("pending"), "{row}");
        }
    }

    /// The same latest event on both sides with different values — one copy
    /// took the other's row whole — is broken by a rule both sides compute
    /// alike, so the two converge on every later merge.
    #[test]
    fn store_import_merge_breaks_a_same_event_disagreement_alike_on_both_sides() {
        let ((ar, al), (br, bl)) = skewed_pairs().pop().expect("the equal pair");
        let (x, y) = both_ways((&ar, &al), (&br, &bl));
        assert_eq!(x["title"], y["title"], "{x} / {y}");
        assert_eq!(x["priority"], y["priority"], "{x} / {y}");
    }

    /// Two events at one instant: the tie breaks on the event id, the same
    /// way on both machines, so they converge instead of each keeping its own.
    #[test]
    fn store_import_merge_breaks_a_same_instant_tie_on_the_event_id() {
        let a_log = [
            added(),
            logged(7, "modify", json!({ "title": "a" }), "09:00"),
        ];
        let a_row = crafted_row(json!({ "title": "a", "modified": at("09:00") }));
        let b_log = [
            added(),
            logged(8, "modify", json!({ "title": "b" }), "09:00"),
        ];
        let b_row = crafted_row(json!({ "title": "b", "modified": at("09:00") }));
        let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
        assert_eq!(x["title"], json!("b"), "{x}");
        assert_eq!(y["title"], json!("b"), "{y}");
    }

    /// D185: the #177 `_rev` guard is skipped for a merged task. The two
    /// counters were minted on stores that never saw each other's writes, so a
    /// payload at a lower `_rev` is not a stale copy of this task — it is a
    /// different count of a different history, which is D183's reasoning for
    /// docs. The kept row takes `max(stored, payload) + 1`.
    #[test]
    fn store_import_merge_skips_the_rev_guard() {
        let e = Engine::open_in_memory().expect("open");
        let added = e
            .task_add(&json!({ "title": "the stored title" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        e.annotation_add(&json!({ "ref": sid, "body": "written here since" }))
            .expect("annotate");
        e.annotation_add(&json!({ "ref": sid, "body": "and again" }))
            .expect("annotate");
        let stored_rev = e.store_export(&json!({})).expect("export")["tasks"][0]["_rev"]
            .as_i64()
            .expect("_rev");
        assert!(stored_rev > 1, "the store must be ahead: {stored_rev}");

        let payload = json!({
            "tasks": [{
                "id": id,
                "short_id": sid,
                "title": "from the other machine",
                "modified": "2099-01-01T00:00:00Z",
                "_rev": 1,
                "annotations": [{ "body": "written over there" }],
            }],
        });
        let err = e
            .store_import(&payload)
            .expect_err("without merge the guard still bites");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);

        let mut merged = payload.clone();
        merged["merge"] = json!(true);
        let r = e.store_import(&merged).expect("a merge must not refuse");
        assert_eq!(
            r["merged"],
            json!([{
                "id": id,
                "took": "payload",
                "from_payload": ["title"],
                "from_store": [],
                "tracked_delta_seconds": 0,
            }]),
            "{r}"
        );

        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(
            after["tasks"][0]["_rev"],
            json!(stored_rev + 1),
            "max(stored, payload) + 1: {after}"
        );
        assert_eq!(
            after["tasks"][0]["annotations"]
                .as_array()
                .expect("annotations")
                .len(),
            3,
            "both sides' notes: {after}"
        );
    }

    /// D138's contract, pinned: without `merge` the payload stays authoritative
    /// about a known task's child rows — they are replaced wholesale — and a
    /// payload behind the stored `_rev` is still refused.
    #[test]
    fn store_import_without_merge_still_replaces_wholesale_and_guards_rev() {
        let e = Engine::open_in_memory().expect("open");
        let added = e.task_add(&json!({ "title": "the task" })).expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        e.annotation_add(&json!({ "ref": sid, "body": "written here" }))
            .expect("annotate");
        e.check_add(&json!({ "ref": sid, "body": "claimed here" }))
            .expect("check");
        e.tag_add(&json!({ "ref": sid, "tags": ["here"] }))
            .expect("tag");

        let stale = json!({ "tasks": [{
            "id": id, "short_id": sid, "title": "the task", "_rev": 1,
        }]});
        let err = e
            .store_import(&stale)
            .expect_err("a payload behind the stored _rev is still refused");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);

        let r = e
            .store_import(&json!({ "tasks": [{
                "id": id,
                "short_id": sid,
                "title": "the task",
                "_rev": 99,
                "annotations": [{ "body": "written over there" }],
                "checks": [{ "body": "claimed over there" }],
            }]}))
            .expect("import");
        assert_eq!(
            r["merged"],
            json!([]),
            "`merged` is always present, empty without the flag: {r}"
        );

        let after = e.store_export(&json!({})).expect("export");
        let t = &after["tasks"][0];
        assert_eq!(
            t["annotations"].as_array().expect("annotations").len(),
            1,
            "the payload replaces the notes wholesale: {t}"
        );
        assert_eq!(
            t["annotations"][0]["body"],
            json!("written over there"),
            "{t}"
        );
        assert_eq!(
            t["checks"].as_array().expect("checks").len(),
            1,
            "and the checks: {t}"
        );
        assert_eq!(t["checks"][0]["body"], json!("claimed over there"), "{t}");
        assert_eq!(t["tags"], json!([]), "and the tags: {t}");
    }

    /// D184 composes with D185: a merge can be rehearsed. The report names
    /// the side that would have won and the store is left byte-identical.
    #[test]
    fn store_import_merge_with_dry_run_writes_nothing() {
        let e = Engine::open_in_memory().expect("open");
        let added = e
            .task_add(&json!({ "title": "the stored title" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        let before = e.store_export(&json!({})).expect("export");

        let r = e
            .store_import(&json!({
                "merge": true,
                "dry_run": true,
                "tasks": [{
                    "id": id,
                    "short_id": sid,
                    "title": "the payload title",
                    "modified": "2099-01-01T00:00:00Z",
                    "annotations": [{ "body": "written over there" }],
                }],
            }))
            .expect("a dry merge");
        assert_eq!(r["dry_run"], json!(true), "{r}");
        assert_eq!(
            r["merged"],
            json!([{
                "id": id,
                "took": "payload",
                "from_payload": ["title"],
                "from_store": [],
                "tracked_delta_seconds": 0,
            }]),
            "{r}"
        );

        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(after, before, "a dry run must write nothing");
    }

    /// #84: the doc-branch counterpart to the test above. Restoring an OLDER
    /// export over a store whose doc has since been edited used to silently
    /// roll the doc's title, body and `rev` back to the stale snapshot — the
    /// upsert wrote `rev=excluded.rev` with no rewind guard, reopening the
    /// stale-`expected_rev` clobber D143 closed for `memory.import`. This
    /// pins that a stale doc payload is refused by name instead, and that
    /// the refusal writes NOTHING — the doc survives exactly as it was.
    #[test]
    fn store_import_refuses_a_stale_doc_rev_that_would_roll_back_its_body() {
        let e = Engine::open_in_memory().expect("open");
        let added = e
            .memory_add(&json!({ "title": "note", "body": "original text" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();

        // The "monday" backup: rev 0 (just added).
        let monday = e.store_export(&json!({})).expect("export");
        assert_eq!(monday["docs"][0]["_rev"], json!(0), "{monday}");

        // Two edits happen, each bumping `rev` past what the backup carries.
        e.memory_update(&json!({ "id": id, "body": "edit one" }))
            .expect("update");
        e.memory_update(&json!({ "id": id, "body": "edit two" }))
            .expect("update");
        let live = e.store_export(&json!({})).expect("export");
        assert_eq!(live["docs"][0]["_rev"], json!(2), "{live}");
        assert_eq!(live["docs"][0]["body"], json!("edit two"), "{live}");

        // Restoring the older backup must be refused, not silently applied.
        let err = e
            .store_import(&monday)
            .expect_err("an older doc _rev must not overwrite a newer one");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for needle in ["_rev 0", "_rev 2"] {
            assert!(err.message.contains(needle), "{}: {}", needle, err.message);
        }

        // The refusal wrote NOTHING: the doc's body and rev are exactly as
        // they were.
        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(after, live, "a refused import must not touch the store");
    }

    /// #84: an import at the SAME rev (re-importing a store's own export,
    /// D12) or a HIGHER one (a merge-target export carrying more edits than
    /// this store has seen) must still apply — the guard above only refuses
    /// a rev that would go BACKWARDS.
    #[test]
    fn store_import_still_accepts_a_doc_at_the_same_or_a_higher_rev() {
        let e = Engine::open_in_memory().expect("open");
        let added = e
            .memory_add(&json!({ "title": "note", "body": "v1" }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();

        // Same rev: re-importing a store's own export is a no-op, D12's
        // round trip.
        let doc = e.store_export(&json!({})).expect("export");
        e.store_import(&doc)
            .expect("an import at the same rev must still apply");
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            doc,
            "export -> import -> export stays identity"
        );

        // Higher rev: a payload naming the SAME doc at a rev ahead of what
        // is stored (the merge-target case: it came from a branch of this
        // same store that has since moved on) must apply too, updating the
        // row in place.
        let ahead = json!({
            "tasks": [],
            "docs": [{ "id": id, "title": "note", "body": "v2", "_rev": 5 }],
        });
        e.store_import(&ahead)
            .expect("an import at a higher rev must still apply");
        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(after["docs"][0]["_rev"], json!(5), "{after}");
        assert_eq!(after["docs"][0]["body"], json!("v2"), "{after}");
    }

    /// #800(a): a source names one doc (D174) — a payload `docs` array
    /// naming it twice used to insert the first entry and merge the second
    /// onto it (D183), so the document imported order-dependently. Refused
    /// whole, the same rule `memory.import` already enforces for its own
    /// `docs` array.
    #[test]
    fn store_import_refuses_a_duplicate_source_within_one_payload() {
        let e = Engine::open_in_memory().expect("open");
        let before = e.store_export(&json!({})).expect("export")["docs"]
            .as_array()
            .expect("docs")
            .len();

        let err = e
            .store_import(&json!({
                "tasks": [],
                "docs": [
                    {
                        "id": "0193aaaa-0000-7000-8000-0000000000f1",
                        "source": "docs/a.md",
                        "title": "first",
                        "body": "v1",
                    },
                    {
                        "id": "0193aaaa-0000-7000-8000-0000000000f2",
                        "source": "docs/a.md",
                        "title": "second",
                        "body": "v2",
                    },
                ],
            }))
            .expect_err("one source names one doc, so a payload cannot state it twice");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(
            err.message.contains("docs/a.md"),
            "the refusal must name the duplicated source: {}",
            err.message
        );
        assert_eq!(
            e.store_export(&json!({})).expect("export")["docs"]
                .as_array()
                .expect("docs")
                .len(),
            before,
            "a refused import writes nothing at all"
        );
    }

    /// #801(a): the precheck above reports a duplicated source once even
    /// when the payload repeats it MORE than twice, and names every
    /// duplicated source in the payload, in first-seen order — the
    /// `reported` set stops the naive `twice.contains()` scan from turning
    /// three-or-more repeats into a per-repeat linear search.
    #[test]
    fn store_import_reports_every_duplicate_source_once_in_first_seen_order() {
        let e = Engine::open_in_memory().expect("open");
        let mk = |n: usize, source: &str| {
            json!({
                "id": format!("0193aaaa-0000-7000-8000-{n:012}"),
                "source": source,
                "title": "note",
                "body": "v",
            })
        };
        let err = e
            .store_import(&json!({
                "tasks": [],
                "docs": [
                    mk(1, "docs/a.md"),
                    mk(2, "docs/b.md"),
                    mk(3, "docs/c.md"),
                    mk(4, "docs/a.md"),
                    mk(5, "docs/b.md"),
                    mk(6, "docs/c.md"),
                    mk(7, "docs/a.md"),
                    mk(8, "docs/b.md"),
                    mk(9, "docs/c.md"),
                ],
            }))
            .expect_err("a payload naming three sources three times each must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert_eq!(
            err.message,
            "store.import names the same source more than once: docs/a.md, docs/b.md, \
             docs/c.md — a source names one doc (D174), so send each file once",
            "each duplicated source names once, in first-seen order"
        );
    }

    /// #800(b): the D183 lookup above matches a payload doc by `source`, not
    /// by its own `id` — so that `id` can already be a DIFFERENT live doc
    /// here, under some other source. Folding it onto `kept_id` would merge
    /// two files into one row, so this is a `conflict`, not a merge.
    #[test]
    fn store_import_refuses_a_payload_id_that_names_a_different_live_doc() {
        const X: &str = "0193aaaa-0000-7000-8000-0000000000f3";
        const Y: &str = "0193aaaa-0000-7000-8000-0000000000f4";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [
                {
                    "id": X,
                    "source": "docs/a.md",
                    "title": "x",
                    "body": "x's text",
                },
                {
                    "id": Y,
                    "source": "docs/b.md",
                    "title": "y",
                    "body": "y's text",
                },
            ],
        }))
        .expect("seed the destination");
        let before = e.store_export(&json!({})).expect("export");

        let err = e
            .store_import(&json!({
                "tasks": [],
                "docs": [{
                    "id": X,
                    "source": "docs/b.md",
                    "title": "x, relabelled as y's file",
                    "body": "must not land anywhere",
                    "modified": "2026-09-03T00:00:00Z",
                }],
            }))
            .expect_err("X is itself a live doc here, not a second holder of Y's source");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for named in [X, Y, "docs/b.md"] {
            assert!(
                err.message.contains(named),
                "the refusal must name both docs and the source ({named}): {}",
                err.message
            );
        }
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            before,
            "a refused import writes nothing at all"
        );
    }

    /// D183: two machines that each ran `tasqx memory import docs/` hold one
    /// file under one `source` (D179) and two ids, because each store minted
    /// its own. D174 already says the source IS the doc's identity, so the
    /// arriving row is the same doc, not a second holder to refuse — and the
    /// later `modified` carries the text, the way the later edit does
    /// everywhere else.
    #[test]
    fn store_import_merges_a_doc_onto_the_one_holding_its_source_when_the_payload_is_newer() {
        const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a1";
        const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b1";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": OURS,
                "source": "docs/a.md",
                "title": "this store's spelling",
                "body": "the copy imported here",
                "modified": "2026-09-01T00:00:00Z",
                "_rev": 3,
            }],
        }))
        .expect("seed the destination");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "docs": [{
                    "id": THEIRS,
                    "source": "docs/a.md",
                    "title": "the other machine's spelling",
                    "body": "the copy imported there, later",
                    "modified": "2026-09-02T00:00:00Z",
                    "_rev": 0,
                }],
            }))
            .expect("a doc whose source another id holds must merge, not conflict");

        assert_eq!(r["docs_imported"], json!(1), "{r}");
        assert_eq!(
            r["docs_merged"],
            json!([{
                "source": "docs/a.md",
                "kept_id": OURS,
                "dropped_id": THEIRS,
                "took": "payload",
            }]),
            "every merge is reported, with both ids and which copy won: {r}"
        );

        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(
            after["docs"].as_array().expect("docs").len(),
            1,
            "one source is one doc (D174): {after}"
        );
        assert_eq!(after["docs"][0]["id"], json!(OURS), "{after}");
        assert_eq!(
            after["docs"][0]["body"],
            json!("the copy imported there, later"),
            "the later `modified` carries the text: {after}"
        );
        assert_eq!(
            after["docs"][0]["title"],
            json!("the other machine's spelling"),
            "{after}"
        );
        assert_eq!(
            after["docs"][0]["_rev"],
            json!(4),
            "a text-changing write bumps the kept row's own counter (D143): {after}"
        );

        let err = e
            .memory_get(&json!({ "id": THEIRS }))
            .expect_err("the payload's id is dropped, not stored beside the one it merged onto");
        assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
    }

    /// The other half of D183's tiebreak: a payload no newer than the row
    /// already here changes nothing — the merge is still reported, because the
    /// caller's id was dropped either way.
    #[test]
    fn store_import_keeps_the_stored_doc_when_the_payload_is_older_or_equal() {
        const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a2";
        const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b2";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": OURS,
                "source": "docs/a.md",
                "title": "kept",
                "body": "the copy this store already has",
                "modified": "2026-09-02T00:00:00Z",
                "_rev": 3,
            }],
        }))
        .expect("seed the destination");
        let before = e.store_export(&json!({})).expect("export");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "docs": [{
                    "id": THEIRS,
                    "source": "docs/a.md",
                    "title": "older",
                    "body": "the copy imported there, earlier",
                    "modified": "2026-09-01T00:00:00Z",
                    "_rev": 99,
                }],
            }))
            .expect("import");

        assert_eq!(
            r["docs_merged"],
            json!([{
                "source": "docs/a.md",
                "kept_id": OURS,
                "dropped_id": THEIRS,
                "took": "store",
            }]),
            "{r}"
        );
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            before,
            "an older payload must not touch the row, not even its rev — a high \
             `_rev` on an independently minted row is not a later edit"
        );
    }

    /// Idempotence, the rule every other section of this method follows: the
    /// same document imported twice leaves the store exactly as the first run
    /// left it. The second run still REPORTS the merge — the report is about
    /// the payload id that was dropped, not about bytes that changed.
    #[test]
    fn store_import_of_the_same_merged_document_twice_is_a_no_op() {
        const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a3";
        const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b3";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": OURS,
                "source": "docs/a.md",
                "title": "ours",
                "body": "v1",
                "modified": "2026-09-01T00:00:00Z",
            }],
        }))
        .expect("seed the destination");
        let payload = json!({
            "tasks": [],
            "docs": [{
                "id": THEIRS,
                "source": "docs/a.md",
                "title": "theirs",
                "body": "v2",
                "modified": "2026-09-02T00:00:00Z",
            }],
        });

        e.store_import(&payload).expect("first import");
        let once = e.store_export(&json!({})).expect("export");

        let r = e.store_import(&payload).expect("second import");
        assert_eq!(
            r["docs_merged"][0]["took"],
            json!("store"),
            "the second run finds its own text already here, at the same instant: {r}"
        );
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            once,
            "importing the same document twice must change nothing the second time"
        );
    }

    /// A payload doc the store ALREADY holds under the SAME id is untouched by
    /// D183 — it is not a second holder of anything, so #84's rewind guard is
    /// still the rule that decides it.
    #[test]
    fn store_import_same_id_doc_still_goes_through_the_rev_guard() {
        const ID: &str = "0193aaaa-0000-7000-8000-0000000000a4";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": ID,
                "source": "docs/a.md",
                "title": "note",
                "body": "v2",
                "modified": "2026-09-01T00:00:00Z",
                "_rev": 2,
            }],
        }))
        .expect("seed");

        let err = e
            .store_import(&json!({
                "tasks": [],
                "docs": [{
                    "id": ID,
                    "source": "docs/a.md",
                    "title": "note",
                    "body": "v1",
                    "modified": "2026-09-09T00:00:00Z",
                    "_rev": 1,
                }],
            }))
            .expect_err("a stale _rev on the doc's OWN id is still a conflict");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert_eq!(
            e.store_export(&json!({})).expect("export")["docs"][0]["body"],
            json!("v2"),
            "the refusal wrote nothing"
        );
    }

    /// D243: a merge of a doc this store holds under the SAME id lets the
    /// later `modified` decide, never `_rev` — the two stores minted their
    /// counters independently (D185's reasoning, one table over). Seeds the
    /// store at `_rev` 22 and merges a payload copy onto it.
    fn merge_same_id_doc(payload_rev: i64, payload_modified: &str) -> (Engine, Value) {
        const ID: &str = "0193aaaa-0000-7000-8000-0000000000a6";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": ID,
                "source": "docs/a.md",
                "title": "this store's title",
                "body": "this store's body",
                "modified": "2026-09-02T00:00:00Z",
                "_rev": 22,
            }],
        }))
        .expect("seed");
        let before = e.store_export(&json!({})).expect("export");
        let r = e
            .store_import(&json!({
                "merge": true,
                "tasks": [],
                "docs": [{
                    "id": ID,
                    "source": "docs/a.md",
                    "title": "the other store's title",
                    "body": "the other store's body",
                    "modified": payload_modified,
                    "_rev": payload_rev,
                }],
            }))
            .expect("a merge never refuses a doc over its `_rev`");
        assert_eq!(
            r["docs_merged"],
            json!([]),
            "one id is not two identities: {r}"
        );
        (e, before)
    }

    #[test]
    fn store_import_merge_takes_a_later_same_id_doc_despite_a_lower_rev() {
        let (e, _) = merge_same_id_doc(21, "2026-09-03T00:00:00Z");
        let doc = &e.store_export(&json!({})).expect("export")["docs"][0];
        assert_eq!(doc["body"], json!("the other store's body"), "{doc}");
        assert_eq!(doc["title"], json!("the other store's title"), "{doc}");
        assert_eq!(
            doc["_rev"],
            json!(23),
            "the kept row's own counter, one past where it stood (D143): {doc}"
        );
    }

    #[test]
    fn store_import_merge_keeps_a_newer_same_id_doc_against_a_higher_rev() {
        let (e, before) = merge_same_id_doc(99, "2026-09-01T00:00:00Z");
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            before,
            "an older payload must not overwrite a newer local edit, whatever its `_rev`"
        );
    }

    #[test]
    fn store_import_merge_keeps_the_stored_same_id_doc_on_a_modified_tie() {
        let (e, before) = merge_same_id_doc(30, "2026-09-02T00:00:00Z");
        assert_eq!(
            e.store_export(&json!({})).expect("export"),
            before,
            "a tie keeps the store's copy"
        );
    }

    /// D181 built the remap seam for exactly this: a link naming the payload's
    /// doc id has to land on the row this store kept, or the restored graph
    /// points at a doc nobody here holds. Its events follow the same table.
    #[test]
    fn a_link_to_a_merged_doc_follows_the_kept_id() {
        const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a5";
        const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b5";
        const TASK: &str = "0193aaaa-0000-7000-8000-0000000000c5";
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000d5";
        const EVENT: &str = "0193aaaa-0000-7000-8000-0000000000e5";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": OURS,
                "source": "docs/a.md",
                "title": "ours",
                "body": "v1",
                "modified": "2026-09-01T00:00:00Z",
            }],
        }))
        .expect("seed the destination");

        e.store_import(&json!({
            "tasks": [{ "id": TASK, "short_id": 40, "title": "cites the doc" }],
            "docs": [{
                "id": THEIRS,
                "source": "docs/a.md",
                "title": "theirs",
                "body": "v2",
                "modified": "2026-09-02T00:00:00Z",
            }],
            "links": [{
                "id": LINK,
                "from": format!("task:{TASK}"),
                "to": format!("memory:{THEIRS}"),
                "relation": "references",
            }],
            "events": [{
                "id": EVENT,
                "entity": "doc",
                "entity_id": THEIRS,
                "op": "memory.update",
                "ts": "2026-09-02T00:00:00Z",
            }],
        }))
        .expect("import");

        let links = e.link_list(&json!({})).expect("link.list");
        assert_eq!(
            links["links"][0]["to"],
            json!(format!("memory:{OURS}")),
            "the end must follow the merge onto the row this store kept: {links}"
        );
        let events = e
            .event_list(&json!({ "entity": "doc" }))
            .expect("event.list");
        assert!(
            events["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|ev| ev["id"] == json!(EVENT) && ev["entity_id"] == json!(OURS)),
            "the merged doc's history must land under the id that kept the source: {events}"
        );
    }

    /// #800(c): a staged link EVENT's `entity_id` follows `link_remap` (pass
    /// 2c, the twin-link table), but its own `payload` also spells the edge's
    /// ends as free-standing `from`/`to` strings, which that remap never
    /// touches. A doc end D183's docs pass merged away must be rewritten
    /// there too, or the replayed history still names an id nobody here
    /// holds.
    #[test]
    fn a_staged_link_event_names_the_kept_doc_in_its_payload() {
        const KEPT: &str = "0193aaaa-0000-7000-8000-0000000000f5";
        const DROPPED: &str = "0193aaaa-0000-7000-8000-0000000000f6";
        const TASK: &str = "0193aaaa-0000-7000-8000-0000000000f7";
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000f8";
        const EVENT: &str = "0193aaaa-0000-7000-8000-0000000000f9";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": KEPT,
                "source": "docs/a.md",
                "title": "kept",
                "body": "v1",
                "modified": "2026-09-01T00:00:00Z",
            }],
        }))
        .expect("seed the destination");

        let r = e
            .store_import(&json!({
                "tasks": [{ "id": TASK, "short_id": 41, "title": "cites the doc" }],
                "docs": [{
                    "id": DROPPED,
                    "source": "docs/a.md",
                    "title": "dropped",
                    "body": "v2",
                    "modified": "2026-09-02T00:00:00Z",
                }],
                "links": [{
                    "id": LINK,
                    "from": format!("task:{TASK}"),
                    "to": format!("memory:{DROPPED}"),
                    "relation": "references",
                }],
                "events": [{
                    "id": EVENT,
                    "entity": "link",
                    "entity_id": LINK,
                    "op": "link.add",
                    "payload": {
                        "from": format!("task:{TASK}"),
                        "to": format!("memory:{DROPPED}"),
                        "relation": "references",
                    },
                    "ts": "2026-09-02T00:00:00Z",
                }],
            }))
            .expect("import");
        assert_eq!(r["docs_merged"][0]["kept_id"], json!(KEPT), "{r}");

        let events = e
            .event_list(&json!({ "entity": "link" }))
            .expect("event.list");
        let events = events["events"].as_array().expect("events array");
        let stored = events
            .iter()
            .find(|ev| ev["id"] == json!(EVENT))
            .expect("the staged event lands under its own id");
        assert_eq!(
            stored["payload"]["to"],
            json!(format!("memory:{KEPT}")),
            "the payload must name the doc that kept the source, not the one the merge \
             dropped: {stored}"
        );
        assert_eq!(
            stored["payload"]["from"],
            json!(format!("task:{TASK}")),
            "a non-memory end is left exactly as given: {stored}"
        );
    }

    /// #88: a lowercase-`z` stamp must sort by instant, not by bytes.
    #[test]
    fn store_import_normalises_a_foreign_doc_stamp_so_memory_list_orders_by_instant() {
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [
                {
                    "id": "0193aaaa-0000-7000-8000-00000000000a",
                    "title": "earlier, lowercase z",
                    "body": "a",
                    "modified": "2026-01-01T00:00:10z",
                },
                {
                    "id": "0193aaaa-0000-7000-8000-00000000000b",
                    "title": "later, canonical",
                    "body": "b",
                    "modified": "2026-01-01T00:00:10.1Z",
                },
            ],
        }))
        .expect("import");

        let listed = e.memory_list(&json!({})).expect("list");
        let ids: Vec<&str> = listed["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .map(|d| d["id"].as_str().expect("id"))
            .collect();
        assert_eq!(
            ids,
            vec![
                "0193aaaa-0000-7000-8000-00000000000b",
                "0193aaaa-0000-7000-8000-00000000000a",
            ],
            "the doc modified later must list first, regardless of the imported stamp's case: \
             {listed}"
        );
    }

    /// #88: an offset stamp (`+00:00` rather than `Z`) is unambiguous —
    /// `parse_when`'s RFC3339 branch reads it and re-serializes to the
    /// canonical form, the same as a task's `created`/`modified` already do.
    #[test]
    fn store_import_normalises_a_doc_stamp_carrying_an_explicit_offset() {
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": "0193aaaa-0000-7000-8000-00000000000c",
                "title": "offset stamp",
                "body": "c",
                "created": "2026-01-01T02:00:10+02:00",
                "modified": "2026-01-01T02:00:10+02:00",
            }],
        }))
        .expect("import");

        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(
            after["docs"][0]["created"],
            json!("2026-01-01T00:00:10Z"),
            "an offset stamp must normalise to the UTC instant it names: {after}"
        );
        assert_eq!(after["docs"][0]["modified"], json!("2026-01-01T00:00:10Z"));
    }

    /// #88: unparsable is refused the same way a task's `created`/`modified`
    /// already are (`import_field`) — not silently stored and not silently
    /// replaced with `now`.
    #[test]
    fn store_import_refuses_a_doc_with_an_unparsable_modified_stamp() {
        let e = Engine::open_in_memory().expect("open");
        let err = e
            .store_import(&json!({
                "tasks": [],
                "docs": [{ "title": "bad stamp", "body": "d", "modified": "not-a-date" }],
            }))
            .expect_err("an unparsable modified stamp must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(
            err.message.contains("modified"),
            "must name the field: {}",
            err.message
        );
        let after = e.store_export(&json!({})).expect("export");
        assert_eq!(
            after["docs"].as_array().map(Vec::len),
            Some(0),
            "a refused import must write nothing: {after}"
        );
    }

    /// #176: `store.export` carried no event log at all, so a store restored
    /// from a backup answered `chart heatmap`/`chart throughput` (both of
    /// which read `event.list`, see `tasqx-cli/src/chart.rs`) as if no task
    /// had ever been completed — while `task.list status:done` still counted
    /// every one of them, because task rows round-tripped fine. This pins
    /// that the `done` event survives an export/import cycle into a FRESH
    /// store, which is the whole of what a restore promises.
    #[test]
    fn store_export_carries_the_event_log_so_a_restore_keeps_its_done_history() {
        let e = Engine::open_in_memory().expect("open");
        let added = e.task_add(&json!({ "title": "ship it" })).expect("add");
        let sid = added["short_id"].as_i64().expect("short_id");
        e.task_start(&json!({ "ref": sid })).expect("start");
        e.task_stop(&json!({ "ref": sid })).expect("stop");
        e.task_done(&json!({ "ref": sid })).expect("done");

        let doc = e.store_export(&json!({})).expect("export");
        let events = doc["events"].as_array().expect("events array");
        let ops: Vec<&str> = events
            .iter()
            .map(|ev| ev["op"].as_str().expect("op is a string"))
            .collect();
        assert!(
            ops.contains(&"done"),
            "the export must carry the `done` event: {ops:?}"
        );

        let fresh = Engine::open_in_memory().expect("open fresh");
        let imported = fresh.store_import(&doc).expect("import");
        assert!(imported["events_imported"].as_i64().unwrap() >= events.len() as i64);

        let restored_ops: Vec<Value> = fresh
            .event_list(&json!({ "entity": "task", "limit": 100 }))
            .expect("event.list")["events"]
            .as_array()
            .expect("events")
            .iter()
            .map(|ev| ev["op"].clone())
            .collect();
        assert!(
            restored_ops.contains(&json!("done")),
            "a restored store must still be able to answer `chart heatmap`'s question: {restored_ops:?}"
        );
    }

    /// #1116/D207: a restore that cannot be checked is a restore nobody can
    /// trust. Exporting a real store and importing it into a fresh one gave
    /// back fewer annotations and MORE events, beside an unfiltered export
    /// reporting `dropped_events: 6` — every difference intended, none of
    /// them stated. Pinned here: everything that travels comes back exactly
    /// (the restored store exports the same document), and every row that
    /// does not is counted on the side that left it out.
    #[test]
    fn a_round_trip_restores_everything_and_counts_what_it_leaves_out() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "work", "description": "the job" }))
            .expect("project");
        let a = e
            .task_add(&json!({ "title": "A", "project": "work", "tags": ["x"] }))
            .expect("add A");
        let b = e.task_add(&json!({ "title": "B" })).expect("add B");
        let (a_sid, b_sid) = (a["short_id"].clone(), b["short_id"].clone());
        e.dependency_add(&json!({ "ref": a_sid, "depends_on": b_sid }))
            .expect("dep");
        e.check_add(&json!({ "ref": a_sid, "body": "it works" }))
            .expect("check");
        let kept = e
            .annotation_add(&json!({ "ref": a_sid, "body": "first draft" }))
            .expect("note")["annotation"]["id"]
            .clone();
        e.annotation_update(&json!({ "ref": a_sid, "annotation_id": kept, "body": "edited" }))
            .expect("edit");
        let gone = e
            .annotation_add(&json!({ "ref": a_sid, "body": "a mistake" }))
            .expect("note")["annotation"]["id"]
            .clone();
        e.annotation_remove(&json!({ "ref": a_sid, "annotation_id": gone }))
            .expect("remove");
        e.task_start(&json!({ "ref": b_sid })).expect("timer");
        let r = e
            .task_add(&json!({ "title": "R", "recurrence": "every week" }))
            .expect("recurring");
        e.task_done(&json!({ "ref": r["short_id"].clone() }))
            .expect("done spawns the next");
        e.memory_add(&json!({ "title": "kept doc", "body": "k", "project": "work" }))
            .expect("doc");
        let removed_doc = e
            .memory_add(&json!({ "title": "gone doc", "body": "g" }))
            .expect("doc")["id"]
            .clone();
        e.memory_remove(&json!({ "id": removed_doc }))
            .expect("remove doc");

        let dir = file_dir("round-trip");
        let doc = e.store_export(&json!({})).expect("export");
        // The tombstone of the removed note, and the `memory.add` naming the
        // removed doc's title (D197: only its removal travels), are left out
        // — and counted: the second in the document, both in `out_path`'s
        // answer, which is not the document and so may count what changes.
        assert_eq!(doc["dropped_events"], json!(1), "{doc}");
        let answer = |e: &Engine, name: &str| {
            let out = dir.join(name);
            e.store_export(&json!({ "out_path": out.to_str().unwrap() }))
                .expect("export to a file")
        };
        let first = answer(&e, "first.json");
        assert_eq!(first["removed_annotations"], json!(1), "{first}");
        assert_eq!(first["dropped_events"], json!(1), "{first}");
        assert_eq!(first["skipped_events"], json!(0), "{first}");
        for key in ["removed_annotations", "skipped_events"] {
            assert!(doc.get(key).is_none(), "{key} would break D12's identity");
        }

        let fresh = Engine::open_in_memory().expect("open fresh");
        let imported = fresh.store_import(&doc).expect("import");
        let events = doc["events"].as_array().expect("events").len() as i64;
        assert_eq!(imported["events_imported"], json!(events), "{imported}");
        // One `import` per task and per project, one `memory.add` per doc:
        // the restore's own record of itself, on top of what it carried in.
        let logged = doc["tasks"].as_array().unwrap().len()
            + doc["projects"].as_array().unwrap().len()
            + doc["docs"].as_array().unwrap().len();
        assert_eq!(imported["events_logged"], json!(logged), "{imported}");

        let again = fresh.store_export(&json!({})).expect("re-export");
        // `urgency` is scored at the instant of each export, not stored.
        let unscored = |d: &Value| {
            let mut tasks = d["tasks"].clone();
            for t in tasks.as_array_mut().unwrap() {
                t.as_object_mut().unwrap().remove("urgency");
            }
            tasks
        };
        assert_eq!(unscored(&doc), unscored(&again), "tasks did not round-trip");
        for key in ["projects", "docs", "links", "events", "default_project"] {
            assert_eq!(doc[key], again[key], "{key} did not round-trip");
        }
        // The second hop leaves out exactly what the import logged, and has
        // no tombstone or removed doc of its own to leave out.
        let second = answer(&fresh, "second.json");
        assert_eq!(second["skipped_events"], json!(logged), "{second}");
        assert_eq!(second["removed_annotations"], json!(0), "{second}");
        assert_eq!(second["dropped_events"], json!(0), "{second}");
    }

    /// #179: a document with no `docs` section at all (a pre-D41 export, or a
    /// typo that moved the array under the wrong key) used to import
    /// indistinguishably from one that declared an EMPTY `docs` section — both
    /// answered `docs_imported: 0`, silently. `docs_declared` is the signal a
    /// human surface (verbs.rs::run_import) needs to tell the two apart.
    #[test]
    fn store_import_reports_whether_the_document_declared_a_docs_section() {
        let no_section = Engine::open_in_memory().expect("open");
        let r = no_section
            .store_import(&json!({ "tasks": [] }))
            .expect("import with no docs key");
        assert_eq!(r["docs_imported"], json!(0), "{r}");
        assert_eq!(
            r["docs_declared"],
            json!(false),
            "no `docs` key at all must be reported as undeclared: {r}"
        );
        // D181: a document written before the `links` section existed carries
        // no such key either, and imports exactly as it did — the counter is
        // present and zero, never absent.
        assert_eq!(
            r["links_imported"],
            json!(0),
            "a legacy document restores no links, and says so: {r}"
        );

        let empty_section = Engine::open_in_memory().expect("open");
        let r = empty_section
            .store_import(&json!({ "tasks": [], "docs": [] }))
            .expect("import with an empty docs array");
        assert_eq!(r["docs_imported"], json!(0), "{r}");
        assert_eq!(
            r["docs_declared"],
            json!(true),
            "an explicit empty `docs` array must be reported as declared: {r}"
        );
    }

    /// D190/#767: a destination that already carries a non-empty description
    /// for a project keeps it — an import used to overwrite it unconditionally,
    /// which is how two machines merging their stores silently lost whichever
    /// side wrote its description second. The dropped text is reported.
    #[test]
    fn store_import_keeps_a_local_project_description_and_reports_the_conflict() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "the local one" }))
            .expect("seed a local project with a description");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "B's tasqx description" }],
            }))
            .expect("import");

        assert_eq!(
            r["project_description_conflicts"],
            json!([{ "name": "tasqx", "dropped": "B's tasqx description" }]),
            "{r}"
        );
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("the local one"),
            "the local description must survive the import: {projects:?}"
        );
    }

    /// The other half of D190: a destination that has no description yet, or
    /// an explicitly empty one, has nothing to lose — the payload's text is
    /// taken, and nothing is reported, because nothing was dropped.
    #[test]
    fn store_import_takes_the_payload_description_when_local_is_empty() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx" }))
            .expect("seed a local project with no description");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "from the payload" }],
            }))
            .expect("import");

        assert_eq!(r["project_description_conflicts"], json!([]), "{r}");
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("from the payload"),
            "{projects:?}"
        );
    }

    /// A payload whose description happens to match the local one word for
    /// word is not a conflict — nothing was actually dropped.
    #[test]
    fn store_import_reports_no_conflict_for_an_identical_description() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "same everywhere" }))
            .expect("seed");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "same everywhere" }],
            }))
            .expect("import");

        assert_eq!(r["project_description_conflicts"], json!([]), "{r}");
    }

    /// Review finding: a whitespace-only local description used to count as
    /// "real" (`!d.is_empty()`), so it blocked a genuine payload description
    /// from ever landing. `opt_str_nonempty` only refuses the exact empty
    /// string, so `"   "` reaches the destination as ordinary content — this
    /// proves it is treated as blank here instead.
    #[test]
    fn store_import_takes_the_payload_description_over_a_whitespace_only_local_one() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "   " }))
            .expect("seed a local project with a whitespace-only description");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "a real description" }],
            }))
            .expect("import");

        assert_eq!(
            r["project_description_conflicts"],
            json!([]),
            "a whitespace-only local description is not real content to protect: {r}"
        );
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("a real description"),
            "{projects:?}"
        );
    }

    /// The other half of the same finding: a whitespace-only PAYLOAD
    /// description must not overwrite a real local one, and must not be
    /// reported as a conflict either — there is no real text on the payload's
    /// side to have lost.
    #[test]
    fn store_import_keeps_a_real_local_description_over_a_whitespace_only_payload_one() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "the real one" }))
            .expect("seed");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "   " }],
            }))
            .expect("import");

        assert_eq!(
            r["project_description_conflicts"],
            json!([]),
            "a whitespace-only payload description carries nothing to drop: {r}"
        );
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("the real one"),
            "{projects:?}"
        );
    }

    /// A payload project that names no `description` at all carries nothing to
    /// take — the local description, whatever it is, is left exactly as it
    /// was, and nothing is reported because nothing was dropped.
    #[test]
    fn store_import_keeps_local_description_when_the_payload_sends_none() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "kept" }))
            .expect("seed");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx" }],
            }))
            .expect("import");

        assert_eq!(r["project_description_conflicts"], json!([]), "{r}");
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(projects[0]["description"], json!("kept"), "{projects:?}");
    }

    /// A project the destination has never heard of is a plain creation, not a
    /// conflict — there is no local text for the payload's to lose against.
    #[test]
    fn store_import_creates_a_new_project_with_the_payload_description() {
        let e = Engine::open_in_memory().expect("open");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "brand-new", "description": "minted here" }],
            }))
            .expect("import");

        assert_eq!(r["project_description_conflicts"], json!([]), "{r}");
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("minted here"),
            "{projects:?}"
        );
    }

    /// D184: a dry run reports the conflict exactly as a real import would,
    /// then rolls back — the caller must see it in `--dry-run` before it
    /// happens for real, the same rule `renumbered` and `docs_merged` follow.
    #[test]
    fn store_import_dry_run_reports_a_project_description_conflict_and_writes_nothing() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "tasqx", "description": "the local one" }))
            .expect("seed");

        let r = e
            .store_import(&json!({
                "tasks": [],
                "projects": [{ "name": "tasqx", "description": "the payload one" }],
                "dry_run": true,
            }))
            .expect("dry run");

        assert_eq!(
            r["project_description_conflicts"],
            json!([{ "name": "tasqx", "dropped": "the payload one" }]),
            "{r}"
        );
        let projects = e.store_export(&json!({})).expect("export")["projects"]
            .as_array()
            .expect("projects array")
            .clone();
        assert_eq!(
            projects[0]["description"],
            json!("the local one"),
            "a dry run must not write anything: {projects:?}"
        );
    }

    /// D184: `dry_run` runs the whole import — renumbering (D177), a doc merge
    /// (D183), a link (D181) — and rolls the transaction back. The answer
    /// must name every one of those outcomes exactly as a real import would,
    /// while the store itself, its event log and the payload's own ids are
    /// left exactly as they were.
    #[test]
    fn store_import_dry_run_reports_everything_and_writes_nothing() {
        const DEST_TASK: &str = "0193aaaa-0000-7000-8000-0000000000d1";
        const DEST_DOC: &str = "0193aaaa-0000-7000-8000-0000000000d2";
        const PAYLOAD_TASK: &str = "0193aaaa-0000-7000-8000-0000000000d3";
        const PAYLOAD_DOC: &str = "0193aaaa-0000-7000-8000-0000000000d4";
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000d5";

        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [{ "id": DEST_TASK, "short_id": 1, "title": "destination task" }],
            "docs": [{
                "id": DEST_DOC,
                "source": "docs/a.md",
                "title": "this store's spelling",
                "body": "the copy already here",
                "modified": "2026-09-01T00:00:00Z",
                "_rev": 1,
            }],
        }))
        .expect("seed the destination");

        let payload = json!({
            // Collides with DEST_TASK's short_id, so it must renumber.
            "tasks": [{ "id": PAYLOAD_TASK, "short_id": 1, "title": "payload task" }],
            // Collides with DEST_DOC's source, newer `modified`, so it must merge.
            "docs": [{
                "id": PAYLOAD_DOC,
                "source": "docs/a.md",
                "title": "the other machine's spelling",
                "body": "the newer copy",
                "modified": "2026-09-02T00:00:00Z",
                "_rev": 0,
            }],
            "links": [{
                "id": LINK,
                "from": format!("task:{PAYLOAD_TASK}"),
                "to": format!("memory:{PAYLOAD_DOC}"),
                "relation": "references",
            }],
        });

        let before = e.store_export(&json!({})).expect("export before dry run");
        let events_before =
            e.event_list(&json!({ "limit": 1000 })).expect("event.list")["count"].clone();

        let mut dry = payload.clone();
        dry["dry_run"] = json!(true);
        let r = e.store_import(&dry).expect("dry run");

        assert_eq!(r["dry_run"], json!(true), "{r}");
        assert_eq!(
            r["renumbered"].as_array().expect("renumbered array").len(),
            1,
            "{r}"
        );
        assert_eq!(
            r["docs_merged"]
                .as_array()
                .expect("docs_merged array")
                .len(),
            1,
            "{r}"
        );
        assert_eq!(r["links_imported"], json!(1), "{r}");

        let after = e.store_export(&json!({})).expect("export after dry run");
        assert_eq!(
            after, before,
            "a dry run must leave the store byte-identical"
        );
        let events_after =
            e.event_list(&json!({ "limit": 1000 })).expect("event.list")["count"].clone();
        assert_eq!(
            events_after, events_before,
            "no event survives a rolled-back transaction"
        );
        assert_eq!(
            e.task_get(&json!({ "ref": PAYLOAD_TASK }))
                .unwrap_err()
                .code,
            ErrorCode::NotFound,
            "the payload's task was never kept"
        );

        // The same document, for real, must report the same outcomes.
        let real = e.store_import(&payload).expect("real run");
        assert_eq!(real["renumbered"], r["renumbered"], "{real}");
        assert_eq!(real["docs_merged"], r["docs_merged"], "{real}");
        assert_eq!(real["links_imported"], r["links_imported"], "{real}");
        assert_eq!(real["dry_run"], json!(false), "{real}");
    }

    /// #801(b): a payload doc with no `id` of its own mints one to merge
    /// under (D183) — under a rolled-back `dry_run` (D184) that id is
    /// undone, and a real run mints a DIFFERENT one, so `dropped_id` used
    /// to name a different, made-up id on each run. `docs_merged` must
    /// report `dropped_id: null` instead, so a dry run and the real run it
    /// previews agree.
    #[test]
    fn store_import_dry_run_and_real_run_agree_on_docs_merged_for_a_doc_without_id() {
        const DEST_DOC: &str = "0193aaaa-0000-7000-8000-0000000000f5";
        let e = Engine::open_in_memory().expect("open");
        e.store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": DEST_DOC,
                "source": "docs/a.md",
                "title": "this store's spelling",
                "body": "the copy already here",
                "modified": "2026-09-01T00:00:00Z",
                "_rev": 1,
            }],
        }))
        .expect("seed the destination");

        // No `id` at all — the payload leaves it to be minted.
        let payload = json!({
            "tasks": [],
            "docs": [{
                "source": "docs/a.md",
                "title": "the other machine's spelling",
                "body": "the newer copy",
                "modified": "2026-09-02T00:00:00Z",
            }],
        });

        let mut dry = payload.clone();
        dry["dry_run"] = json!(true);
        let previewed = e.store_import(&dry).expect("dry run");
        let real = e.store_import(&payload).expect("real run");

        assert_eq!(
            previewed["docs_merged"][0]["dropped_id"],
            json!(null),
            "a payload doc without an id must report a null dropped_id, not a minted one: \
             {previewed}"
        );
        assert_eq!(
            previewed["docs_merged"], real["docs_merged"],
            "a dry run must preview exactly what the real run then reports"
        );
    }

    /// D184: a refusal surfaces on a dry run exactly as it does on a real one
    /// — the transaction never reaches its rollback-or-commit line at all.
    #[test]
    fn store_import_dry_run_still_refuses_what_the_real_run_refuses() {
        let e = Engine::open_in_memory().expect("open");
        const FIRST: &str = "0193aaaa-0000-7000-8000-0000000000e1";
        const SECOND: &str = "0193aaaa-0000-7000-8000-0000000000e2";
        let err = e
            .store_import(&json!({
                "dry_run": true,
                "tasks": [
                    { "id": FIRST, "short_id": 9, "title": "first" },
                    { "id": SECOND, "short_id": 9, "title": "second" },
                ],
            }))
            .expect_err("one short_id cannot address two tasks, dry run or not");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert_eq!(
            exported_task_count(&e),
            0,
            "a refused document writes nothing"
        );
    }

    /// `dry_run` guards a real write, so a value that is not a boolean is
    /// refused rather than coerced — the same rule `opt_bool` enforces
    /// everywhere else.
    #[test]
    fn store_import_refuses_a_non_boolean_dry_run() {
        let e = Engine::open_in_memory().expect("open");
        let err = e
            .store_import(&json!({ "tasks": [], "dry_run": "true" }))
            .expect_err("a string is not a boolean");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(err.message.contains("dry_run"), "{}", err.message);
    }

    /// D181: the `links` table used to be left out of the archive entirely, so
    /// a full backup restored with no graph edges at all — beside an event log
    /// that described every edge that was supposed to be there. The document
    /// carries the rows now, and a restore reproduces them one for one.
    #[test]
    fn store_export_then_import_reproduces_every_link_row() {
        let a = Engine::open_in_memory().expect("open");
        let one = a.task_add(&json!({ "title": "one" })).expect("add");
        let two = a.task_add(&json!({ "title": "two" })).expect("add");
        let doc = a
            .memory_add(&json!({ "title": "the ruling", "body": "why it is so" }))
            .expect("doc");
        let doc_ref = format!("memory:{}", doc["id"].as_str().expect("doc id"));
        a.link_add(&json!({
            "from": one["short_id"].clone(),
            "to": two["short_id"].clone(),
            "relation": "references",
        }))
        .expect("task -> task");
        a.link_add(&json!({
            "from": two["short_id"].clone(),
            "to": doc_ref,
            "relation": "derived_from",
            "metadata": { "why": "the note" },
        }))
        .expect("task -> doc");

        let document = a.store_export(&json!({})).expect("export");
        assert_eq!(
            document["links"].as_array().expect("links array").len(),
            2,
            "an unfiltered export carries every row: {document}"
        );
        assert_eq!(document["dropped_links"], json!(0), "{document}");

        let b = Engine::open_in_memory().expect("open");
        let r = b.store_import(&document).expect("import");
        assert_eq!(r["links_imported"], json!(2), "{r}");

        let links = |e: &Engine| e.link_list(&json!({})).expect("link.list")["links"].clone();
        assert_eq!(
            links(&b),
            links(&a),
            "every link row comes back whole — id, both ends, relation and metadata"
        );
        // And the document the restored store writes is the one it was handed:
        // D12's round trip now covers the graph's edges too.
        assert_eq!(
            b.store_export(&json!({})).expect("re-export")["links"],
            document["links"],
            "export -> import -> export is identity for links"
        );
    }

    /// A filtered export carries a link only when BOTH its ends are nodes the
    /// document itself carries — the same trim `depends_on` has had since D12,
    /// for the same reason: an edge naming a node this document does not hold
    /// is a dangling pointer the import would refuse outright.
    #[test]
    fn filtered_export_keeps_only_links_with_both_ends_and_reports_dropped_links() {
        let e = Engine::open_in_memory().expect("open");
        e.project_create(&json!({ "name": "kept" })).expect("kept");
        e.project_create(&json!({ "name": "other" }))
            .expect("other");
        let inside = e
            .task_add(&json!({ "title": "inside", "project": "kept" }))
            .expect("add");
        let also = e
            .task_add(&json!({ "title": "also inside", "project": "kept" }))
            .expect("add");
        let outside = e
            .task_add(&json!({ "title": "outside", "project": "other" }))
            .expect("add");
        let within = e
            .link_add(&json!({
                "from": inside["short_id"].clone(),
                "to": also["short_id"].clone(),
                "relation": "references",
            }))
            .expect("both ends inside");
        e.link_add(&json!({
            "from": inside["short_id"].clone(),
            "to": outside["short_id"].clone(),
            "relation": "references",
        }))
        .expect("one end outside");

        let document = e
            .store_export(&json!({ "filter": "project:kept" }))
            .expect("export");
        let links = document["links"].as_array().expect("links array");
        assert_eq!(links.len(), 1, "only the edge inside the slice: {document}");
        assert_eq!(links[0]["id"], within["id"], "{document}");
        assert_eq!(
            document["dropped_links"],
            json!(1),
            "losing an edge silently is what this counter exists to prevent: {document}"
        );

        // The count reports the FILTER, not the store: unfiltered, both rows
        // travel and nothing is dropped.
        let whole = e.store_export(&json!({})).expect("export");
        assert_eq!(whole["links"].as_array().expect("links").len(), 2);
        assert_eq!(whole["dropped_links"], json!(0), "{whole}");
    }

    /// The import's own half of the same rule: a link naming an end that is
    /// neither in the payload nor already in the store is refused by name,
    /// exactly as a dangling `depends_on` is — and the whole import writes
    /// nothing, because it is one transaction.
    #[test]
    fn store_import_refuses_a_link_whose_end_is_absent() {
        let e = Engine::open_in_memory().expect("open");
        let t = e.task_add(&json!({ "title": "here" })).expect("add");
        let mut document = e.store_export(&json!({})).expect("export");
        const GONE: &str = "0193aaaa-0000-7000-8000-0000000000ee";
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000dd";
        document["links"] = json!([{
            "id": LINK,
            "from": format!("task:{}", t["id"].as_str().expect("id")),
            "to": format!("task:{GONE}"),
            "relation": "references",
            "metadata": null,
            "created_at": "2026-09-16T09:00:00Z",
        }]);

        let b = Engine::open_in_memory().expect("open");
        let err = b
            .store_import(&document)
            .expect_err("an end nobody holds is a dangling pointer");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [LINK, GONE, "task"] {
            assert!(
                err.message.contains(named),
                "the refusal must name the link and the missing end ({named}): {}",
                err.message
            );
        }
        assert_eq!(
            exported_task_count(&b),
            0,
            "a refused import writes nothing at all"
        );
    }

    /// `annotation.remove` keeps the row and sets `removed` (D113). A payload
    /// link naming that id is the same dangling end as one naming nothing at
    /// all (task #799): the destination holds a corpse, not a node, and a
    /// `node_exists` that disagreed would let the edge in only for D181's own
    /// export to drop it on the very next round trip.
    ///
    /// The owning task is deliberately NOT in the payload's `tasks` array:
    /// `import_annotations` replaces a task's annotations wholesale on every
    /// import that touches it, which would wipe the tombstone as a side
    /// effect and test the wrong thing — the dangling-end refusal this test
    /// is after, not "the row is gone entirely" the GONE test above already
    /// covers.
    #[test]
    fn store_import_refuses_a_link_to_an_annotation_the_destination_holds_as_a_tombstone() {
        let e = Engine::open_in_memory().expect("open");
        let owner = e
            .task_add(&json!({ "title": "owns the annotation" }))
            .expect("add");
        let note = e
            .annotation_add(&json!({ "ref": owner["short_id"].clone(), "body": "a note" }))
            .expect("annotate");
        let note = note["annotation"]["id"]
            .as_str()
            .expect("annotation id")
            .to_string();
        e.annotation_remove(&json!({ "ref": owner["short_id"].clone(), "annotation_id": note }))
            .expect("remove");

        const LINKER: &str = "0193aaaa-0000-7000-8000-0000000000aa";
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000ab";
        let document = json!({ "tasks": [{
            "id": LINKER,
            "short_id": 99,
            "title": "from another store",
            "created": "2026-09-16T09:00:00Z",
            "modified": "2026-09-16T09:00:00Z",
            "_rev": 1,
        }], "links": [{
            "id": LINK,
            "from": format!("task:{LINKER}"),
            "to": format!("annotation:{note}"),
            "relation": "references",
            "metadata": null,
            "created_at": "2026-09-16T09:00:00Z",
        }] });

        let before = exported_task_count(&e);
        let err = e
            .store_import(&document)
            .expect_err("a tombstoned annotation is not a node a link can name");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [LINK, note.as_str(), "annotation"] {
            assert!(
                err.message.contains(named),
                "the refusal must name the link and the tombstoned end ({named}): {}",
                err.message
            );
        }
        assert_eq!(
            exported_task_count(&e),
            before,
            "a refused import writes nothing at all"
        );
        assert_eq!(
            e.link_list(&json!({})).expect("link.list")["links"]
                .as_array()
                .expect("links array")
                .len(),
            0,
            "no link row for a refused import"
        );
    }

    /// Both ends are resolved through the remap table the task, doc and project
    /// passes build, never through the payload's own id: `upsert_project` keeps
    /// the DESTINATION's row when a project of that name is already here, so a
    /// `project:<payload id>` end has to land on the id this store holds.
    #[test]
    fn store_import_resolves_link_ends_through_the_remap_table() {
        let a = Engine::open_in_memory().expect("open");
        let theirs = a
            .project_create(&json!({ "name": "shared" }))
            .expect("project")["id"]
            .as_str()
            .expect("id")
            .to_string();
        let t = a
            .task_add(&json!({ "title": "cites the project", "project": "shared" }))
            .expect("add");
        a.link_add(&json!({
            "from": t["short_id"].clone(),
            "to": format!("project:{theirs}"),
            "relation": "references",
        }))
        .expect("task -> project");
        let document = a.store_export(&json!({})).expect("export");

        let b = Engine::open_in_memory().expect("open");
        let ours = b
            .project_create(&json!({ "name": "shared" }))
            .expect("the same name, this store's own row")["id"]
            .as_str()
            .expect("id")
            .to_string();
        assert_ne!(theirs, ours, "precondition: two stores mint two ids");

        let r = b.store_import(&document).expect("import");
        assert_eq!(r["links_imported"], json!(1), "{r}");
        let links = b.link_list(&json!({})).expect("link.list");
        assert_eq!(
            links["links"][0]["to"],
            json!(format!("project:{ours}")),
            "the end must follow the remap onto the row this store kept: {links}"
        );
    }
    /// `link.add` refuses an edge from a node to itself, and import is not a
    /// back door around it: without this guard a payload could mint through
    /// `store.import` the very row the API declines to write, and re-export it
    /// to every downstream store.
    #[test]
    fn store_import_refuses_a_self_link_and_writes_nothing() {
        let a = Engine::open_in_memory().expect("open");
        a.task_add(&json!({ "title": "here" })).expect("add");
        let mut document = a.store_export(&json!({})).expect("export");
        let id = document["tasks"][0]["id"].as_str().expect("id").to_string();
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000aa";
        document["links"] = json!([{
            "id": LINK,
            "from": format!("task:{id}"),
            "to": format!("task:{id}"),
            "relation": "references",
            "metadata": null,
            "created_at": "2026-09-16T09:00:00Z",
        }]);

        let b = Engine::open_in_memory().expect("open");
        let err = b
            .store_import(&document)
            .expect_err("a node cannot link to itself");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        assert!(
            err.message.contains(LINK) && err.message.contains("itself"),
            "the refusal must name the link and the rule: {}",
            err.message
        );
        assert_eq!(
            exported_task_count(&b),
            0,
            "a refused import writes nothing at all"
        );
    }

    /// #180's rule for `tasks`, applied to `links`: one id addresses exactly
    /// one link, so a document stating two under the same id is refused rather
    /// than applied twice by the upsert — which would keep only the LAST while
    /// `links_imported` counted both.
    #[test]
    fn store_import_refuses_a_link_id_repeated_in_one_document() {
        let a = Engine::open_in_memory().expect("open");
        let one = a.task_add(&json!({ "title": "one" })).expect("add");
        let two = a.task_add(&json!({ "title": "two" })).expect("add");
        let mut document = a.store_export(&json!({})).expect("export");
        let one = format!("task:{}", one["id"].as_str().expect("id"));
        let two = format!("task:{}", two["id"].as_str().expect("id"));
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000bb";
        document["links"] = json!([
            { "id": LINK, "from": one, "to": two, "relation": "references" },
            { "id": LINK, "from": two, "to": one, "relation": "references" },
        ]);

        let b = Engine::open_in_memory().expect("open");
        let err = b
            .store_import(&document)
            .expect_err("one id addresses exactly one link");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(
            err.message.contains(LINK) && err.message.contains("same payload"),
            "the refusal must name the link and say it is the same payload: {}",
            err.message
        );
        assert_eq!(
            exported_task_count(&b),
            0,
            "a refused import writes nothing at all"
        );
    }

    /// `created_at` passes the same date gate `created`/`modified` do on a task
    /// and a doc: a stamp no reader can parse used to be written to the column
    /// verbatim, so every reader downstream read the column back as garbage.
    #[test]
    fn store_import_refuses_a_link_with_an_unparseable_created_at() {
        let a = Engine::open_in_memory().expect("open");
        let one = a.task_add(&json!({ "title": "one" })).expect("add");
        let two = a.task_add(&json!({ "title": "two" })).expect("add");
        let mut document = a.store_export(&json!({})).expect("export");
        const LINK: &str = "0193aaaa-0000-7000-8000-0000000000cc";
        document["links"] = json!([{
            "id": LINK,
            "from": format!("task:{}", one["id"].as_str().expect("id")),
            "to": format!("task:{}", two["id"].as_str().expect("id")),
            "relation": "references",
            "created_at": "whenever",
        }]);

        let b = Engine::open_in_memory().expect("open");
        let err = b
            .store_import(&document)
            .expect_err("a date no reader can parse");
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
        for named in [LINK, "created_at"] {
            assert!(
                err.message.contains(named),
                "the refusal must name the link and the field ({named}): {}",
                err.message
            );
        }
    }

    /// The twin branch keeps the STORE's row when the payload states an edge
    /// this store already holds under another id — so the payload's link
    /// EVENTS, which name the payload's id, used to be filed under a link row
    /// that does not exist here, leaving `event.list` on the kept row silent
    /// about everything the import brought.
    #[test]
    fn imported_link_events_follow_the_row_a_twin_import_kept() {
        let a = Engine::open_in_memory().expect("open");
        let one = a.task_add(&json!({ "title": "one" })).expect("add");
        let two = a.task_add(&json!({ "title": "two" })).expect("add");

        // The destination first, so both stores hold the SAME two task ids and
        // the edge below is the same edge stated twice.
        let b = Engine::open_in_memory().expect("open");
        b.store_import(&a.store_export(&json!({})).expect("export"))
            .expect("tasks only");
        let ours = b
            .link_add(&json!({
                "from": one["short_id"].clone(),
                "to": two["short_id"].clone(),
                "relation": "references",
            }))
            .expect("this store's own row")["id"]
            .as_str()
            .expect("id")
            .to_string();
        let theirs = a
            .link_add(&json!({
                "from": one["short_id"].clone(),
                "to": two["short_id"].clone(),
                "relation": "references",
            }))
            .expect("the same edge, the other store's id")["id"]
            .as_str()
            .expect("id")
            .to_string();
        assert_ne!(theirs, ours, "precondition: two stores mint two ids");

        let r = b
            .store_import(&a.store_export(&json!({})).expect("export"))
            .expect("import");
        assert_eq!(
            r["links_imported"],
            json!(1),
            "the same edge, not a second one: {r}"
        );

        let events = b
            .event_list(&json!({ "entity": "link" }))
            .expect("event.list");
        let events = events["events"].as_array().expect("events array");
        assert!(
            !events
                .iter()
                .any(|e| e["entity_id"].as_str() == Some(theirs.as_str())),
            "no event may name a link row this store does not hold: {events:?}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e["entity_id"].as_str() == Some(ours.as_str()))
                .count(),
            2,
            "this store's own `link.add` plus the payload's, both on the kept row: {events:?}"
        );
    }

    /// `annotation.remove` keeps the row and sets `removed` (D113), and an
    /// export carries only the LIVE annotations — so an unfiltered export used
    /// to ship a link to a tombstone it did not carry, and the import refused
    /// that dangling end and rolled the whole restore back. The carried-endpoint
    /// filter applies to every export now, counted like any other trim.
    #[test]
    fn an_unfiltered_export_drops_a_link_to_a_removed_annotation() {
        let e = Engine::open_in_memory().expect("open");
        let t = e.task_add(&json!({ "title": "the task" })).expect("add");
        let note = e
            .annotation_add(&json!({ "ref": t["short_id"].clone(), "body": "a note" }))
            .expect("annotate");
        let note = note["annotation"]["id"]
            .as_str()
            .expect("annotation id")
            .to_string();
        e.link_add(&json!({
            "from": t["short_id"].clone(),
            "to": format!("annotation:{note}"),
            "relation": "references",
        }))
        .expect("task -> annotation");
        e.annotation_remove(&json!({ "ref": t["short_id"].clone(), "annotation_id": note }))
            .expect("remove");

        let document = e.store_export(&json!({})).expect("export");
        assert_eq!(
            document["links"].as_array().expect("links array").len(),
            0,
            "a link to a tombstone the document does not carry must not travel: {document}"
        );
        assert_eq!(
            document["dropped_links"],
            json!(1),
            "losing an edge silently is what this counter exists to prevent: {document}"
        );

        let b = Engine::open_in_memory().expect("open");
        let r = b
            .store_import(&document)
            .expect("the document must restore, not refuse a dangling end");
        assert_eq!(r["links_imported"], json!(0), "{r}");
    }

    // ---- #880: removals travel through `import --merge` (D197) -------------

    /// One of every removable row, on two machines that share its history: A
    /// wrote them, B was seeded from A's export.
    struct Removables {
        a: Engine,
        b: Engine,
        id: String,
        sid: i64,
        blocker: String,
        note: String,
        check: String,
        link: String,
        doc: String,
    }

    const SECRET: &str = "the password is hunter2";

    fn removables_on_two_machines() -> Removables {
        let a = Engine::open_in_memory().expect("open a");
        let blocker = a.task_add(&json!({ "title": "blocker" })).expect("blocker");
        let added = a
            .task_add(&json!({ "title": "shared work", "tags": ["x"] }))
            .expect("add");
        let id = added["id"].as_str().expect("id").to_string();
        let sid = added["short_id"].as_i64().expect("short_id");
        let note = a
            .annotation_add(&json!({ "ref": sid, "body": SECRET }))
            .expect("note")["annotation"]["id"]
            .as_str()
            .expect("note id")
            .to_string();
        let check = a
            .check_add(&json!({ "ref": sid, "body": "a criterion" }))
            .expect("check")["check"]["id"]
            .as_str()
            .expect("check id")
            .to_string();
        a.dependency_add(&json!({ "ref": sid, "depends_on": blocker["short_id"].clone() }))
            .expect("dependency");
        let link = a
            .link_add(&json!({
                "from": sid,
                "to": blocker["short_id"].clone(),
                "relation": "references",
            }))
            .expect("link")["id"]
            .as_str()
            .expect("link id")
            .to_string();
        let doc = a
            .memory_add(&json!({
                "title": "the ruling",
                "body": "why it is so",
                "source": "docs/ruling.md",
            }))
            .expect("doc")["id"]
            .as_str()
            .expect("doc id")
            .to_string();
        let b = Engine::open_in_memory().expect("open b");
        b.store_import(&a.store_export(&json!({})).expect("export the seed"))
            .expect("seed b");
        tick(&[&a, &b]);
        Removables {
            a,
            b,
            id,
            sid,
            blocker: blocker["id"].as_str().expect("blocker id").to_string(),
            note,
            check,
            link,
            doc,
        }
    }

    /// Whether `e` still holds the row of kind `kind` the fixture wrote.
    fn holds(e: &Engine, r: &Removables, kind: &str) -> bool {
        let row = exported_row(e, &r.id);
        let has = |field: &str, key: Option<&str>, want: &str| {
            row[field]
                .as_array()
                .expect(field)
                .iter()
                .any(|v| match key {
                    Some(k) => v[k] == json!(want),
                    None => *v == json!(want),
                })
        };
        match kind {
            "tag" => has("tags", None, "x"),
            "check" => has("checks", Some("id"), &r.check),
            "annotation" => has("annotations", Some("id"), &r.note),
            "dependency" => has("depends_on", None, &r.blocker),
            "link" => e.link_list(&json!({})).expect("link.list")["links"]
                .as_array()
                .expect("links")
                .iter()
                .any(|l| l["id"] == json!(r.link)),
            "doc" => e.store_export(&json!({})).expect("export")["docs"]
                .as_array()
                .expect("docs")
                .iter()
                .any(|d| d["id"] == json!(r.doc)),
            other => panic!("unknown kind {other}"),
        }
    }

    /// A's removal of the row of `kind`, through the ordinary API.
    fn remove_on_a(r: &Removables, kind: &str) {
        let a = &r.a;
        match kind {
            "tag" => a
                .tag_remove(&json!({ "ref": r.sid, "tags": ["x"] }))
                .map(drop),
            "check" => a
                .check_remove(&json!({ "ref": r.sid, "check_id": r.check }))
                .map(drop),
            "annotation" => a
                .annotation_remove(&json!({ "ref": r.sid, "annotation_id": r.note }))
                .map(drop),
            "dependency" => a
                .dependency_remove(&json!({ "ref": r.sid, "depends_on": r.blocker }))
                .map(drop),
            "link" => a.link_remove(&json!({ "id": r.link })).map(drop),
            "doc" => a.memory_remove(&json!({ "id": r.doc })).map(drop),
            other => panic!("unknown kind {other}"),
        }
        .unwrap_or_else(|e| panic!("remove the {kind} on a: {}", e.message));
    }

    /// Everything a merge could move, minus `urgency`, which is scored
    /// against the clock at export time.
    fn merge_state(e: &Engine) -> Value {
        let mut doc = e.store_export(&json!({})).expect("export");
        for t in doc["tasks"].as_array_mut().expect("tasks") {
            t.as_object_mut().expect("task").remove("urgency");
        }
        doc
    }

    /// #880's contract for one kind: A removes the row; merging B's older
    /// copy into A does not bring it back, merging A's into B removes it
    /// there too, and a second merge of the same document changes nothing.
    fn removal_travels_both_ways(kind: &str) {
        let r = removables_on_two_machines();
        assert!(
            holds(&r.a, &r, kind) && holds(&r.b, &r, kind),
            "{kind}: seeded"
        );
        remove_on_a(&r, kind);
        assert!(!holds(&r.a, &r, kind), "{kind}: removed on a");

        merge_into(&r.a, &r.b);
        assert!(
            !holds(&r.a, &r, kind),
            "{kind}: merging B's older copy must not bring A's removed row back"
        );

        merge_into(&r.b, &r.a);
        assert!(
            !holds(&r.b, &r, kind),
            "{kind}: A's removal must travel to B through the merge"
        );

        let before = merge_state(&r.b);
        merge_into(&r.b, &r.a);
        assert_eq!(
            merge_state(&r.b),
            before,
            "{kind}: merging the same document twice changes nothing the second time"
        );
        let before = merge_state(&r.a);
        merge_into(&r.a, &r.b);
        assert_eq!(
            merge_state(&r.a),
            before,
            "{kind}: and neither does merging back the store that already agrees"
        );
    }

    #[test]
    fn a_removed_tag_travels_through_a_merge() {
        removal_travels_both_ways("tag");
    }

    #[test]
    fn a_removed_check_travels_through_a_merge() {
        removal_travels_both_ways("check");
    }

    #[test]
    fn a_removed_annotation_travels_through_a_merge() {
        removal_travels_both_ways("annotation");
    }

    #[test]
    fn a_removed_dependency_travels_through_a_merge() {
        removal_travels_both_ways("dependency");
    }

    #[test]
    fn a_removed_link_travels_through_a_merge() {
        removal_travels_both_ways("link");
    }

    #[test]
    fn a_removed_memory_doc_travels_through_a_merge() {
        removal_travels_both_ways("doc");
    }

    /// The secret D113 scrubbed on A is not in B's file after B merges A's
    /// export — not in the row, not in any event — and B's older copy does
    /// not write it back into A either.
    #[test]
    fn a_merged_annotation_removal_scrubs_the_body_from_the_file() {
        let r = removables_on_two_machines();
        remove_on_a(&r, "annotation");
        let scrubbed = |e: &Engine, side: &str| {
            let (body, removed): (String, Option<String>) = e
                .conn()
                .query_row(
                    "SELECT body, removed FROM annotations WHERE id = ?1",
                    params![r.note],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("the tombstone stays");
            assert_eq!(body, "", "{side}: the annotations.body column is scrubbed");
            assert!(removed.is_some(), "{side}: and the row is a tombstone");
            let leaks: i64 = e
                .conn()
                .query_row(
                    "SELECT COUNT(*) FROM events WHERE payload LIKE '%' || ?1 || '%'",
                    params!["hunter2"],
                    |row| row.get(0),
                )
                .expect("count");
            assert_eq!(leaks, 0, "{side}: no event still carries the secret");
        };
        merge_into(&r.a, &r.b);
        scrubbed(&r.a, "a after merging b");
        merge_into(&r.b, &r.a);
        scrubbed(&r.b, "b after merging a");
    }

    /// A removal older than a re-add of the same row loses, in both
    /// directions: A drops the tag, then B drops it and adds it back.
    #[test]
    fn a_removal_older_than_a_re_add_loses() {
        let r = removables_on_two_machines();
        remove_on_a(&r, "tag");
        tick(&[&r.a, &r.b]);
        r.b.tag_remove(&json!({ "ref": r.sid, "tags": ["x"] }))
            .expect("remove on b");
        r.b.tag_add(&json!({ "ref": r.sid, "tags": ["x"] }))
            .expect("re-add on b");

        merge_into(&r.a, &r.b);
        assert!(holds(&r.a, &r, "tag"), "B's later re-add wins on A");
        merge_into(&r.b, &r.a);
        assert!(
            holds(&r.b, &r, "tag"),
            "and A's older removal does not undo it on B"
        );
    }

    /// The same for a link, whose re-add mints a new id for the same edge.
    #[test]
    fn a_link_removal_older_than_the_same_edge_re_added_loses() {
        let r = removables_on_two_machines();
        remove_on_a(&r, "link");
        tick(&[&r.a, &r.b]);
        r.b.link_remove(&json!({ "id": r.link }))
            .expect("remove on b");
        r.b.link_add(&json!({
            "from": r.sid,
            "to": format!("task:{}", r.blocker),
            "relation": "references",
        }))
        .expect("re-add on b");

        let edges = |e: &Engine| {
            e.link_list(&json!({})).expect("link.list")["links"]
                .as_array()
                .expect("links")
                .len()
        };
        merge_into(&r.a, &r.b);
        assert_eq!(edges(&r.a), 1, "B's later re-add wins on A");
        merge_into(&r.b, &r.a);
        assert_eq!(
            edges(&r.b),
            1,
            "and A's older removal does not undo it on B"
        );
    }

    /// D185's restore contract is unchanged: without `merge` a document's
    /// removal events are history, not instructions.
    #[test]
    fn a_plain_import_does_not_apply_removal_events() {
        let r = removables_on_two_machines();
        remove_on_a(&r, "link");
        remove_on_a(&r, "doc");
        r.b.store_import(&r.a.store_export(&json!({})).expect("export a"))
            .expect("plain import");
        assert!(
            holds(&r.b, &r, "link"),
            "a restore keeps what it does not carry"
        );
        assert!(
            holds(&r.b, &r, "doc"),
            "a restore keeps what it does not carry"
        );
    }

    /// (a): the two removals that used to record `{}` name the row they took,
    /// in the terms another store can find it by, and the export carries them
    /// although the rows themselves are gone.
    #[test]
    fn link_and_doc_removal_events_name_their_row_and_travel_in_the_export() {
        let r = removables_on_two_machines();
        remove_on_a(&r, "link");
        remove_on_a(&r, "doc");
        let document = r.a.store_export(&json!({})).expect("export");
        let event = |op: &str| {
            document["events"]
                .as_array()
                .expect("events")
                .iter()
                .find(|e| e["op"] == json!(op))
                .cloned()
                .unwrap_or_else(|| panic!("the export carries the {op} event: {document}"))
        };
        let link = event("link.remove");
        assert_eq!(link["entity_id"], json!(r.link));
        assert_eq!(link["payload"]["id"], json!(r.link));
        assert_eq!(link["payload"]["from"], json!(format!("task:{}", r.id)));
        assert_eq!(link["payload"]["to"], json!(format!("task:{}", r.blocker)));
        assert_eq!(link["payload"]["relation"], json!("references"));
        let doc = event("memory.remove");
        assert_eq!(doc["entity_id"], json!(r.doc));
        assert_eq!(doc["payload"]["id"], json!(r.doc));
        assert_eq!(doc["payload"]["source"], json!("docs/ruling.md"));
    }

    /// A scratch directory of this test's own for the by-file forms (D201).
    fn file_dir(label: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tasqx-transfer-files-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn one_task_store() -> Engine {
        let e = Engine::open_in_memory().unwrap();
        crate::dispatch(&e, "project.create", &json!({"name": "home"})).unwrap();
        crate::dispatch(&e, "task.add", &json!({"title": "By file"})).unwrap();
        e
    }

    /// D201: `out_path` writes the whole document to a file and answers with
    /// a summary, so a store bigger than the daemon's 1 MiB frame can leave
    /// it. The file holds what the inline form returns.
    #[test]
    fn store_export_out_path_writes_the_document_and_answers_small() {
        let e = one_task_store();
        let dir = file_dir("export");
        let out = dir.join("doc.json");
        let r = e
            .store_export(&json!({"out_path": out.to_str().unwrap()}))
            .unwrap();
        assert_eq!(r["out_path"], json!(out.to_str().unwrap()), "{r}");
        assert_eq!(r["tasks"], json!(1), "{r}");
        assert!(r.get("events").is_none(), "no document inline: {r}");
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(r["bytes"], json!(bytes.len()), "{r}");
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let inline = e.store_export(&json!({})).unwrap();
        assert_eq!(doc["tasks"][0]["id"], inline["tasks"][0]["id"]);
        assert_eq!(doc["events"], inline["events"]);
    }

    #[test]
    fn store_export_out_path_must_be_absolute_and_new() {
        let e = one_task_store();
        let err = e
            .store_export(&json!({"out_path": "relative.json"}))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert!(err.message.contains("absolute"), "{}", err.message);
        let dir = file_dir("export-exists");
        let out = dir.join("taken.json");
        std::fs::write(&out, b"mine").unwrap();
        let err = e
            .store_export(&json!({"out_path": out.to_str().unwrap()}))
            .unwrap_err();
        assert!(err.message.contains("already exists"), "{}", err.message);
        assert_eq!(std::fs::read(&out).unwrap(), b"mine", "never overwritten");
    }

    /// D201: `path` reads the document from a file; `merge` and `dry_run`
    /// still come from the params, never from the document.
    #[test]
    fn store_import_path_reads_the_document_from_a_file() {
        let from = one_task_store();
        let dir = file_dir("import");
        let doc = dir.join("doc.json");
        let mut exported = from.store_export(&json!({})).unwrap();
        exported["dry_run"] = json!(true);
        std::fs::write(&doc, serde_json::to_vec(&exported).unwrap()).unwrap();

        let into = Engine::open_in_memory().unwrap();
        let r = into
            .store_import(&json!({"path": doc.to_str().unwrap(), "merge": true}))
            .unwrap();
        assert_eq!(r["imported"], json!(1), "{r}");
        assert_eq!(
            r["dry_run"],
            json!(false),
            "the document's own dry_run is ignored"
        );
        assert_eq!(exported_task_count(&into), 1);
    }

    #[test]
    fn store_import_path_is_absolute_and_alone() {
        let e = Engine::open_in_memory().unwrap();
        let err = e.store_import(&json!({"path": "doc.json"})).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert!(err.message.contains("absolute"), "{}", err.message);
        let dir = file_dir("import-both");
        let doc = dir.join("doc.json");
        std::fs::write(&doc, b"{\"tasks\": []}").unwrap();
        let err = e
            .store_import(&json!({"path": doc.to_str().unwrap(), "tasks": []}))
            .unwrap_err();
        assert!(err.message.contains("not both"), "{}", err.message);
        let err = e
            .store_import(&json!({"path": dir.join("missing.json").to_str().unwrap()}))
            .unwrap_err();
        assert!(err.message.contains("cannot read"), "{}", err.message);
    }
}
