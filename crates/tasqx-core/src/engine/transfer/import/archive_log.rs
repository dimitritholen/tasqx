//! Whether a project is archived, by the logs of both sides of a merge (D372).

use super::event_logs::{payload_entity_events, union_log};
use super::*;

/// What the events of both logs say of each project, by its name: the ids of
/// one project differ between stores (D37), and every project event names it.
#[derive(Default)]
pub(super) struct ArchiveLog(HashMap<String, bool>);

impl ArchiveLog {
    pub(super) fn of_both(tx: &rusqlite::Transaction, p: &Value) -> Result<ArchiveLog, ApiError> {
        let mut log = union_log(
            Engine::stored_entity_events(tx, Entity::Project)?,
            payload_entity_events(p, Entity::Project),
        );
        log.sort_by(|(_, a), (_, b)| field_merge::order(a).cmp(&field_merge::order(b)));
        let mut archived = HashMap::new();
        let mut decided = HashSet::new();
        for (_, event) in &log {
            let Some(name) = event.payload["name"].as_str() else {
                continue;
            };
            let is_archived = match event.op.as_str() {
                "archive" => true,
                // Each is refused on an archived project, or makes a new one.
                "unarchive" | "create" | "use" => false,
                _ => continue,
            };
            archived.insert(name.to_string(), is_archived);
            if matches!(event.op.as_str(), "archive" | "unarchive") {
                decided.insert(name.to_string());
            }
        }
        // A log that never archived it cannot say why a row is archived.
        archived.retain(|name, _| decided.contains(name));
        Ok(ArchiveLog(archived))
    }

    /// Whether `name` is archived. `None`: no log says so.
    pub(super) fn says(&self, name: &str) -> Option<bool> {
        self.0.get(name).copied()
    }
}

/// D22: an archived project is no default. Whether `name` was it.
pub(super) fn clear_default(tx: &rusqlite::Transaction, name: &str) -> Result<bool, ApiError> {
    let default = get_config(tx, DEFAULT_PROJECT_KEY)?;
    Ok(default.as_deref() == Some(name) && clear_config(tx, DEFAULT_PROJECT_KEY)?)
}
