//! Who holds an id or a task number, and what a document may claim.

use super::*;

impl ImportState {
    pub(super) fn resolve_short_id(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        short_id: i64,
    ) -> Result<i64, ApiError> {
        // D4/D177: `short_id` is the handle the whole CLI addresses a task
        // by, and the column is NOT NULL UNIQUE — so a payload carrying a
        // number some OTHER task in this store already holds cannot be
        // written under it. The upsert keys on `id`, which never noticed, and
        // the raw UNIQUE violation came back through `From<rusqlite::Error>`
        // as `internal` / exit 1: the code §4 reserves for "internal bug;
        // safe to retry-report", with a message naming neither task. It was
        // then a `conflict` whose only remedy was a store nobody had —
        // merging two machines' stores, or restoring a filtered export on
        // top of live work, is the normal case, not a user error.
        //
        // So the arriving task keeps its id and takes a fresh number
        // instead, and the move is reported. Nothing keys on `short_id`:
        // dependencies, annotations, checks, links and events all key on the
        // id, so the only thing a move costs is what a human wrote down.
        //
        // A task this store ALREADY holds does not go through any of it: it
        // keeps the number it is addressed by HERE, whatever the document
        // says. That is the rule that makes importing one document twice a
        // no-op rather than a walk up the counter, and it is why the stored
        // number is read FIRST — with the row already present, the owner
        // query below would only ever find the payload's number held by some
        // third task, which is no collision at all.
        let stored_short_id: Option<i64> = tx
            .query_row(
                "SELECT short_id FROM tasks WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let short_id = match stored_short_id {
            Some(stored) => stored,
            // `.optional()`: no row is the normal case, and `query_row`
            // would otherwise raise `QueryReturnedNoRows`. The id is new
            // here, so any owner of the number is a DIFFERENT task.
            None => {
                let owner: Option<String> = tx
                    .query_row(
                        "SELECT id FROM tasks WHERE short_id = ?1",
                        params![short_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                match owner {
                    None => short_id,
                    // Whoever holds the number here — a task that was
                    // already in this store, or one an earlier row of this
                    // payload just wrote — the arriving task is new and the
                    // number is taken, so it moves. The OTHER fault, a
                    // document that hands one number to two tasks, was
                    // settled over the whole payload before this loop
                    // started (#796); by here there is nothing left to tell
                    // apart.
                    Some(_) => {
                        let minted = alloc_short_id(tx)?;
                        self.renumbered.push(json!({
                            "id": id,
                            "from": short_id,
                            "to": minted,
                        }));
                        minted
                    }
                }
            }
        };
        Ok(short_id)
    }
}

pub(super) fn preflight_tasks(tx: &rusqlite::Transaction, tasks: &[Value]) -> Result<(), ApiError> {
    // D177: the mint floor is raised above the WHOLE payload before a single
    // task is written, because a renumbered task mints from the same counter
    // and a number a LATER row in this document still claims would only move
    // the collision one row down — and renumber a task that had no conflict
    // at all. `bump_short_id_floor` never lowers the counter, so a payload
    // below it changes nothing. A number outside the mintable range is
    // skipped here and refused by name, with the task that carries it, in
    // the task loop; `checked_add` for the reason `alloc_short_id` has one.
    //
    // #796: the same pass answers the other whole-document question, for
    // the same reason it has to be asked before the first row lands. Two
    // payload tasks claiming one number is an incoherent DOCUMENT, not a
    // collision to renumber, and it is a property of the payload alone —
    // deciding it inside the loop, from the ids already written, made the
    // answer depend on the row order and on what the destination happened
    // to hold: a new task carrying the number a KNOWN task was renumbered
    // to here was refused as a same-payload duplicate one way round and
    // renumbered the other, while two new tasks both claiming a number the
    // destination holds were both quietly renumbered and accepted.
    let mut claims: HashMap<i64, String> = HashMap::new();
    let mut floor: Option<i64> = None;
    for tv in tasks {
        // Unreadable values are skipped, not diagnosed: `import_shape` and
        // the typed reads in the task loop refuse them by name, with the
        // task that carries them.
        let Ok(Some(short_id)) = opt_i64(tv, "short_id") else {
            continue;
        };
        floor = floor.max(Some(short_id));
        let Ok(Some(id)) = opt_str(tv, "id") else {
            continue;
        };
        // Keyed on the id, so a payload that repeats one task verbatim is
        // left to the `written` check in `parse_task`, which names that fault.
        let claimed = claims.entry(short_id).or_insert_with(|| id.clone());
        if *claimed != id {
            return Err(ApiError::conflict(format!(
                "store.import: task {id} carries short_id {short_id}, which task {claimed} \
                     in the same payload already claims — one short_id addresses exactly one \
                     task, so this document cannot be restored anywhere"
            )));
        }
    }
    if let Some(above) = floor.and_then(|n| n.checked_add(1)) {
        bump_short_id_floor(tx, above)?;
    }
    // #803: same pass, same reason — an annotation or check id claimed by
    // a task other than its actual owner is a property of the payload
    // against the store as it stood before this call, not something the
    // write loop should discover task by task.
    preflight_child_claims(tx, tasks, "annotations", "annotation")?;
    preflight_child_claims(tx, tasks, "checks", "check")?;
    Ok(())
}

/// The task already holding child row `child_id` in `table` — `None` when
/// nothing does, and a refusal when it is a task other than `task` (#802).
///
/// Annotation and check ids are global primary keys, so a payload can name one
/// another task owns, and the upserts of `children/` would MOVE the row: the owner
/// loses a note or a criterion it still lists, and its search index entry or
/// its evidence follows the thief. One annotation, and one check, belongs to
/// exactly one task — `import_token_measurements` has refused the same theft
/// at its own door since it was written, and this is that refusal at the other
/// two. `table`, `field` and `noun` are literals from the two call sites,
/// never anything the payload supplies.
pub(super) fn child_owner(
    tx: &rusqlite::Transaction,
    table: &str,
    field: &str,
    noun: &str,
    task: &str,
    child_id: &str,
) -> Result<Option<String>, ApiError> {
    let holder: Option<String> = tx
        .query_row(
            &format!("SELECT task_id FROM {table} WHERE id = ?1"),
            params![child_id],
            |r| r.get(0),
        )
        .optional()?;
    match &holder {
        Some(other) if other != task => Err(ApiError::bad_request(format!(
            "store.import: task {task}, {field} {child_id} already belongs to task {other} in \
             this store — one {noun} belongs to exactly one task (drop it from the payload, or \
             give it a fresh id)"
        ))),
        _ => Ok(holder),
    }
}

/// #803 (Qodo review of PR #129): refuse a payload `annotations[].id` or
/// `checks[].id` that belongs to a DIFFERENT task, walked once against the
/// store as it stood before a single task in this payload was written.
///
/// `child_owner` above already refuses this theft — but it was only ever
/// called from inside `import_annotations`/`import_checks`, per task, as the
/// write loop reached it. By then the non-merge path had already DELETEd
/// the CURRENT task's own children, so an owner listed earlier in the
/// payload WITHOUT this child left the id reading as free the moment a
/// later payload task claimed it: the theft this door exists to catch went
/// through, and the guard's answer depended on payload order rather than on
/// who actually holds the row. Run here, in the same pre-loop pass that
/// builds the short_id claims map and raises the mint floor (D177), for the
/// same reason: a property of the payload — and of the payload against the
/// store as it stood before this call — is decided once, before anything
/// moves. The in-loop `child_owner` calls stay: a merge still needs `Some`
/// to compare a check's `modified` or skip an annotation whose task already
/// holds it, and by the time they run this pass has already ruled out every
/// case where the holder they see is a task other than the one asking.
///
/// A same-payload double-claim — two different payload tasks naming one id
/// — is refused too, the same shape the short_id claims loop above uses:
/// `table` doubles as the task's own array field name (`"annotations"` /
/// `"checks"`), which is also every call site's literal.
fn preflight_child_claims(
    tx: &rusqlite::Transaction,
    tasks: &[Value],
    table: &str,
    noun: &str,
) -> Result<(), ApiError> {
    let field = format!("{table}[].id");
    let mut claims: HashMap<String, String> = HashMap::new();
    for tv in tasks {
        let Ok(Some(id)) = opt_str(tv, "id") else {
            continue;
        };
        let Ok(Some(rows)) = opt_array(tv, table) else {
            continue;
        };
        for row in rows {
            let Ok(Some(cid)) = opt_str_nonempty(row, "id") else {
                continue;
            };
            child_owner(tx, table, &field, noun, &id, &cid)?;
            let claimant = claims.entry(cid.clone()).or_insert_with(|| id.clone());
            if *claimant != id {
                return Err(ApiError::conflict(format!(
                    "store.import: task {id}, {field} {cid} is also claimed by task {claimant} \
                     in the same payload — one {noun} belongs to exactly one task, so this \
                     document cannot be restored anywhere"
                )));
            }
        }
    }
    Ok(())
}
