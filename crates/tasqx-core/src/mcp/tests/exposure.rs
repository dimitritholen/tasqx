//! Every dispatch method has a tool, or a reason not to.

use serde_json::json;

use super::super::exposure::UNEXPOSED_METHODS;
use super::super::listing::tool_specs;
use super::engine;
use crate::dispatch::dispatch;

/// The tool registry is what an agent enumerates before it can call
/// anything, and every entry names a core dispatch method by string. A
/// renamed method leaves the tool listed and permanently broken — the
/// scope fence and the schema both still look fine, and nothing calls
/// `dispatch` with that name until an agent does.
#[test]
fn every_tool_names_a_method_dispatch_actually_routes() {
    let e = engine();
    for spec in tool_specs() {
        let err = dispatch(&e, spec.method, &json!({}))
            .err()
            .map(|err| err.message)
            .unwrap_or_default();
        assert!(
            !err.starts_with("unknown method"),
            "tool `{}` maps onto `{}`, which dispatch does not route",
            spec.name,
            spec.method
        );
    }
}

/// Every method `dispatch::PARAMS` carries either has a tool or is listed
/// in [`UNEXPOSED_METHODS`] with a reason. Both directions.
///
/// The failure this guards is not a bug in any one call — it is a surface
/// that drifts by omission. Ten of the methods on this table had gone
/// unexposed without anybody ruling on it, and with the internal ones set
/// aside they were the corrective or destructive half of a pair that WAS
/// exposed: tag and no untag, block and no unblock, close and no reopen,
/// write a memory and no way to retract it. Nothing failed while that was
/// true, because adding a tool is an edit and leaving one out is silence.
///
/// So silence stops being an option. A method added tomorrow must ship a
/// tool or say why not, and a reason that stops being true — the method is
/// exposed after all, or deleted — fails here rather than sitting on as a
/// note nobody re-reads. The repo already runs this shape over the docs
/// pages (the `VERBS`/`METHODS` guards under `docs/`); this is the same guard
/// pointed at the tool table.
#[test]
fn every_dispatch_method_is_exposed_or_listed_as_deliberately_unexposed() {
    let exposed: Vec<&str> = tool_specs().iter().map(|s| s.method).collect();
    let methods: Vec<&str> = crate::dispatch::PARAMS.iter().map(|(m, _, _)| *m).collect();
    assert_eq!(
        exposure_faults(&methods, &exposed, UNEXPOSED_METHODS),
        Vec::<String>::new()
    );
}

/// The invariant itself, as a function of its three tables, so it can be
/// run against inconsistent ones.
///
/// Split out for exactly one reason: a guard asserted only over the real
/// tables is a guard nobody has seen fail. Delete its assertions and the
/// suite stays green, which is the failure mode this project already has a
/// rule about — a test watched red is the only test whose behaviour is
/// known. `every_dispatch_method_is_exposed_or_listed_as_deliberately_unexposed`
/// drives it with the shipping tables; the fixtures below drive it with
/// broken ones and assert it complains.
fn exposure_faults(methods: &[&str], exposed: &[&str], unexposed: &[(&str, &str)]) -> Vec<String> {
    let mut faults = Vec::new();
    for method in methods {
        let has_tool = exposed.contains(method);
        let listed = unexposed.iter().any(|(m, _)| m == method);
        if !has_tool && !listed {
            faults.push(format!(
                "`{method}` is in PARAMS, has no MCP tool, and is not in \
                 UNEXPOSED_METHODS. Expose it, or add it there with the reason — an \
                 omission nobody wrote down is how this surface became additive-only \
                 in the first place"
            ));
        }
        if has_tool && listed {
            faults.push(format!(
                "`{method}` is BOTH exposed and listed as deliberately unexposed; the \
                 reason beside it is now false and the next reader will believe it"
            ));
        }
    }
    for (method, reason) in unexposed {
        if !methods.contains(method) {
            faults.push(format!(
                "UNEXPOSED_METHODS names `{method}`, which is not a dispatch method — a \
                 renamed or deleted method leaves a reason behind that reads as current"
            ));
        }
        if reason.len() <= 40 {
            faults.push(format!(
                "`{method}` is excused in {} characters. A reason short enough to be a \
                 label is a label, and the point of this table is the argument",
                reason.len()
            ));
        }
    }
    faults
}

/// Each way the exposure table can be wrong, proved to be caught.
///
/// Without this, the guard above is a test of the current tables rather
/// than a test of the rule: it passes today, it passes with its assertions
/// deleted, and nobody finds out until a method ships unreachable again.
#[test]
fn the_exposure_guard_catches_every_way_the_tables_can_disagree() {
    let long = "a reason long enough to clear the floor this guard sets on excuses";

    // A method with neither a tool nor a written reason: the original
    // defect, and the one that arrives by doing nothing at all.
    let faults = exposure_faults(&["task.add", "task.reopen"], &["task.add"], &[]);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].contains("task.reopen"), "{faults:?}");

    // A reason that has stopped being true because the method was exposed.
    let faults = exposure_faults(&["task.add"], &["task.add"], &[("task.add", long)]);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].contains("BOTH exposed and listed"), "{faults:?}");

    // A reason left behind by a method that no longer exists.
    let faults = exposure_faults(&["task.add"], &["task.add"], &[("task.ghost", long)]);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].contains("not a dispatch method"), "{faults:?}");

    // An excuse short enough to be a label.
    let faults = exposure_faults(&["task.add"], &[], &[("task.add", "internal")]);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(
        faults[0].contains("short enough to be a label"),
        "{faults:?}"
    );

    // And consistent tables produce nothing, so the fixtures above are
    // failing for their own reason rather than because anything complains.
    assert_eq!(
        exposure_faults(
            &["task.add", "task.cancel"],
            &["task.add"],
            &[("task.cancel", long)]
        ),
        Vec::<String>::new()
    );
}
