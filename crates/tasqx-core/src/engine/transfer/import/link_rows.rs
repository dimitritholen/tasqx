//! The graph's links (D181), after every row one can point at.

use super::event_logs::union_log;
use super::event_rows::remap_memory_ends;
use super::removals::end_is_gone;
use super::*;
use crate::engine::graph::{node_exists, node_id};

impl ImportState {
    pub(super) fn import_links(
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
                let edge = json!({
                    "from": node_id(&from),
                    "to": node_id(&to),
                    "relation": relation,
                });
                write_link(tx, &lid, [&from, &to], (metadata, created), &edge)?;
                self.links_imported += 1;
            }
        }
        Ok(link_remap)
    }
}

/// Write the row of link `id` between `ends`, and log it when that changed
/// anything (D366): `edge` is what it says.
///
/// ON CONFLICT DO UPDATE, never INSERT OR REPLACE: the rule the annotations
/// upsert states in full. Nothing writes `created_by` here, so re-importing a
/// row leaves whatever the store holds and a new one takes the column's `'user'`
/// default, the value `link.add` is the only writer of.
fn write_link(
    tx: &rusqlite::Transaction,
    id: &str,
    [from, to]: [&(NodeType, String); 2],
    (metadata, created): (Option<String>, String),
    edge: &Value,
) -> Result<(), ApiError> {
    let changed = tx.execute(
        "INSERT INTO links \
         (id, from_type, from_id, to_type, to_id, relation, metadata, created) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8) \
         ON CONFLICT(id) DO UPDATE SET \
         from_type=excluded.from_type, from_id=excluded.from_id, \
         to_type=excluded.to_type, to_id=excluded.to_id, \
         relation=excluded.relation, metadata=excluded.metadata, \
         created=excluded.created \
         WHERE (from_type, from_id, to_type, to_id, relation, metadata, created) IS NOT \
         (excluded.from_type, excluded.from_id, excluded.to_type, excluded.to_id, \
         excluded.relation, excluded.metadata, excluded.created)",
        params![
            id,
            from.0.as_str(),
            from.1,
            to.0.as_str(),
            to.1,
            edge["relation"].as_str(),
            metadata,
            created
        ],
    )?;
    if changed > 0 {
        insert_event(tx, Entity::Link, id, "import", edge)?;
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
