//! Projects domain methods for Engine.

use super::*;

/// #229 item 3: `project.use` and `project.archive`'s not_found on an unknown
/// name used to say only "no project named X", while the same class of error
/// on `task.add --project`/`task.modify --project` (`require_live_project`,
/// `engine.rs`) names the fix inline. This is that hint, plus the pointer
/// `require_live_project` does not need but these two verbs do: the likeliest
/// reason `archive X` (and, less often, `use X`) comes back not_found is that
/// X is already archived — out of the default `projects` listing — and
/// `--all` is exactly what reveals that case.
fn unknown_project_message(name: &str) -> String {
    format!(
        "no project named {name} (`tasqx projects --all` lists archived ones; \
         create it with `tasqx init {name}`)"
    )
}

impl Engine {
    /// `project.create` — mint a project. Params: `name` (the dotted path),
    /// optional `description`. A name that already exists is `conflict`.
    ///
    /// The first project created also becomes the default (D21), so this is the
    /// method that decides where a bare `tasqx add` lands.
    pub fn project_create(&self, p: &Value) -> Result<Value, ApiError> {
        let name = req_str(p, "name")?;
        let description = opt_str_nonempty(p, "description")?;

        let id = crate::clock::uuid_v7().to_string();
        let ts = now();
        let tx = self.begin_mutation()?;
        let exists: bool = tx
            .query_row(
                "SELECT 1 FROM projects WHERE name = ?1",
                params![name],
                |_| Ok(()),
            )
            .is_ok();
        if exists {
            return Err(ApiError::conflict(format!(
                "project already exists: {name}"
            )));
        }
        tx.execute(
            "INSERT INTO projects (id, name, description, archived, created) \
             VALUES (?1, ?2, ?3, 0, ?4)",
            params![id, name, description, ts],
        )?;
        let existing = get_config(&tx, DEFAULT_PROJECT_KEY)?;
        let claimed = existing.is_none();
        if claimed {
            set_config(&tx, DEFAULT_PROJECT_KEY, &name)?;
        }
        insert_event(
            &tx,
            Entity::Project,
            &id,
            "create",
            &json!({ "name": name, "description": description, "default": claimed }),
        )?;
        tx.commit()?;

        let current_default = if claimed {
            Some(name.clone())
        } else {
            existing
        };
        Ok(json!({
            "id": id,
            "name": name,
            "default": claimed,
            "current_default": current_default,
        }))
    }

    /// D21: point the default project at an existing, live project. This is the
    /// only method that moves the default once it is set.
    pub fn project_use(&self, p: &Value) -> Result<Value, ApiError> {
        let name = req_str_lookup(p, "name")?;

        let tx = self.begin_mutation()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, archived FROM projects WHERE name = ?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, archived) = row.ok_or_else(|| {
            ApiError::not_found(
                unknown_project_message(&name),
                Some(json!({ "name": name })),
            )
        })?;
        if archived != 0 {
            return Err(ApiError::conflict(format!(
                "project is archived: {name} (archived projects cannot be the default)"
            )));
        }

        let previous = get_config(&tx, DEFAULT_PROJECT_KEY)?;
        set_config(&tx, DEFAULT_PROJECT_KEY, &name)?;
        insert_event(
            &tx,
            Entity::Project,
            &id,
            "use",
            &json!({ "name": name, "previous": previous }),
        )?;
        tx.commit()?;

        Ok(json!({ "name": name, "default": true, "previous": previous }))
    }

    /// The current default project — the project a bare `task.add` inherits.
    ///
    /// Claimed by any `project.create` made while the store holds no default,
    /// not just the first create ever (D21); moved explicitly by `project.use`;
    /// cleared by `project.archive` when the project it archives is the one the
    /// key names (D22); and cleared again by the stale-default repair on open,
    /// for a store written by older code whose default points at a project that
    /// is archived or gone. "The first create wins forever" is therefore the
    /// wrong thing to reason from: a store whose default an archive cleared has
    /// its next create claim the key again.
    pub fn default_project(&self) -> Result<Option<String>, ApiError> {
        get_config(&self.conn, DEFAULT_PROJECT_KEY)
    }

    /// `project.list` — every project by name. Param: `include_archived`
    /// (default `false`). Each row carries a `default` flag read from the same
    /// config key `core.capabilities` reports, so the two cannot disagree.
    pub fn project_list(&self, p: &Value) -> Result<Value, ApiError> {
        let include_archived = opt_bool(p, "include_archived")?.unwrap_or(false);
        let sql = if include_archived {
            "SELECT id, name, description, archived FROM projects ORDER BY name"
        } else {
            "SELECT id, name, description, archived FROM projects WHERE archived = 0 ORDER BY name"
        };
        let default = self.default_project()?;
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            let name = r.get::<_, String>(1)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "default": default.as_deref() == Some(name.as_str()),
                "name": name,
                "description": r.get::<_, Option<String>>(2)?,
                "archived": r.get::<_, i64>(3)? != 0,
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(json!({
            "count": out.len(),
            "store_empty": self.store_is_empty()?,
            "projects": out,
        }))
    }

    /// `project.archive` — hide a project from the default listing by `name`.
    /// Its tasks are untouched: archiving is a shelf, not a delete.
    ///
    /// `name` is read as a LOOKUP rather than validated (D28/D36): retiring a
    /// legacy whitespace-named project is exactly the escape hatch the name
    /// rules must not weld shut.
    ///
    /// A project that is ALREADY archived is a `conflict` (D22), not a second
    /// `ok`: see the refusal below for why.
    ///
    /// D89: the result also carries `open_tasks` and `open_overdue` — the work
    /// this archive leaves fully live and unmentioned everywhere else (`list`,
    /// `agenda`, `report`). Counted inside the same IMMEDIATE transaction as the
    /// archive itself, against the same clock, so the number printed is exactly
    /// what a `tasqx list project:<name>` run immediately after would show —
    /// never a race against a concurrent add.
    pub fn project_archive(&self, p: &Value) -> Result<Value, ApiError> {
        let name = req_str_lookup(p, "name")?;

        let tx = self.begin_mutation()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, archived FROM projects WHERE name = ?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, already) = row.ok_or_else(|| {
            ApiError::not_found(
                unknown_project_message(&name),
                Some(json!({ "name": name })),
            )
        })?;
        if already != 0 {
            return Err(ApiError::conflict(format!(
                "project is already archived: {name} (`tasqx projects --all` lists it; \
                 archiving it again would change nothing)"
            )));
        }
        tx.execute(
            "UPDATE projects SET archived = 1 WHERE id = ?1",
            params![id],
        )?;
        let (open_tasks, open_overdue) = {
            let now_ts = crate::clock::now();
            let mut stmt = tx.prepare("SELECT status, due FROM tasks WHERE project = ?1")?;
            let mut rows = stmt.query(params![name])?;
            let (mut open, mut overdue) = (0i64, 0i64);
            while let Some(row) = rows.next()? {
                let status: String = row.get(0)?;
                let status = Status::parse(&status).unwrap_or(Status::Pending);
                if !status.is_open() {
                    continue;
                }
                open += 1;
                let due: Option<String> = row.get(1)?;
                if status.can_be_overdue()
                    && due
                        .as_deref()
                        .and_then(parse_ts)
                        .is_some_and(|d| crate::filter::overdue_at(d, now_ts))
                {
                    overdue += 1;
                }
            }
            (open, overdue)
        };
        let default_cleared = get_config(&tx, DEFAULT_PROJECT_KEY)?.as_deref()
            == Some(name.as_str())
            && clear_config(&tx, DEFAULT_PROJECT_KEY)?;
        insert_event(
            &tx,
            Entity::Project,
            &id,
            "archive",
            &json!({
                "name": name,
                "default_cleared": default_cleared,
                "open_tasks": open_tasks,
                "open_overdue": open_overdue,
            }),
        )?;
        tx.commit()?;

        Ok(json!({
            "name": name,
            "archived": true,
            "default_cleared": default_cleared,
            "open_tasks": open_tasks,
            "open_overdue": open_overdue,
        }))
    }

    /// `project.unarchive` (D215) — put an archived project back into rotation
    /// by `name`. The mirror of [`Engine::project_archive`]: a project that is
    /// not archived is a `conflict` (the same unfalsifiable-write rule, D22), an
    /// unknown name is `not_found`. It does not re-point the default project an
    /// archive may have cleared; `use` does that.
    pub fn project_unarchive(&self, p: &Value) -> Result<Value, ApiError> {
        let name = req_str_lookup(p, "name")?;

        let tx = self.begin_mutation()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, archived FROM projects WHERE name = ?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, archived) = row.ok_or_else(|| {
            ApiError::not_found(
                unknown_project_message(&name),
                Some(json!({ "name": name })),
            )
        })?;
        if archived == 0 {
            return Err(ApiError::conflict(format!(
                "project is not archived: {name} (unarchiving it would change nothing)"
            )));
        }
        tx.execute(
            "UPDATE projects SET archived = 0 WHERE id = ?1",
            params![id],
        )?;
        let open = Status::sql_in_list(Status::is_open);
        let open_tasks: i64 = tx.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE project = ?1 AND status IN ({open})"),
            params![name],
            |r| r.get(0),
        )?;
        insert_event(
            &tx,
            Entity::Project,
            &id,
            "unarchive",
            &json!({ "name": name, "open_tasks": open_tasks }),
        )?;
        tx.commit()?;

        Ok(json!({ "name": name, "archived": false, "open_tasks": open_tasks }))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// #229 item 3: `task.add --project nosuch` names the fix
    /// ("create it with `tasqx init nosuch`"); `project.use`/`project.archive`
    /// on an unknown name did not, even though it is the identical "no project
    /// named X" not_found. Pins both verbs against the hint `require_live_project`
    /// already gives `task.add`/`task.modify`.
    #[test]
    fn use_and_archive_on_an_unknown_project_name_the_fix_like_add_does() {
        let e = crate::Engine::open_in_memory().unwrap();

        let use_err = e
            .project_use(&json!({ "name": "nosuch" }))
            .expect_err("an unknown project must be not_found");
        assert_eq!(use_err.code, crate::ErrorCode::NotFound);
        assert!(
            use_err.message.contains("tasqx init nosuch"),
            "project.use's not_found must name the fix, like task.add's does: {}",
            use_err.message
        );

        let archive_err = e
            .project_archive(&json!({ "name": "nosuch" }))
            .expect_err("an unknown project must be not_found");
        assert!(
            archive_err.message.contains("tasqx init nosuch"),
            "project.archive's not_found must name the fix, like task.add's does: {}",
            archive_err.message
        );
        assert!(
            archive_err.message.contains("--all"),
            "archive's likeliest not_found cause is 'already archived', so the \
             message must point at `tasqx projects --all` which reveals that case: {}",
            archive_err.message
        );
    }
}
