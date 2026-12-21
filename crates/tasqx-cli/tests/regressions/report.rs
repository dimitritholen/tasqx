//! What `report` asks the engine for and puts in its HTML.

use super::support::{bin, fresh_config_dir};

/// `tasqx report <filter> --html` IGNORED its filter entirely.
///
/// `run_html_report` never received `args`, and `html::generate` built its own
/// three queries from scratch — so the two output modes of ONE command answered
/// two different questions. A filter naming a project that does not exist
/// produced a byte-identical page to no filter at all, while the terminal path
/// correctly printed nothing. This runs the real binary because the drop
/// happened in the `main` dispatch match, which no unit test on
/// `report_params` can see: the params were right and simply never asked for.
///
/// Both argument orders, because the tail is hyphen-tolerant filter DSL routed
/// through the `argv` pre-pass — `--html` after the filter is the spelling that
/// pre-pass could most easily swallow.
#[test]
fn report_html_honours_its_filter_in_both_argument_orders() {
    let dir = fresh_config_dir("report-html-filter");
    let run = |args: &[&str]| {
        bin("report-html-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // `--no-daemon` is on `bin` now; repeating it here is a clap error, not a
    // harmless duplicate.
    ok(&["init", "Alpha"]);
    ok(&["init", "Beta"]);
    // A third, LIVE project with no tasks in it — D109 made `project:` in a
    // filter refuse a name the projects table has never heard of, so
    // "matches nothing" has to be demonstrated with a real, empty project
    // rather than a typo from here on.
    ok(&["init", "Gamma"]);
    ok(&["add", "alpha work", "project:Alpha"]);
    ok(&["add", "beta work", "project:Beta"]);

    let out_path = |name: &str| dir.join(name).to_string_lossy().to_string();
    let html = |name: &str, args: &[&str]| -> String {
        let p = out_path(name);
        let mut full = vec!["report"];
        full.extend_from_slice(args);
        full.extend_from_slice(&["--out", &p]);
        ok(&full);
        std::fs::read_to_string(&p).expect("the report was written")
    };

    let all = html("all.html", &["--html"]);
    assert!(
        all.contains("alpha work") && all.contains("beta work") && all.contains("Beta"),
        "the unfiltered page must still show everything"
    );

    // The empty filter is the sharpest case: a live project with no tasks in
    // it can only produce an empty page, so any Beta/Alpha content proves the
    // filter was dropped rather than merely mis-scoped.
    for (name, args) in [
        ("none-a.html", vec!["project:Gamma", "--html"]),
        ("none-b.html", vec!["--html", "project:Gamma"]),
    ] {
        let page = html(name, &args);
        // Compared as a bool, not `assert_ne!`: both sides are whole HTML
        // documents and the failure message would be two screenfuls of CSS.
        assert!(
            page != all,
            "{args:?}: the filtered page is byte-identical to the unfiltered one"
        );
        for leak in ["alpha work", "beta work"] {
            assert!(
                !page.contains(leak),
                "{args:?}: {leak:?} survived a filter that matches nothing"
            );
        }
    }

    // And a filter that DOES match must scope rather than empty the page — a fix
    // that simply dropped all data would pass every assertion above.
    for args in [
        vec!["project:Alpha", "--html"],
        vec!["--html", "project:Alpha"],
    ] {
        let page = html("alpha.html", &args);
        assert!(
            page.contains("alpha work"),
            "{args:?}: the matching task vanished"
        );
        assert!(
            !page.contains("beta work"),
            "{args:?}: an out-of-scope task survived"
        );
    }
}

/// The CLI's `report` asked for a hard-typed list of metrics standing right
/// next to `engine::SUMMARY_METRICS`, the constant whose entire job is to stop
/// exactly that. Adding a fifth metric to the engine would have left `tasqx
/// report` silently requesting four — the API and the MCP schema would offer it
/// and the CLI would never show it.
///
/// Deliberately NOT `assert_eq!(report_params()["metrics"], SUMMARY_METRICS)`:
/// once the CLI derives its list from the constant, both sides of that
/// comparison come from one place and it proves nothing. This drives the real
/// binary end to end and asserts the ENGINE ANSWERED with every metric the
/// constant publishes — so the CLI's request and the engine's output have to
/// agree, and neither is the test's own input.
#[test]
fn report_requests_every_metric_the_engine_publishes() {
    let dir = fresh_config_dir("report-metrics");
    // A task with an estimate and a closed timer, so no metric is structurally
    // absent for want of data to aggregate.
    let mk = |args: &[&str]| {
        let out = bin("report-metrics", &dir)
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    mk(&["add", "measured", "--estimate", "2h"]);
    mk(&["start", "1"]);
    mk(&["stop", "1"]);

    let out = mk(&["--json", "report"]);
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("report --json must emit JSON");
    let groups = v["groups"].as_array().expect("report must have groups");
    assert!(
        !groups.is_empty(),
        "the fixture task produced no group: {v}"
    );

    for m in tasqx_core::engine::SUMMARY_METRICS {
        for g in groups {
            assert!(
                g.get(m).is_some(),
                "`tasqx report` did not ask for the published metric {m:?}; group was {g}"
            );
        }
    }

    // The default grouping is the constant's first entry, not a second copy of
    // the word "project" typed into the CLI.
    let axis = tasqx_core::engine::SUMMARY_GROUP_BY[0];
    for g in groups {
        assert!(
            g.get(axis).is_some(),
            "report defaulted to an axis other than {axis:?}: {g}"
        );
    }
}
