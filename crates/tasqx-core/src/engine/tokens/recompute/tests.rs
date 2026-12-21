/// `token_recompute` must take all of its database reads from ONE
/// snapshot. Each statement otherwise reads its own (WAL), and the apply
/// phase's `recompute_replace` deletes ALL of a task's log-parse rows —
/// so a row committed between two of the scan's reads (a daemon
/// attribution tick, a `token.add`) could be deleted without ever having
/// been scanned. Structural, for the same reason as `store_export`'s twin
/// guard in transfer/tests/export.rs: the interleaving point is inside SQLite, and
/// rusqlite's `hooks` feature — the only way to drive a write from
/// between two of our reads — is not compiled in.
///
/// The snapshot must also CLOSE before the write loop: the per-task
/// writes open their own IMMEDIATE transactions on the same connection,
/// and a still-open read transaction there is a nested-transaction error
/// at the first task.
#[test]
fn token_recompute_snapshots_its_read_phase() {
    // Through the shared lexer, comments blanked: prose in the body may
    // name the constructs this test scans for without being them.
    let body = crate::rust_source::fn_body(include_str!("../recompute.rs"), "token_recompute")
        .expect("token_recompute exists");
    let body = body.as_str();

    let guard = body
        .find("unchecked_transaction()")
        .expect("token_recompute must open a snapshot for its read phase");
    let first_read = body
        .find("self.conn.prepare")
        .expect("token_recompute reads the stored rows");
    assert!(
        guard < first_read,
        "the snapshot pins at the first read, so the transaction must be opened before it"
    );
    assert!(
        !body.contains("let _ = self.conn.unchecked_transaction"),
        "a `_` binding drops the transaction on the spot, making the guard a no-op"
    );
    let closed = body
        .find(".commit()")
        .expect("the read snapshot must close before the apply phase");
    let write_loop = body
        .find("for task_id in &order")
        .expect("the apply phase iterates the banked order");
    assert!(
        closed < write_loop,
        "the per-task IMMEDIATE writes need the read transaction gone first"
    );
}
