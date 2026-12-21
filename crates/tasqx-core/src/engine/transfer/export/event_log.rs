//! The part of the event log an export carries.

use super::*;

impl Engine {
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
    pub(super) fn export_events(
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
}
