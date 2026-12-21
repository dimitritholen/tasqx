//! `memory.update`: change a doc in place.

use super::get::require_uuid_shape;
use super::source_identity::refuse_source_held_elsewhere;
use super::*;

impl Engine {
    /// `memory.update` — replace a doc's `title`/`body` in place (#135).
    /// Params: `id`, optional `title`, optional `body`, optional `source`,
    /// optional `project` (`null` clears it, D251), optional `standing` (#101), optional
    /// `expected_rev`. At least one of
    /// `title`/`body`/`source`/`project`/`standing` must be given.
    ///
    /// `memory.remove` is genuinely permanent — no `undo`, nothing in the
    /// event log to reconstruct the body from — so a correction had only two
    /// routes: add a second doc (the stale one still pollutes every later
    /// search) or delete-then-recreate (loses the id and the revision
    /// history, and risks the permanent half landing with nothing to follow
    /// it). This is the missing third route: an in-place UPDATE, so the id
    /// stays stable for anything that already cited it.
    ///
    /// `expected_rev` is `task.modify`'s optimistic-concurrency guard,
    /// unchanged: supplied and mismatched is a `conflict` naming both
    /// revs, never a silent overwrite.
    pub fn memory_update(&self, p: &Value) -> Result<Value, ApiError> {
        let id = req_str(p, "id")?;
        require_uuid_shape(&id)?;
        let title = opt_str_nonempty(p, "title")?;
        // Task #12/D135: `body` is stored as given, same as `memory.add` —
        // only `search_body` (below) is derived from it, so a doc corrected
        // to open with a fresh frontmatter block gets the index kept in
        // step without the stored body ever being rewritten.
        let body = opt_str_nonempty(p, "body")?;
        let source = opt_str(p, "source")?;
        let project = opt_str_nonempty(p, "project")?;
        // D251: an explicit `project: null` clears the scope; omitted still means
        // unchanged: task.modify's D18 convention (null clears, "" refused), an
        // explicit exception to D32's null-is-absent default.
        let clear_project = p.get("project").is_some_and(Value::is_null);
        // #101/D156: this is the retraction half of the flag — `standing:
        // false` is how a ruling stops being re-read every session, and it is
        // a change in its own right, so an update that names ONLY it is a
        // complete request and not the "nothing to do" refusal below.
        let standing = opt_bool(p, "standing")?;
        if title.is_none()
            && body.is_none()
            && source.is_none()
            && project.is_none()
            && !clear_project
            && standing.is_none()
        {
            return Err(ApiError::bad_request(
                "memory.update requires at least one of `title`, `body`, `source`, `project`, \
                 `standing`",
            ));
        }
        let expected_rev = opt_i64(p, "expected_rev")?;

        let tx = self.begin_mutation()?;
        let current = tx
            .query_row(
                "SELECT title, body, source, project, rev, standing FROM docs WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)? != 0,
                    ))
                },
            )
            .optional()?;
        let Some((cur_title, cur_body, cur_source, cur_project, cur_rev, cur_standing)) = current
        else {
            return Err(ApiError::not_found(
                format!("no memory doc with id {id}"),
                None,
            ));
        };

        if let Some(exp) = expected_rev {
            if exp != cur_rev {
                return Err(ApiError::new(
                    crate::ErrorCode::Conflict,
                    // CLI vocabulary here; the MCP transport rewrites this
                    // clause to its own tool and parameter from `data` (#613,
                    // `mcp::mcp_surface_message`), exactly as for `task.modify`.
                    format!(
                        "expected_rev {exp} but doc is at rev {cur_rev}: re-read it with \
                         `tasqx memory show {id} --json` and retry with --expected-rev {cur_rev}"
                    ),
                    Some(json!({ "expected": exp, "current": cur_rev, "id": id })),
                ));
            }
        }

        // D249: warn only on the write that makes a standing title long, so a
        // body-only edit of a legacy doc stays quiet.
        let title_warns = standing_title_made_long(
            &cur_title,
            title.as_deref(),
            cur_standing,
            standing.unwrap_or(cur_standing),
        );
        let new_title = title.clone().unwrap_or(cur_title);
        let new_body = body.clone().unwrap_or(cur_body);
        let new_search_body = crate::frontmatter::flatten(&new_body).into_owned();
        let new_source = source.clone().or(cur_source);
        refuse_source_held_elsewhere(&tx, new_source.as_deref(), &id)?;
        let new_project = if clear_project {
            None
        } else {
            project.clone().or(cur_project)
        };
        // #101: unnamed leaves the flag exactly as it was — the same "absent
        // is not `false`" the four fields above hold.
        let new_standing = standing.unwrap_or(cur_standing);
        let new_rev = cur_rev + 1;
        let ts = now();

        tx.execute(
            "UPDATE docs SET title = ?1, body = ?2, search_body = ?3, source = ?4, \
             project = ?5, standing = ?6, rev = ?7, modified = ?8 WHERE id = ?9",
            params![
                new_title,
                new_body,
                new_search_body,
                new_source,
                new_project,
                new_standing,
                new_rev,
                ts,
                id
            ],
        )?;
        insert_event(
            &tx,
            Entity::Doc,
            &id,
            "memory.update",
            &json!({
                "title": &new_title,
                "source": &new_source,
                "project": &new_project,
                "standing": new_standing,
                "rev": new_rev,
            }),
        )?;
        tx.commit()?;

        let mut out = json!({
            "id": id,
            "title": new_title,
            "source": new_source,
            "project": new_project,
            "standing": new_standing,
            "_rev": new_rev,
            "modified": ts,
        });
        if title_warns {
            with_standing_title_warning(&mut out, &new_title);
        }
        Ok(out)
    }
}

/// D249: whether an update makes a standing doc's title long: it is standing
/// afterwards and either its title changed or it just became standing. The
/// length test itself is [`with_standing_title_warning`]'s.
fn standing_title_made_long(
    cur_title: &str,
    new_title: Option<&str>,
    was_standing: bool,
    now_standing: bool,
) -> bool {
    now_standing && (new_title.is_some_and(|t| t != cur_title) || !was_standing)
}

/// D249: a standing doc's title over `STANDING_TITLE_MAX` bytes gets one
/// additive `warnings` entry, absent otherwise (the `task.add` convention).
/// A warning, never a refusal.
pub(super) fn with_standing_title_warning(out: &mut Value, title: &str) {
    if title.len() > STANDING_TITLE_MAX {
        out["warnings"] = json!([format!(
            "standing title is {} bytes, over the {STANDING_TITLE_MAX}-byte limit: a session whose \
             handshake overflows sees only titles, so shorten it to carry the rule on its own (D249)",
            title.len()
        )]);
    }
}
