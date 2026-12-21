//! Whether a project a caller names is one this store can use.

use super::*;

/// Single-quote `value` for a POSIX shell, the way the pasted `tasqx init …`
/// hint in `require_live_project` needs: unconditionally, so the hint stays
/// one argv element even when the name holds spaces or embedded double
/// quotes. Any embedded single quote closes the quoting, escapes itself with
/// `\'`, then reopens it — the standard trick, since a single-quoted string
/// cannot contain a literal single quote.
pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// D23: assert `name` is a project this store can show — it exists and is not
/// archived. The one reader for every edge that files a task into an explicitly
/// named project (`task.add`, `task.modify`), so those two and `project.use`
/// cannot drift into disagreeing about what a usable project is.
///
/// Takes `&Connection` so callers can pass an open `Transaction` (which derefs
/// to it) and have the check share the write-locked snapshot of their INSERT —
/// the same trick `reaches` uses for cycle detection.
///
/// Unknown → `not_found` (the name is a typo, and a typo must not silently
/// swallow the task into a bucket no project surface lists). Archived →
/// `conflict`, the other half of D22: refusing an archived project as the
/// *default* while accepting it as an explicit target would leave the guard
/// half-applied, which is how the last three invisible-state bugs here worked.
pub(super) fn require_live_project(conn: &Connection, name: &str) -> Result<(), ApiError> {
    let archived: Option<i64> = conn
        .query_row(
            "SELECT archived FROM projects WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .optional()?;
    match archived {
        None => Err(ApiError::not_found(
            format!(
                "no project named {name} (create it with `tasqx init {}`)",
                shell_quote(name)
            ),
            Some(json!({ "name": name })),
        )),
        Some(a) if a != 0 => Err(ApiError::conflict(format!(
            "project is archived: {name} (archived projects cannot take new tasks)"
        ))),
        Some(_) => Ok(()),
    }
}

/// D109: a `project:`/`proj:` value in a FILTER, validated against the live
/// projects table at the same exact-match strictness the write side already
/// has (D23's `require_live_project`, above) — but not its archived-vs-missing
/// split, because a filter is a read: an archived project's tasks are still
/// real rows, and `tasqx list project:old-thing` naming an archived project is
/// not the mistake `task.add --project old-thing` is.
///
/// `tasqx list project:FIN-9695` (wrong case) or `project:nope-does-not-exist`
/// used to print `No tasks.` at exit 0 — the same silence `status:pendign`
/// answered before D34, and D27's collapse (a typo widening or, here,
/// emptying a result set and reading as the right answer) one predicate over.
/// `status:`/`priority:` already refuse a typo because their vocabulary is
/// closed at compile time; `project:` is open at parse time (the module
/// comment's split) but not at the call sites that hold a live table — this is
/// where that gap closes. Deliberately narrow: case-sensitive exact match
/// only, no fuzzy or case-insensitive matching (out of scope).
pub(super) fn validate_filter_projects(conn: &Connection, filter: &Filter) -> Result<(), ApiError> {
    for name in filter.project_names() {
        let exists: bool = conn
            .query_row(
                "SELECT 1 FROM projects WHERE name = ?1",
                params![name],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !exists {
            return Err(ApiError::not_found(
                format!(
                    "no project named {name} in filter (`tasqx projects --all` lists archived \
                     ones; names are case-sensitive)"
                ),
                Some(json!({ "name": name })),
            ));
        }
    }
    Ok(())
}
