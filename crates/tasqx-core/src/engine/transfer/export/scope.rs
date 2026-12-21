//! What a filtered export may carry (D171, D181, D197).

use super::*;

/// `include_unscoped` (D171), refused on an unfiltered export, where there is
/// no scope for it to widen from.
pub(super) fn include_unscoped_param(p: &Value, filter: &Filter) -> Result<bool, ApiError> {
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
pub(super) fn needed_projects<'a>(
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
pub(super) fn carried_nodes<'a>(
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
pub(super) struct RemovalScope<'a> {
    pub(super) live_docs: HashSet<String>,
    pub(super) live_links: HashSet<String>,
    pub(super) live_notes: HashSet<String>,
    pub(super) needed_projects: Option<&'a HashSet<&'a str>>,
    pub(super) include_unscoped: bool,
    pub(super) carried: &'a HashSet<(NodeType, &'a str)>,
}

impl RemovalScope<'_> {
    pub(super) fn travels(&self, entity: Entity, entity_id: &str, payload: &Value) -> bool {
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
pub(super) fn doc_in_scope(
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
