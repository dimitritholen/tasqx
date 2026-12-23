//! Writing a document's events: at once, or for a link once its row is known.

use super::*;

impl ImportState {
    pub(super) fn import_events(
        &mut self,
        tx: &rusqlite::Transaction,
        p: &Value,
    ) -> Result<(), ApiError> {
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
                let entity_id = self.landed(entity, entity_id);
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
                if n == 0 && entity == Entity::Project {
                    rehome_project_event(tx, &eid, &entity_id)?;
                }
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

    /// The row that an event of `id` belongs to here. D183: a doc event naming
    /// an id this import merged away lands under the doc that kept the source,
    /// the way a link event passes through `link_remap` below, and a project
    /// event under the project that kept the name (D366): under an id that no
    /// project here has, the next export would leave it out. Nothing is staged
    /// for it: both passes run ABOVE this one, so the table already knows where
    /// every row in this document landed.
    fn landed(&self, entity: Entity, id: String) -> String {
        let kind = match entity {
            Entity::Doc => NodeType::Memory,
            Entity::Project => NodeType::Project,
            _ => return id,
        };
        match self.remap.get(&(kind, id.clone())) {
            Some(here) => here.clone(),
            None => id,
        }
    }

    pub(super) fn replay_link_events(
        &mut self,
        tx: &rusqlite::Transaction,
        link_remap: &HashMap<String, String>,
    ) -> Result<(), ApiError> {
        for (eid, entity_id, op, payload, ts, actor) in std::mem::take(&mut self.link_events) {
            let entity_id = link_remap.get(&entity_id).unwrap_or(&entity_id);
            // #800(c): `entity_id` above is the LINK's own remap; the event's
            // `payload` names its ends as free-standing `from`/`to` strings
            // that remap never touches. A doc or a project that this merge
            // joined still has its dropped id there unless it is rewritten too.
            let mut ends = serde_json::from_str(&payload).unwrap_or(Value::Null);
            let payload = match remap_ends(&mut ends, &self.remap) {
                true => ends.to_string(),
                false => payload,
            };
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
}

/// D366: an event that this store has from before [`ImportState::landed`] knew
/// projects names one that is not here. It moves to `project`, where it belongs.
fn rehome_project_event(
    tx: &rusqlite::Transaction,
    event: &str,
    project: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE events SET entity_id = ?2 WHERE id = ?1 AND entity = 'project' \
         AND entity_id <> ?2 AND entity_id NOT IN (SELECT id FROM projects)",
        params![event, project],
    )?;
    Ok(())
}

/// #800(c), D366: rewrite the ends that a link event's `payload` names, so that
/// a doc or a project which the passes above joined with a row of this store
/// names that row, and not the id it had where it came from. Whether it changed.
///
/// `entity_id` above is `store_import`'s pass 2c re-pointing the EVENT ROW
/// itself through `link_remap`, a different table, for a different reason
/// (the twin-link branch). This is one field over: `from`/`to` are
/// free-standing `<type>:<uuid>` strings INSIDE the payload's own JSON,
/// which no remap touches on its way to the `events` table. Only an end that
/// `remap` moves is rewritten; any other shape (no object, no `from`/`to`, a
/// task end) stays as it is.
pub(super) fn remap_ends(payload: &mut Value, remap: &HashMap<(NodeType, String), String>) -> bool {
    let mut changed = false;
    for key in ["from", "to"] {
        let end = payload.get(key).and_then(Value::as_str);
        let end = end.and_then(|end| end.split_once(':'));
        let Some((kind, id)) = end.and_then(|(kind, id)| Some((NodeType::parse(kind)?, id))) else {
            continue;
        };
        let here = remap.get(&(kind, id.to_string()));
        if let Some(here) = here.filter(|here| *here != id) {
            payload[key] = json!(format!("{}:{here}", kind.as_str()));
            changed = true;
        }
    }
    changed
}
