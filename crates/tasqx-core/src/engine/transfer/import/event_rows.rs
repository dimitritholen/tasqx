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

    pub(super) fn replay_link_events(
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
pub(super) fn remap_memory_ends(
    payload: &str,
    remap: &HashMap<(NodeType, String), String>,
) -> String {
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
