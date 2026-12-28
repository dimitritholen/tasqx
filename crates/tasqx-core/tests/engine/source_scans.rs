//! What the engine's own source says about its events: every handler that opens a
//! mutation appends one, and every op it writes is undoable or refused by name.
//! The roster both scans walk is tested here too.

use crate::{engine_sources, rust_source};
use std::collections::BTreeSet;
use tasqx_core::engine::{NOT_UNDOABLE, UNDOABLE_OPS};

/// The roster's exact results on a tree with two sibling subdirectories, a
/// deeper `.rs` file and a non-`.rs` file. Checking the real tree for "some
/// nested path" passed with either sibling subtree dropped, so a walker that
/// skipped a directory would lose production coverage unnoticed.
#[test]
fn engine_sources_walk_every_subtree_and_only_rust_files() {
    let root = engine_sources::fixture(
        "walk",
        &[
            ("engine.rs", "root"),
            ("engine/alpha.rs", "alpha"),
            ("engine/alpha/inner.rs", "alpha inner"),
            ("engine/beta/one.rs", "beta one"),
            ("engine/beta/deeper/two.rs", "beta deeper two"),
            ("engine/beta/pairs.json", "{}"),
            ("lib.rs", "outside the engine"),
        ],
    );
    let sources = engine_sources::read_from(&root);
    let _ = std::fs::remove_dir_all(&root);
    let got: Vec<_> = sources
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("engine.rs", "root"),
            ("engine/alpha.rs", "alpha"),
            ("engine/alpha/inner.rs", "alpha inner"),
            ("engine/beta/deeper/two.rs", "beta deeper two"),
            ("engine/beta/one.rs", "beta one"),
        ]
    );
}

/// The production roster is the full one minus the files a parent pulls in as
/// `#[cfg(test)] mod NAME;`. Those files carry no attribute of their own, so a
/// guard cutting each file at `#[cfg(test)]` would read them whole.
#[test]
fn production_sources_drop_standalone_test_modules_and_nothing_else() {
    let root = engine_sources::fixture(
        "production",
        &[
            ("engine.rs", "mod alpha;\n"),
            (
                "engine/alpha.rs",
                "mod helper;\n\n#[cfg(test)]\nmod tests;\n",
            ),
            ("engine/alpha/helper.rs", "helper"),
            ("engine/alpha/tests.rs", "test only"),
            ("engine/beta.rs", "#[cfg(test)]\nmod other;\nmod tests;\n"),
            ("engine/beta/tests.rs", "production after all"),
            ("engine/beta/other.rs", "test only too"),
        ],
    );
    let production = engine_sources::production_of(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    let names: Vec<_> = production.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "engine.rs",
            "engine/alpha.rs",
            "engine/alpha/helper.rs",
            "engine/beta.rs",
            "engine/beta/tests.rs",
        ]
    );

    let real: Vec<_> = engine_sources::production_of(engine_sources::read())
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let all: Vec<_> = engine_sources::read()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let dropped: Vec<_> = all.iter().filter(|name| !real.contains(name)).collect();
    let named = ["tests.rs", "/tests/", "/test_fixtures.rs"];
    let is_test = |name: &&String| named.iter().any(|part| name.contains(part));
    assert!(!dropped.is_empty(), "the walk found no test module");
    assert_eq!(dropped, all.iter().filter(is_test).collect::<Vec<_>>());
}

/// A `#[cfg(test)] mod tests;` that does not name `dir/tests.rs` must not drop
/// it: one nested in an inline module names `dir/inner/tests.rs`, and one
/// redirected by `#[path]` names the path's file. Where the parent's
/// declarations leave a file ambiguous it stays in, so a guard scans more
/// rather than less.
#[test]
fn production_sources_keep_a_file_a_nested_or_redirected_test_module_does_not_name() {
    let root = engine_sources::fixture(
        "ambiguous",
        &[
            ("engine.rs", "mod gamma;\nmod delta;\n"),
            (
                "engine/gamma.rs",
                "mod tests;\n\nmod inner {\n    #[cfg(test)]\n    mod tests;\n}\n",
            ),
            ("engine/gamma/tests.rs", "production"),
            (
                "engine/delta.rs",
                "#[path = \"tests.rs\"]\nmod checks;\n\n#[path = \"unit.rs\"]\n#[cfg(test)]\nmod tests;\n",
            ),
            ("engine/delta/tests.rs", "production through #[path]"),
            ("engine/delta/unit.rs", "test only, kept as ambiguous"),
        ],
    );
    let production = engine_sources::production_of(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    let names: Vec<_> = production.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "engine.rs",
            "engine/delta.rs",
            "engine/delta/tests.rs",
            "engine/delta/unit.rs",
            "engine/gamma.rs",
            "engine/gamma/tests.rs",
        ]
    );
}

/// The whole-surface floor for the class of regression that `event_log` and
/// `dependencies` cover one handler at a time: a handler that opens a mutation
/// transaction must also append an event inside it, because DESIGN's coupling is
/// commit => exactly one event, and the daemon has no other way to learn that
/// anything changed.
///
/// The mutating set is DERIVED from the source, not listed here. A hand-written
/// list's failure mode is the handler nobody remembers to add to it — which is
/// how `dependency.add` and `dependency.remove` came to have no event assertion
/// at all — so the scan asks the code which handlers mutate: every method whose
/// body reaches for `begin_mutation`. A new handler is therefore covered the
/// day it is written.
///
/// What a text scan cannot see is that the right op reaches the right row with
/// the right payload; that is what the per-handler tests are for. What it does
/// catch, for all twenty-four at once and at zero runtime cost, is the write
/// disappearing entirely — the mutation that stayed green.
#[test]
fn every_handler_that_opens_a_mutation_also_appends_an_event() {
    let sources = production_fns(engine_sources::read());
    for helper in EVENT_VIA_HELPER {
        // `fn NAME(` at any visibility: `insert_link` is `pub(super)` (D238).
        let name = helper.trim_end_matches('(');
        let body = sources
            .iter()
            .flat_map(|(_, fns)| fns)
            .find(|f| f.name == name)
            .and_then(|f| f.body.as_deref())
            .unwrap_or_else(|| {
                panic!(
                    "`{helper}` is named as a handler's event door, and the \
                 engine sources hold no such function"
                )
            });
        // A door appends the event itself, or hands it to another door that
        // does: `claim_within` writes through `write_claim`, itself checked.
        let delegates = EVENT_VIA_HELPER
            .iter()
            .filter(|h| **h != helper)
            .any(|h| body.contains(h));
        assert!(
            body.contains("insert_event(") || delegates,
            "`{helper}` is named as a handler's event door and appends no event itself"
        );
    }
    let (silent, mutating) = eventless_mutations(&sources);
    assert!(
        silent.is_empty(),
        "a handler opens a mutation transaction but appends no event — the write \
         would land while every watcher (daemon push, `tasqx watch`, the audit \
         log) is told nothing:\n{}",
        silent.join("\n")
    );
    assert!(
        mutating >= 26,
        "the scan found only {mutating} mutating handlers — it has stopped matching"
    );
}

/// These handlers open a mutation and deliberately append no event, and they are
/// named here rather than skipped by a rule, so adding another one is a
/// decision somebody has to write down. `otlp_ingest` grows the raw OTLP
/// staging buffer; those rows are attributed to a task only later, by session
/// id and time window, so at ingest there is no entity whose watchers could be
/// told anything. `event_steps` runs an undo to see whether it is refused and
/// never commits it (D390). Every other mutation here changes a task.
const EVENTLESS_BY_DESIGN: [&str; 2] = ["otlp_ingest", "event_steps"];

/// Two handlers append their event one hop down, in the writer they share:
/// `memory_import` and `memory_refresh` both land a doc through `upsert_doc`
/// (#789), which is where the `memory.add` event is written. The helper is
/// NAMED rather than the rule loosened, and the guard checks that it really
/// does append an event — so delegation cannot become the hiding place this
/// guard exists to close.
/// D236: `task_claim` and `task_start` both write a lease through
/// `write_claim`, which appends the `claim`/`renew`/`takeover` event.
/// D241: `memory_add` lands its doc through `insert_new_doc`, the write
/// `note.promote` shares. D291: `task_claim` and `task_start`'s `claim`
/// share `claim_within`, which writes the lease through `write_claim`.
/// D357: `memory.import` lands each entry through `land_entry`, which writes a
/// new or changed one through `write_entry`, and that through `upsert_doc`.
/// D370: `land_refresh` does the same through `land_found` and `write_found`.
/// D366: `store.import` writes the `import` of each task through `finish_tasks`
/// and `log_tasks` (D373).
/// D390: `event.revert` writes the `undo` through `undo_step`, `undo_on` and
/// `log_undo`.
/// D393: a method that `task.bulk` runs too writes its event in the half that
/// takes the caller's transaction.
const EVENT_VIA_HELPER: [&str; 23] = [
    "finish_tasks(",
    "log_tasks(",
    "land_found(",
    "write_found(",
    "land_entry(",
    "write_entry(",
    "upsert_doc(",
    "write_claim(",
    "claim_within(",
    "write_note(",
    "insert_link(",
    "insert_new_doc(",
    "modify_within(",
    "task_done_inner(",
    "done_within(",
    "cancel_within(",
    "tag_add_within(",
    "tag_remove_within(",
    "bulk_change(",
    "run_change(",
    "undo_step(",
    "undo_on(",
    "log_undo(",
];

/// The production roster, each source read through `support/rust_source.rs`:
/// test-module files dropped, comments and literals blanked, test-only items
/// skipped. A test module's same-named fn cannot stand in for a helper, and a
/// raw string or a comment that looks like a method cannot move a boundary or
/// hide a handler.
fn production_fns(roster: Vec<(String, String)>) -> Vec<(String, Vec<rust_source::FnItem>)> {
    engine_sources::production_of(roster)
        .into_iter()
        .map(|(file, text)| (file, rust_source::fn_items(&text)))
        .collect()
}

/// The handlers in `sources` that open a mutation and append no event, as
/// `file: name`, and how many mutating handlers there are.
fn eventless_mutations(sources: &[(String, Vec<rust_source::FnItem>)]) -> (Vec<String>, usize) {
    let mut mutating = 0;
    let mut silent = Vec::new();
    for (file, fns) in sources {
        // `pub(crate)` too: `otlp_ingest` is crate-private (#90) and still a
        // handler this scan has to see.
        let handlers = fns
            .iter()
            .filter(|f| f.vis == "pub" || f.vis == "pub(crate)");
        for f in handlers {
            let Some(body) = f.body.as_deref() else {
                continue;
            };
            if !body.contains("self.begin_mutation()") {
                continue;
            }
            let name = f.name.as_str();
            mutating += 1;
            if EVENTLESS_BY_DESIGN.contains(&name) {
                continue;
            }
            if !(body.contains("insert_event(")
                || EVENT_VIA_HELPER.iter().any(|h| body.contains(h)))
            {
                silent.push(format!("{file}: {name}"));
            }
        }
    }
    (silent, mutating)
}

/// Task #95: the shared mutation fixture turns the handler scan red on its
/// real offenders only: the `pub async fn` in the fixture itself and the
/// method in the `tests.rs` its `#[path]` compiles. The decoys in a comment, a
/// raw string, the nested test-only items and the `#[cfg(test)]` module file
/// add no handler.
#[test]
fn the_handler_scan_flags_only_the_real_offenders_in_the_shared_fixture() {
    let sources = production_fns(engine_sources::guard_fixture_roster());
    assert_eq!(
        eventless_mutations(&sources),
        (
            vec![
                "engine.rs: offender".to_string(),
                "engine.rs: test_event_only".to_string(),
                "engine/tests.rs: via_path".to_string()
            ],
            3
        )
    );
}

/// Task #95: the event-op scan reads the fixture's one production op and
/// none of the decoys' ops.
#[test]
fn the_event_op_scan_reads_only_the_real_op_in_the_shared_fixture() {
    let ops = event_ops_in(engine_sources::guard_fixture_roster());
    assert_eq!(ops, BTreeSet::from(["fixture.op".to_string()]));
}

/// The handler scan above finds method boundaries in code only: a raw string
/// whose line starts with four spaces and `pub` once split `otlp_ingest` off
/// from its body and hid it from the scan.
#[test]
fn a_raw_string_that_looks_like_a_method_does_not_hide_a_handler() {
    let text = r####"
impl Engine {
    pub fn doc(&self) -> &'static str {
        r#"
    pub fn fake() {
"#
    }
    pub(crate) fn otlp_ingest(&self) {
        let tx = self.begin_mutation();
    }
}
"####;
    let fns = rust_source::fn_items(text);
    let names: Vec<(&str, &str)> = fns
        .iter()
        .map(|f| (f.name.as_str(), f.vis.as_str()))
        .collect();
    assert_eq!(names, [("doc", "pub"), ("otlp_ingest", "pub(crate)")]);
    assert!(fns[1]
        .body
        .as_deref()
        .is_some_and(|b| b.contains("self.begin_mutation()")));
}

/// Every `op` string literal the engine hands to `insert_event`, read out of the
/// engine sources rather than listed here (D30).
///
/// The extraction is deliberately strict: `insert_event(tx, Entity::X, id, "op",
/// payload)` has its op at argument index three, and anything that is not a
/// plain string literal there panics naming the file. A scanner that quietly
/// skipped a call site it could not parse would under-report the vocabulary,
/// which is the one failure mode that makes the guard below pass vacuously.
fn event_ops_the_engine_writes() -> BTreeSet<String> {
    event_ops_written_by(engine_sources::read())
}

/// [`event_ops_the_engine_writes`] over any engine roster.
fn event_ops_written_by(mut sources: Vec<(String, String)>) -> BTreeSet<String> {
    // The storage module too: the D172 tag migration logs `tag.normalize` from
    // there. It also holds `insert_event`'s own definition, skipped below.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources.extend(engine_sources::read_module(&src, "storage"));
    event_ops_in(sources)
}

/// The ops `roster`'s production code passes to `insert_event`.
fn event_ops_in(sources: Vec<(String, String)>) -> BTreeSet<String> {
    const CALL: &str = "insert_event(";
    let mut ops = BTreeSet::new();
    // A standalone test module carries no attribute of its own, so the
    // production roster drops those files; the shared lexer then blanks the
    // test-only items, the comments (the prose above a call site quotes the
    // helper's name constantly) and every literal but a one-line string, the op.
    for (file, source) in engine_sources::production_of(sources) {
        let code = rust_source::production_code(&source);
        for (i, _) in code.match_indices(CALL) {
            if code[..i].ends_with("fn ") {
                continue;
            }
            let args = &code[i + CALL.len()..];
            let op = args.split(',').nth(3).unwrap_or("").trim();
            let literal = op
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or_else(|| {
                    panic!(
                        "{file}: an insert_event call passes {op:?} as its op, which this scan \
                         cannot read as a string literal — the undo vocabulary guard would \
                         silently stop covering it"
                    )
                });
            ops.insert(literal.to_string());
        }
    }
    ops
}

/// A standalone test module that seeds a fixture with `insert_event` writes no
/// production operation, so its op must stay out of the undo vocabulary.
#[test]
fn a_test_module_insert_event_is_not_an_op_the_engine_writes() {
    let root = engine_sources::fixture(
        "event-ops",
        &[
            ("engine.rs", "#[cfg(test)]\nmod seed;\n"),
            (
                "engine/seed.rs",
                "fn seed() { insert_event(tx, Entity::Task, id, \"fixture.seed\", p); }\n",
            ),
        ],
    );
    let ops = event_ops_written_by(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        !ops.contains("fixture.seed"),
        "a test module's insert_event was read as an engine op: {ops:?}"
    );
}

/// Rule 2, enforced structurally: every operation the engine can write is either
/// undoable or refused BY NAME with a reason, and neither table names an op
/// nothing writes.
///
/// Without this, a mutation added tomorrow falls through to `undo`'s generic
/// "this build has never seen that op" message — which is the right answer for a
/// store written by a NEWER tasqx and the wrong one for an op this very binary
/// writes, because it tells the operator nothing about what would take it back.
/// The reverse direction matters just as much: an entry left behind after its
/// writer is deleted is a refusal message describing an operation that can no
/// longer happen.
#[test]
fn every_event_op_the_engine_writes_is_either_undoable_or_refused_by_name() {
    let written = event_ops_the_engine_writes();

    for op in &written {
        let undoable = UNDOABLE_OPS.contains(&op.as_str());
        let refused = NOT_UNDOABLE.iter().any(|(known, _)| known == op);
        assert!(
            undoable ^ refused,
            "`{op}` is written by the engine but is {} — it must be in exactly one of \
             UNDOABLE_OPS (with an exact inverse) or NOT_UNDOABLE (with the reason and what \
             does take it back)",
            match (undoable, refused) {
                (false, false) => "in neither undo table",
                _ => "in both undo tables",
            }
        );
    }

    for op in UNDOABLE_OPS {
        assert!(
            written.contains(op),
            "UNDOABLE_OPS names `{op}`, which no engine handler writes any more — undo claims to \
             reverse an operation that cannot happen"
        );
    }
    for (op, why) in NOT_UNDOABLE {
        assert!(
            written.contains(*op),
            "NOT_UNDOABLE names `{op}`, which no engine handler writes any more — a refusal \
             message for an operation that cannot happen"
        );
        assert!(
            why.len() > 60,
            "`{op}`'s refusal is {} characters, which cannot both name the reason and say what \
             does take it back",
            why.len()
        );
    }

    // A source-scanning guard's real failure mode is matching nothing. Twenty-two
    // distinct ops exist at the time of writing; re-derive from the count this
    // guard reports rather than adding the number of ops you just wrote.
    assert!(
        written.len() >= 22,
        "the scan found only {} event ops — it has stopped matching: {written:?}",
        written.len()
    );
}
