//! Projects: the rows a document declares, the one a task only names, and the
//! default.

use super::archive_log::{clear_default, ArchiveLog};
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
        p: &Value,
    ) -> Result<(), ApiError> {
        // D372: on a merge the logs say what is archived. A flag of a document
        // is only what was so when it was written.
        let log = match self.merge {
            true => ArchiveLog::of_both(tx, p)?,
            false => ArchiveLog::default(),
        };
        for pv in declared.unwrap_or_default() {
            let mut project = parse_project(pv)?;
            project.archived = log.says(&project.name).unwrap_or(project.archived);
            self.import_project(tx, project)?;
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
        let default_cleared = self.merge && archived && clear_default(tx, &name)?;
        // D366: a merge logs what it changed.
        if !self.merge || changed || default_cleared {
            let mut payload = json!({ "name": name, "archived": archived });
            if default_cleared {
                payload["default_cleared"] = json!(true);
            }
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
    merge: bool,
) -> Result<Option<String>, ApiError> {
    let standing = get_config(tx, DEFAULT_PROJECT_KEY)?;
    // D372: what a merge knows to be archived can still be the default in a
    // copy from before that. It is none then, and no reason to refuse the rest.
    let want_default = match want_default {
        Some(name) if merge && is_archived(tx, &name)? => None,
        other => other,
    };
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

fn is_archived(tx: &rusqlite::Transaction, name: &str) -> Result<bool, ApiError> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects WHERE name = ?1 AND archived <> 0)",
        params![name],
        |r| r.get(0),
    )?)
}
