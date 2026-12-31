//! Every mutation takes the write lock before it reads what it decides on.

/// The handlers that lock in a fn they call, each named here so a new
/// delegation is a decision someone writes down.
const DELEGATES: &[(&str, &str)] = &[
    ("memory_import", "import_batch"),
    ("memory_refresh", "land_refresh"),
    ("task_add", "task_add_within"),
    ("task_bulk", "run_bulk"),
    ("task_start", "task_start_via"),
];

#[test]
fn every_mutation_locks_before_authoritative_reads() {
    let handlers = [
        "project_create",
        "project_use",
        "project_archive",
        "project_unarchive",
        "task_add",
        "task_start",
        "task_stop",
        "task_done",
        "task_modify",
        "task_bulk",
        "task_cancel",
        "task_reopen",
        "task_claim",
        "task_release",
        "tag_add",
        "annotation_add",
        "dependency_add",
        "dependency_remove",
        "link_add",
        "link_remove",
        "memory_add",
        "memory_remove",
        "memory_import",
        "memory_refresh",
        "store_import",
        "reminder_fire",
        "token_add",
        "token_attribute",
    ];
    let early = reads_before_lock(crate::engine_sources::read(), &handlers, DELEGATES);
    assert!(
        early.is_empty(),
        "a mutation performs an authoritative read before begin_mutation:\n{}",
        early.join("\n")
    );
}

/// The authoritative reads each of `handlers` in `roster` performs before
/// it calls `begin_mutation`, as `handler: read`. Panics when a handler is
/// missing or takes no lock.
fn reads_before_lock(
    roster: Vec<(String, String)>,
    handlers: &[&str],
    delegates: &[(&str, &str)],
) -> Vec<String> {
    // The production roster, read through the shared lexer: a test
    // module's same-named fn cannot stand in for the handler, and a
    // comment or literal cannot end a body early.
    let fns: Vec<crate::rust_source::FnItem> = crate::engine_sources::production_of(roster)
        .iter()
        .flat_map(|(_, text)| crate::rust_source::fn_items(text))
        .collect();
    const LOCK: &str = "self.begin_mutation()";
    let mut out = Vec::new();
    for handler in handlers {
        let body = fns
            .iter()
            .find(|f| f.name == *handler && f.vis == "pub")
            .and_then(|f| f.body.as_deref())
            .unwrap_or_else(|| panic!("missing mutation {handler}"));
        // A handler that delegates (`task_add` calls `task_add_within`)
        // locks in the fn it calls, which only `delegates` may name: what
        // runs before the lock is its own code through the call's whole
        // argument list, then the callee's code up to its lock.
        let before_lock = match body.find(LOCK) {
            Some(lock) => body[..lock].to_string(),
            None => delegates
                .iter()
                .find(|(from, _)| from == handler)
                .and_then(|(_, to)| {
                    let call = format!("self.{to}(");
                    let open = body.find(&call)? + call.len() - 1;
                    let args_end = closing_paren(body, open)?;
                    let inner = fns
                        .iter()
                        .find(|f| f.name == *to)
                        .and_then(|f| f.body.as_deref())?;
                    let lock = inner.find(LOCK)?;
                    Some(format!("{}{}", &body[..=args_end], &inner[..lock]))
                })
                .unwrap_or_else(|| panic!("{handler} must acquire a MutationContext")),
        };
        for forbidden in [
            "self.resolve_ref(",
            "self.resolve_ref_on(",
            "self.task_by_",
            "self.default_project(",
            "self.conn.",
        ] {
            if before_lock.contains(forbidden) {
                out.push(format!("{handler}: {forbidden}"));
            }
        }
    }
    out
}

/// The byte index of the `)` closing the `(` at byte `open` in `text`.
fn closing_paren(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Task #95: on the shared mutation fixture the guard flags the real
/// `pub async fn offender`'s early read, and the decoys hide nothing.
#[test]
fn the_lock_guard_flags_only_the_real_early_read_in_the_shared_fixture() {
    assert_eq!(
        reads_before_lock(
            crate::engine_sources::guard_fixture_roster(),
            &["offender", "via_path", "delegating"],
            &[("delegating", "delegating_within")]
        ),
        [
            "offender: self.resolve_ref(",
            "delegating: self.resolve_ref("
        ]
    );
}
