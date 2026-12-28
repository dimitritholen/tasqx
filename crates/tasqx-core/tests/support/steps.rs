//! Undo in a test that calls the engine's methods and not `dispatch`, which is
//! what gives a call its step (D390).

use rusqlite::Connection;

/// Give each write that has none a step of its own, as if `dispatch` made it. A
/// completion and the next occurrence it made stay one (D215).
pub(super) fn number_steps(conn: &Connection) {
    let sql = "SELECT rowid, op = 'add' AND json_extract(payload, '$.spawned_from') IS NOT NULL \
               FROM events WHERE step IS NULL ORDER BY rowid";
    let mut unnumbered = conn.prepare(sql).unwrap();
    let rows = unnumbered.query_map([], |r| Ok((r.get(0)?, r.get(1)?)));
    let rows: Vec<(i64, bool)> = rows.unwrap().map(Result::unwrap).collect();
    for (rowid, spawned) in rows {
        if !spawned {
            conn.execute("INSERT INTO steps(actor) VALUES ('user')", [])
                .unwrap();
        }
        let sql = "UPDATE events SET step = (SELECT MAX(id) FROM steps) WHERE rowid = ?1";
        conn.execute(sql, [rowid]).unwrap();
    }
}
