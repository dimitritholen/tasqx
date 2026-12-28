//! The full migration: the schema, then what an older store lacks.

use rusqlite::{Connection, Transaction};

use super::config::repair_stale_default_project;
use super::memory_index::migrate_memory;
use super::schema::SCHEMA;
use super::steps::migrate_steps;
use super::tags::fold_stale_tags;
use super::vector_index::migrate_vectors;
use crate::error::ApiError;

/// The columns `task_git_refs` has today, for [`reconcile_task_git_refs`].
const TASK_GIT_REFS_COLUMNS: [&str; 8] = [
    "id", "task_id", "kind", "ref", "state", "created", "modified", "noted",
];

/// D242: `CREATE TABLE IF NOT EXISTS` leaves a `task_git_refs` an unreleased
/// build created in another shape untouched, and every read then fails on a
/// missing column. No released build ever wrote the table, so a stale empty
/// one is dropped (the batch below recreates it) and a stale one holding rows
/// is refused by name, never rewritten blind.
fn reconcile_task_git_refs(conn: &Connection) -> Result<(), ApiError> {
    let have: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('task_git_refs')")
        .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
        .map_err(|e| ApiError::internal(format!("cannot inspect task_git_refs: {e}")))?;
    if have.is_empty() {
        return Ok(()); // no such table yet
    }
    let missing: Vec<&str> = TASK_GIT_REFS_COLUMNS
        .into_iter()
        .filter(|c| !have.iter().any(|h| h == c))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM task_git_refs", [], |r| r.get(0))
        .map_err(|e| ApiError::internal(format!("cannot inspect task_git_refs: {e}")))?;
    if rows > 0 {
        return Err(ApiError::internal(format!(
            "table task_git_refs is missing column(s) {} and holds {rows} row(s): \
             a pre-release build created it in an older shape, and tasqx will not \
             rewrite rows it cannot map. Export what you need, then drop the table \
             (DROP TABLE task_git_refs) and reopen the store",
            missing.join(", ")
        )));
    }
    conn.execute_batch("DROP TABLE task_git_refs")
        .map_err(|e| ApiError::internal(format!("cannot recreate task_git_refs: {e}")))
}

/// D236: a closed task holds no claim. One trigger rather than a clause on
/// every write that can close a task (`done`, `cancel`, a `modify` to
/// cancelled, an import, an undo), so none of them can forget it.
const CLAIM_ENDS_ON_CLOSE: &str = "CREATE TRIGGER IF NOT EXISTS tasks_claim_ends_on_close \
     AFTER UPDATE OF status ON tasks \
     WHEN NEW.status IN ('done', 'cancelled') AND NEW.claimed_by IS NOT NULL \
     BEGIN UPDATE tasks SET claimed_by = NULL, claim_expires = NULL WHERE id = NEW.id; END; \
     CREATE TRIGGER IF NOT EXISTS tasks_claim_ends_on_closed_insert \
     AFTER INSERT ON tasks \
     WHEN NEW.status IN ('done', 'cancelled') AND NEW.claimed_by IS NOT NULL \
     BEGIN UPDATE tasks SET claimed_by = NULL, claim_expires = NULL WHERE id = NEW.id; END;";

/// Idempotent schema migration. Creates all MVP entity tables plus the
/// append-only event log and the `meta` counter table, with indices sized for
/// the §5 list filters (status, project, due, tag).
///
/// `tx` is `prepare`'s `BEGIN IMMEDIATE`: every step runs inside it and
/// none opens a transaction of its own (D308).
pub(super) fn migrate(tx: &Transaction) -> Result<(), ApiError> {
    let conn: &Connection = tx;
    reconcile_task_git_refs(conn)?;
    conn.execute_batch(SCHEMA)?;

    // `CREATE TABLE IF NOT EXISTS` above is a no-op on a store that predates a
    // column, so additive columns need an explicit ALTER for existing files.
    // Fresh stores get `remind` from the CREATE and skip this.
    add_column_if_missing(conn, "tasks", "remind", "TEXT")?;
    add_column_if_missing(conn, "tasks", "budget_tokens", "INTEGER")?;
    add_column_if_missing(conn, "tasks", "delivered_annotation_id", "TEXT")?;
    add_column_if_missing(
        conn,
        "tasks",
        "tracked_adjustment_seconds",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column_if_missing(conn, "tasks", "spawned_from", "TEXT")?;
    add_column_if_missing(conn, "tasks", "claimed_by", "TEXT")?;
    add_column_if_missing(conn, "tasks", "claim_expires", "TEXT")?;
    conn.execute_batch(CLAIM_ENDS_ON_CLOSE)?;

    // Must follow the ALTER: on an upgraded store the column does not exist
    // until the statement above runs. Partial, because the scheduler only ever
    // asks for the (typically tiny) set of tasks that carry a reminder.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tasks_remind ON tasks(remind) \
         WHERE remind IS NOT NULL;",
    )?;

    add_dependency_foreign_keys_if_missing(conn)?;
    repair_stale_default_project(conn)?;
    migrate_memory(tx)?;

    // D113: `annotation.remove` tombstones a row rather than deleting it — the
    // removal event, the id and the timestamp stay, only `body` is overwritten.
    // `NULL` means "never removed"; every reader that lists annotations filters
    // on it. Additive column, same upgrade path as `remind` above.
    add_column_if_missing(conn, "annotations", "removed", "TEXT")?;
    // #30: idx_annotations_task_id above covers task_id on its own, so the
    // older single-column index an upgraded store still has is dead weight.
    conn.execute_batch("DROP INDEX IF EXISTS idx_annotations_task;")?;
    // D167: the unsplit count. 0 on every existing row, which is what those
    // rows mean — each was reported split.
    add_column_if_missing(
        conn,
        "token_usage",
        "total_tokens",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    // Before the first event that this upgrade writes: an event names its step.
    migrate_steps(conn)?;
    fold_stale_tags(tx)?;
    // After the `removed` ALTER above: the annotation trigger reads it.
    migrate_vectors(tx)
}

/// Rebuild `dependencies` with the two FOREIGN KEYs on a store created before
/// they existed. `CREATE TABLE IF NOT EXISTS` is a no-op there and SQLite has no
/// `ADD CONSTRAINT`, so the table is recreated per the official 12-step ALTER
/// recipe. Any edge that is already dangling is *dropped* rather than carried:
/// it could not be seen or deleted through the API anyway, and keeping it would
/// fail the rebuild's FK check.
fn add_dependency_foreign_keys_if_missing(conn: &Connection) -> Result<(), ApiError> {
    let has_fk = conn
        .prepare("PRAGMA foreign_key_list(dependencies)")?
        .query_map([], |_| Ok(()))?
        .next()
        .is_some();
    if has_fk {
        return Ok(());
    }
    // Inside `prepare`'s transaction (D308), where `PRAGMA foreign_keys` is a
    // no-op, so the rebuild runs with the keys on. That is safe: the INSERT
    // copies only edges whose two tasks exist, and no table references
    // `dependencies`, so neither the copy nor the DROP can violate a key.
    conn.execute_batch(
        r#"
        CREATE TABLE dependencies_new (
            task_id       TEXT NOT NULL,
            depends_on_id TEXT NOT NULL,
            PRIMARY KEY (task_id, depends_on_id),
            FOREIGN KEY (task_id)       REFERENCES tasks(id),
            FOREIGN KEY (depends_on_id) REFERENCES tasks(id)
        );
        INSERT INTO dependencies_new (task_id, depends_on_id)
            SELECT d.task_id, d.depends_on_id FROM dependencies d
            JOIN tasks a ON a.id = d.task_id
            JOIN tasks b ON b.id = d.depends_on_id;
        DROP TABLE dependencies;
        ALTER TABLE dependencies_new RENAME TO dependencies;
        CREATE INDEX IF NOT EXISTS idx_deps_dependson ON dependencies(depends_on_id);
        "#,
    )?;
    Ok(())
}

/// Add `col` to `table` when it isn't there yet — the additive-migration
/// primitive for stores created by an older build. SQLite has no
/// `ADD COLUMN IF NOT EXISTS`, so the column list is checked first. It
/// reports nothing back: D135's `docs.search_body` backfill selects the rows
/// still at the default (`''`) on every open (see [`migrate_memory`]), so no
/// caller needs a signal that the column is new, and none may gate a backfill
/// on one.
pub(super) fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    col: &str,
    decl: &str,
) -> Result<(), ApiError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let present = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|c| c == col);
    if !present {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {decl}"))?;
    }
    Ok(())
}
