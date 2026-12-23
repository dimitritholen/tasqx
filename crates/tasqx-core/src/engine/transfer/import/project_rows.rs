//! Projects: the rows a document declares, the one a task only names, and the
//! default.

use super::*;

/// One `projects` entry of a document, read and validated.
struct ImportedProject {
    name: String,
    description: Option<String>,
    archived: bool,
    created: String,
    payload_id: Option<String>,
}

fn parse_project(pv: &Value) -> Result<ImportedProject, ApiError> {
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
    let of = format!("project {name}, ");
    import_keys(&of, "project", pv, IMPORT_PROJECT_KEYS)?;
    let text = |key| import_field("project", &name, key, opt_str_nonempty(pv, key));
    let archived = import_field("project", &name, "archived", opt_bool(pv, "archived"))?;
    Ok(ImportedProject {
        description: text("description")?,
        archived: archived.unwrap_or(false),
        created: text("created")?.unwrap_or_else(now),
        payload_id: text("id")?,
        name,
    })
}

impl ImportState {
    pub(super) fn import_projects(
        &mut self,
        tx: &rusqlite::Transaction,
        declared: Option<&[Value]>,
    ) -> Result<(), ApiError> {
        for pv in declared.unwrap_or_default() {
            self.import_project(tx, parse_project(pv)?)?;
        }
        Ok(())
    }

    fn import_project(
        &mut self,
        tx: &rusqlite::Transaction,
        project: ImportedProject,
    ) -> Result<(), ApiError> {
        let ImportedProject {
            name,
            description,
            archived,
            created,
            payload_id,
        } = project;
        let UpsertedProject {
            id: row_id,
            dropped,
            changed,
        } = upsert_project(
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
        if let Some(dropped) = dropped {
            let conflict = json!({ "name": name, "dropped": dropped });
            self.project_description_conflicts.push(conflict);
        }
        // D181: the one remap entry that is routinely NOT the identity
        // — a destination that already knows this name kept its own row
        // and its own id, so a link naming the payload's project id has
        // to follow the row here.
        if let Some(payload_id) = payload_id {
            self.remap
                .insert((NodeType::Project, payload_id), row_id.clone());
        }
        self.projects_imported += 1;
        // D366: a merge logs what it changed.
        if !self.merge || changed {
            let payload = json!({ "name": name, "archived": archived });
            insert_event(tx, Entity::Project, &row_id, "import", &payload)?;
        }
        Ok(())
    }

    pub(super) fn ensure_task_project(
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
                let row_id = upsert_project(tx, name, None, false, &now(), None)?.id;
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
}

pub(super) fn import_default_project(
    tx: &rusqlite::Transaction,
    want_default: Option<String>,
) -> Result<Option<String>, ApiError> {
    let standing = get_config(tx, DEFAULT_PROJECT_KEY)?;
    if let Some(name) = &want_default {
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, archived FROM projects WHERE name = ?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let id = match row {
            None => {
                return Err(ApiError::bad_request(format!(
                    "store.import: `default_project` names {name:?}, which the payload's \
                     `projects` section does not define and the store does not have"
                )))
            }
            // D22: archived is out of rotation, so a default aimed at one is
            // a state no live sequence of calls can reach and the D23
            // open-time repair would undo on the next open anyway.
            Some((_, archived)) if archived != 0 => {
                return Err(ApiError::bad_request(format!(
                    "store.import: `default_project` names {name:?}, which is archived \
                     (an archived project cannot be the default)"
                )))
            }
            Some((id, _)) => id,
        };
        if standing.is_none() {
            set_config(tx, DEFAULT_PROJECT_KEY, name)?;
            let payload = json!({ "name": name, "default": true });
            insert_event(tx, Entity::Project, &id, "import", &payload)?;
        }
    }
    let default_project = standing.or_else(|| want_default.clone());
    Ok(default_project)
}
