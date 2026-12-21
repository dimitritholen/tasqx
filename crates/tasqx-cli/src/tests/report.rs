//! `tasqx report`: its arguments and what reaches the engine.

use clap::Parser;
use serde_json::json;

use crate::backend::Backend;
use crate::command::{Cli, Command, Report};
use crate::tests::add_of;
use crate::theme::Ctx;
use crate::verbs::{report_params, run_report, ReportArgs};
use crate::{now_ts, theme};

/// The CLI kept its own copy of the group_by allowlist while the MCP schema
/// rendered from `engine::SUMMARY_GROUP_BY`. Adding a fourth axis would have
/// made the API accept it and the CLI silently treat it as a filter token,
/// so `tasqx report <new-axis>` would group by project and say nothing.
#[test]
fn the_cli_group_by_keywords_come_from_the_engine() {
    for axis in tasqx_core::engine::SUMMARY_GROUP_BY {
        let p = report_params(&[axis.to_string()], false, None, None, now_ts()).unwrap();
        assert_eq!(
            p["group_by"], axis,
            "{axis} must be read as a grouping, not a filter"
        );
        assert!(
            p.get("filter").is_none(),
            "{axis} must not also land in the filter"
        );
    }
    // A word that is not an axis stays a filter token. `+api` is a *valid*
    // one, so this still holds now that unknown tokens are rejected (D27):
    // routing to the filter is this test's business, whether the filter
    // then accepts the token is the filter's.
    let p = report_params(&["+api".to_string()], false, None, None, now_ts()).unwrap();
    assert_eq!(p["group_by"], tasqx_core::engine::SUMMARY_GROUP_BY[0]);
    assert_eq!(p["filter"], "+api");
}

/// D210: a bare word is a title term, so an axis name past the first word
/// (`report project priority`, `report status project`) must be refused
/// with the `title:` spelling rather than silently narrowing to titles.
#[test]
fn a_second_axis_word_is_refused_not_read_as_a_title_term() {
    for args in [
        ["project", "priority"],
        ["status", "project"],
        ["+api", "status"],
    ] {
        let args = args.map(String::from);
        let err = report_params(&args, false, None, None, now_ts())
            .err()
            .unwrap_or_else(|| panic!("{args:?} must be refused"));
        assert!(
            err.message.contains("title:"),
            "{args:?}: must name title: {}",
            err.message
        );
    }
    // Spelled as a title term it is fine, and so is a non-axis word.
    for args in [["project", "title:priority"], ["project", "weekly"]] {
        let args = args.map(String::from);
        assert!(report_params(&args, false, None, None, now_ts()).is_ok());
    }
}

/// Finding #11 (audit-2026-09): `tasqx report tags` fell through to the
/// filter parser and answered with the filter DSL's whole error, which
/// never mentions grouping at all — leaving the reader unsure whether
/// tag-grouping exists and was mistyped, or does not exist. A bare word
/// with no filter sigil that is not a valid axis must be diagnosed AS a
/// group_by, naming the three real values.
#[test]
fn an_unrecognised_bare_group_by_names_itself_not_the_filter_grammar() {
    for bad in ["tags", "assignee"] {
        let err = report_params(&[bad.to_string()], false, None, None, now_ts())
            .err()
            .unwrap_or_else(|| panic!("{bad:?} must be refused"));
        assert!(
            err.message.contains("group_by"),
            "{bad:?}: must name group_by, not the filter grammar: {}",
            err.message
        );
        for axis in tasqx_core::engine::SUMMARY_GROUP_BY {
            assert!(
                err.message.contains(axis),
                "{bad:?}: must list {axis}: {}",
                err.message
            );
        }
    }
    // A token that LOOKS like filter syntax (has a sigil/colon) must still
    // reach the filter parser — this is not blanket rejection of every
    // unrecognised first word.
    let p = report_params(&["project:x".to_string()], false, None, None, now_ts()).unwrap();
    assert_eq!(p["filter"], "project:x");
}

// ---- report scope (DESIGN.md §12-D24) -----------------------------------

/// D24 rule 1 has to survive the CLI→core hop. `--all` is the only escape
/// from the exclude-cancelled default, so if the flag parses but never
/// reaches `report.summary` as `all: true` the user has no way to see
/// abandoned work at all — and the failure is silent, since a report that
/// quietly omits rows still looks like a perfectly good report.
#[test]
fn report_all_flag_reaches_core_as_all_true() {
    assert_eq!(
        report_params(&[], true, None, None, now_ts()).unwrap()["all"],
        json!(true)
    );
    // Absent by default: core's `all` defaults to false, and sending an
    // explicit `false` would be the same thing said twice.
    assert!(report_params(&[], false, None, None, now_ts())
        .unwrap()
        .get("all")
        .is_none());
}

/// The group_by-then-filter split is positional and easy to break; `--all`
/// is a flag and must compose with both halves rather than displacing them.
#[test]
fn report_all_composes_with_group_by_and_filter() {
    let p = report_params(
        &["status".to_string(), "project:x".to_string()],
        true,
        None,
        None,
        now_ts(),
    )
    .unwrap();
    assert_eq!(p["group_by"], "status");
    assert_eq!(p["filter"], "project:x");
    assert_eq!(p["all"], json!(true));
}

#[test]
fn report_all_flag_parses() {
    match add_of(&["tasqx", "report", "--all"]) {
        Command::Report(Report { all, .. }) => assert!(all),
        _ => panic!("expected a report command"),
    }
    match add_of(&["tasqx", "report"]) {
        Command::Report(Report { all, .. }) => assert!(!all, "default is the D24 exclusion"),
        _ => panic!("expected a report command"),
    }
}

/// D212: the page has a period and a search index, so `--since`/`--until`
/// set its window, `--all` puts cancelled work in the index, and
/// `--outcomes` names a section the page always carries. Each used to be
/// refused alongside `--html` (#1105, F1105-2).
#[test]
fn report_html_accepts_the_window_all_and_outcomes() {
    for extra in [
        &["--since", "-14d"][..],
        &["--until", "2026-10-01"][..],
        &["--all"][..],
        &["--outcomes"][..],
        &["--with-notes"][..],
    ] {
        let mut argv = vec!["tasqx", "report", "--html"];
        argv.extend_from_slice(extra);
        assert!(Cli::try_parse_from(&argv).is_ok(), "{argv:?} was refused");
    }
}

/// D212: `--metrics` picks terminal columns, and the page has none to pick;
/// accepted, it would be ignored, which is the silent no-op F1105-9 found.
#[test]
fn report_html_refuses_metrics_and_notes_need_the_page() {
    assert!(Cli::try_parse_from(["tasqx", "report", "--html", "--metrics", "tokens_in"]).is_err());
    assert!(Cli::try_parse_from(["tasqx", "report", "--with-notes"]).is_err());
}

/// The two `report_params` tests above cover disjoint halves — clap parses
/// `--all` into the struct, and `report_params` turns a `true` into
/// `all: true` — but nothing exercised the JOIN between them. `run_report`
/// is the only place the parsed flag is handed to `report_params`, and
/// severing it there (`report_params(&args, false)`) left the entire suite
/// green. This drives the real seam end-to-end against a live engine, so the
/// one escape hatch from D24 cannot be silently disconnected.
#[test]
fn run_report_all_flag_reaches_the_engine_end_to_end() {
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);
    // One open task, one cancelled: the total is 1 under D24's default and 2
    // only if `--all` survives the whole path.
    let count = |all: bool| -> i64 {
        let e = tasqx_core::Engine::open_in_memory().unwrap();
        e.project_create(&json!({ "name": "P" })).unwrap(); // D23
        for title in ["live", "abandoned"] {
            e.task_add(&json!({ "title": title, "project": "P" }))
                .unwrap();
        }
        e.task_cancel(&json!({ "ref": "2" })).unwrap();
        let mut be = Backend::Local(e);
        let (result, _) = run_report(
            &mut be,
            &ctx,
            ReportArgs {
                all,
                ..ReportArgs::default()
            },
        )
        .expect("report ran");
        result["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["count"].as_i64().unwrap())
            .sum()
    };

    assert_eq!(
        count(false),
        1,
        "the default must leave the cancelled task out"
    );
    assert_eq!(
        count(true),
        2,
        "--all must reach the engine and bring it back"
    );
}
