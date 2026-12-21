use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Every `fn` in the engine → the literal params keys it reads out of a
/// value named `p`, expanded TRANSITIVELY through the helpers that take `p`
/// whole (`resolve_ref(p)`, `resolve_ref_on(&tx, p)`, `parse_sort(p)`,
/// `parse_fields(p)`).
///
/// Transitively and not one level, because the read is routinely two hops
/// down: a handler calls `resolve_ref(p)`, which calls
/// `resolve_ref_on(&self.conn, p)`, which is where `ref` is finally read.
/// A key read at the bottom of that chain is still a key `PARAMS` has to
/// declare, and the assertion below spells out the cost of missing one —
/// the engine reads it and the gate silently REFUSES it.
///
/// Reading the source is the point (D30: derive it, don't keep a list in
/// sync). The import loop is invisible to this on purpose — it reads its
/// keys off `tv`, the task document, not off `p`.
fn keys_read_per_fn() -> BTreeMap<String, BTreeSet<String>> {
    keys_read_per_fn_in(crate::engine_sources::read())
}

/// Task #95: on the shared mutation fixture the scan reads the key the
/// real `pub async fn offender` reads, and no decoy fn or key: not the
/// ones in a raw string, the nested test-only items or the
/// `#[cfg(test)]` module file.
#[test]
fn the_key_scan_reads_only_the_real_key_in_the_shared_fixture() {
    let keys = keys_read_per_fn_in(crate::engine_sources::guard_fixture_roster());
    let read: BTreeSet<&str> = keys.values().flatten().map(String::as_str).collect();
    // Inside a kept literal, a space or delimiter reads as U+FFFD, so a
    // key no PARAMS row can name stays one no row matches.
    let real = [
        "real_key",
        "review_key",
        "spaced\u{fffd}key",
        "raw_one_line",
    ];
    let mut all = BTreeSet::from(real);
    all.insert("after_literal");
    all.insert("paren\u{fffd}key");
    assert_eq!(read, all);
    assert_eq!(keys["offender"], BTreeSet::from(real.map(String::from)));
}

/// [`keys_read_per_fn`] over any engine roster.
fn keys_read_per_fn_in(roster: Vec<(String, String)>) -> BTreeMap<String, BTreeSet<String>> {
    // Each fn's body, read through the shared lexer: the production
    // roster without test modules, test-only items skipped (a test fn of
    // the same name would shadow the handler, since a later body wins in
    // the map below), comments blanked (the prose quotes param names
    // constantly) and every literal but a one-line string blanked. Whitespace
    // is collapsed, so a chain split across lines reads as one.
    let mut bodies: BTreeMap<String, String> = BTreeMap::new();
    for (_, text) in crate::engine_sources::production_of(roster) {
        let code: Vec<char> = crate::rust_source::production_code(&text).chars().collect();
        for f in crate::rust_source::fn_items(&text) {
            if let Some(span) = f.span {
                let flat = code[span].iter().filter(|c| !c.is_whitespace()).collect();
                bodies.insert(f.name, flat);
            }
        }
    }

    let direct = |body: &str| -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for pat in ["(p,\"", "p.get(\""] {
            for (i, _) in body.match_indices(pat) {
                let rest = &body[i + pat.len()..];
                if let Some(end) = rest.find('"') {
                    out.insert(rest[..end].to_string());
                }
            }
        }
        out
    };

    let passes_p = |body: &str, helper: &str| {
        let needle = format!("{helper}(");
        body.match_indices(&needle).any(|(i, _)| {
            let args = &body[i + needle.len()..];
            args.find(')')
                .map(|end| args[..end].split(',').any(|arg| arg == "p"))
                .unwrap_or(false)
        })
    };

    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in bodies.keys() {
        let mut keys = BTreeSet::new();
        let mut pending = vec![name.as_str()];
        let mut seen = BTreeSet::new();
        // Whole-`p` helper calls carry their keys into the caller. Follow
        // the chain transitively because connection-aware helpers pass
        // both a connection and `p` (for example `resolve_ref_on(&tx, p)`).
        while let Some(current) = pending.pop() {
            if !seen.insert(current) {
                continue;
            }
            let body = &bodies[current];
            keys.extend(direct(body));
            for helper in bodies.keys() {
                if helper != current && passes_p(body, helper) {
                    pending.push(helper);
                }
            }
        }
        out.insert(name.clone(), keys);
    }
    out
}

/// The method → handler-fn map, read off the `dispatch` match itself so no
/// step of this guard is hand-written.
fn method_to_handler() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in include_str!("../dispatch.rs").lines() {
        let t = line.trim();
        let Some((lhs, rhs)) = t.split_once("=>") else {
            continue;
        };
        let Some(method) = lhs
            .trim()
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix("\""))
        else {
            continue;
        };
        let Some(i) = rhs.find("engine.") else {
            continue;
        };
        let name: String = rhs[i + "engine.".len()..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        out.insert(method.to_string(), name);
    }
    out
}

/// D33's drift guard, and the reason the accepted-key table is safe to
/// exist at all: it is compared against the code that does the reading, so
/// a param added tomorrow either joins the table or turns the suite red.
/// The failure this project keeps paying for is a second copy nothing
/// compares — that is what this removes.
#[test]
fn the_accepted_key_table_matches_the_keys_the_engine_actually_reads() {
    let per_fn = keys_read_per_fn();
    let handlers = method_to_handler();
    assert_eq!(
        handlers.len(),
        PARAMS.len(),
        "every dispatch arm must have a PARAMS row"
    );

    for (method, accepted, _) in PARAMS {
        let handler = handlers
            .get(*method)
            .unwrap_or_else(|| panic!("`{method}` is in PARAMS but not in the dispatch match"));
        let read = per_fn.get(handler).unwrap_or_else(|| {
            panic!("dispatch names `engine.{handler}`, which no scanned engine module defines")
        });
        let declared: BTreeSet<String> = accepted.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            &declared, read,
            "`{method}` (engine::{handler}): PARAMS declares {declared:?} but the code reads \
             {read:?} — a key the engine reads and the table omits is silently REFUSED, and a \
             key the table declares and nobody reads is silently IGNORED"
        );
    }
}

/// #229 item 1: every other unknown-token error in this CLI (status,
/// sort key, filter field) lists the valid values inline so an agent can
/// self-correct in one turn. `dispatch`'s own "unknown method" error was
/// the one place that just said no — this pins that it now points at
/// `core.capabilities`, the method table's own advertisement, the same
/// way the others point at their accepted-value lists.
#[test]
fn an_unknown_method_points_at_core_capabilities() {
    let engine = crate::engine::Engine::open_in_memory().unwrap();
    let e = dispatch(&engine, "task.ghost", &json!({})).unwrap_err();
    assert!(
        e.message.contains("task.ghost"),
        "must still name the method that was not found: {}",
        e.message
    );
    assert!(
        e.message.contains("core.capabilities"),
        "must point at core.capabilities for the method list, the way \
         every other unknown-token error in this CLI names its valid \
         values inline: {}",
        e.message
    );
}

/// D33's gate, row by row: every request method refuses a key it does not
/// read, by name, through `dispatch` itself.
///
/// The failure this guards was found by probing: flipping the `document`
/// flag to `true` on 25 of the 42 rows — the one-token regression that
/// switches the unknown-key scan off for a method — survived the whole
/// workspace suite, because coverage was a ten-row table and a handful of
/// one-offs. `check_params` runs before the handler, so an empty store and
/// no other params are enough to reach it for every method.
#[test]
fn every_request_method_refuses_an_unknown_params_key() {
    let documents: Vec<&str> = PARAMS.iter().filter(|r| r.2).map(|r| r.0).collect();
    assert_eq!(
        documents,
        ["store.import"],
        "the D12 carve-out is for the one params object that is a data document"
    );
    let engine = crate::engine::Engine::open_in_memory().unwrap();
    for (method, _, _) in PARAMS.iter().filter(|r| r.0 != "store.import") {
        let e = dispatch(&engine, method, &json!({ "zz_bogus": 1 }))
            .expect_err(&format!("{method} accepted an unknown params key"));
        assert_eq!(e.code, crate::error::ErrorCode::BadRequest, "{method}");
        assert!(
            e.message.contains("unknown params key `zz_bogus`"),
            "{method} refused the unknown key over something else: {}",
            e.message
        );
    }
}

/// The gate must not have quietly turned an optional param into a required
/// one, and `params: null` (a client with nothing to say) must still work.
#[test]
fn an_empty_or_absent_params_object_passes_the_gate() {
    for (method, _, _) in PARAMS {
        check_params(method, &json!({})).unwrap_or_else(|e| panic!("{method}: {}", e.message));
        check_params(method, &Value::Null).unwrap_or_else(|e| panic!("{method}: {}", e.message));
    }
    // A non-object params is a caller sending something the engine cannot
    // read a single field from — the whole request ignored, not one key.
    let e = check_params("task.list", &json!([1, 2])).unwrap_err();
    assert!(e.message.contains("must be an object"), "{}", e.message);
}
