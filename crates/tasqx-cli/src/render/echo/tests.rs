//! Unit guards for the write-echo card (D126): the rules every echo keeps. The
//! end-to-end half, which needs the real binary and a terminal, is
//! `tests/write_echoes.rs`.

use serde_json::{json, Value};

use crate::render::echo::imported::imported;
use crate::render::echo::lifecycle::{added, done, started, stopped};
use crate::render::echo::links::{annotated, annotation_removed, dep_changed, tag_changed, Change};
use crate::render::echo::modified::{modified, status_changed};
use crate::render::echo::notes::{checks_note, export_note};
use crate::render::echo::project::{default_switched, project_archived, project_created};
use crate::render::echo::test_support::{bold_runs, no_color, now, plain, set, task, unicode};
use crate::render::echo::undone::undone;
use crate::render::echo::Titles;
use crate::render::width;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// D126, amendment 1: `▶`/`⊘` live in the rail column, at the start of a
/// line, and nowhere else; everything else starts on `▌`.
#[test]
fn only_the_rail_column_carries_a_state_glyph() {
    let ctx = unicode(100);
    let mut running = task();
    running["status"] = json!("active");
    let mut blocked = task();
    blocked["blocked"] = json!(true);
    blocked["unmet_blockers"] = json!([{ "short_id": 7, "title": "the blocker" }]);
    let titles: Titles = [(52, "waits".to_string()), (49, "stopped one".to_string())]
        .into_iter()
        .collect();
    let outs = [
        started(
            &ctx,
            &json!({ "short_id": 50, "auto_stopped": [{ "short_id": 49, "tracked": "PT5M" }] }),
            &running,
            &titles,
            now(),
        ),
        status_changed(
            &ctx,
            "reopened",
            &json!({ "blocked": [52] }),
            &task(),
            &titles,
            now(),
        ),
        dep_changed(
            &ctx,
            &json!({ "inserted": true }),
            &blocked,
            Change::Added,
            "7",
            now(),
        ),
        stopped(
            &ctx,
            &json!({ "interval": "PT5M", "tracked": "PT5M" }),
            &task(),
            now(),
        ),
    ];
    assert!(
        outs[0].lines().nth(1).unwrap().starts_with('▶'),
        "{}",
        outs[0]
    );
    assert!(
        outs[1].lines().any(|l| l.starts_with("⊘ #52")),
        "{}",
        outs[1]
    );
    assert!(
        outs[2].lines().nth(1).unwrap().starts_with('⊘'),
        "{}",
        outs[2]
    );
    assert!(
        outs[3].lines().nth(1).unwrap().starts_with('▌'),
        "{}",
        outs[3]
    );
    for out in &outs {
        for l in out.lines() {
            for g in ['▶', '⊘'] {
                if let Some(i) = l.find(g) {
                    assert_eq!(i, 0, "{g} away from the rail: {l:?}");
                }
            }
            assert!(
                l.starts_with('▌')
                    || l.starts_with('▶')
                    || l.starts_with('⊘')
                    || l.starts_with("  #"),
                "a line off the rail: {l:?}"
            );
        }
    }
}

/// D126, amendment 2: on the second line, bold is the outcome and what the
/// write changed. `list`'s context never is, bar a late deadline and the
/// top urgency band, which carry their own weight.
#[test]
fn bold_on_the_second_line_is_the_outcome_and_the_change() {
    let ctx = no_color(120);
    let mut t = task();
    t["urgency"] = json!(4.0);
    t["due"] = json!("2026-09-20T00:00:00Z");
    let line2 = |out: String| out.lines().nth(1).unwrap().to_string();

    let a = line2(added(&ctx, &t, now()));
    assert_eq!(bold_runs(&a), ["added"], "{a:?}");

    let m = line2(modified(&ctx, &t, &set(&[("due", json!("x"))]), &[], now()));
    assert_eq!(bold_runs(&m), ["modified", "due 20 Sep"], "{m:?}");

    // The tags the command named are bold inside the whole set, so `tag` says
    // which tags it added rather than redrawing the set unmarked. A tag the
    // task already had and the command named again is bold on a write that
    // changed nothing — the same residue `modify` carries for a field set to
    // the value it already had (D126 b), and the reason `tag.add`'s own answer
    // (the whole set) is still not what picks the bold.
    let tg = line2(tag_changed(
        &ctx,
        &json!({}),
        &t,
        Change::Added,
        &["urgent".into()],
        now(),
    ));
    assert_eq!(bold_runs(&tg), ["tagged", "+urgent"], "{tg:?}");

    let st = line2(stopped(
        &ctx,
        &json!({ "interval": "PT5M", "tracked": "PT2H" }),
        &t,
        now(),
    ));
    assert_eq!(
        bold_runs(&st),
        ["stopped after 5m", "tracked 2h of 4h"],
        "{st:?}"
    );

    let mut running = t.clone();
    running["status"] = json!("active");
    let again = line2(started(
        &ctx,
        &json!({ "already_running": true, "interval_started": "2026-09-11T09:00:00Z" }),
        &running,
        &Titles::new(),
        now(),
    ));
    assert!(bold_runs(&again).is_empty(), "nothing changed: {again:?}");
}

/// Every echo, painted with `ctx`, from a fixture that is neither late nor in
/// the top urgency band, so the only bold a line may carry is the write's.
/// Each entry names the bold runs its lines after the first may carry.
fn every_echo(ctx: &Ctx) -> Vec<(&'static str, String, Vec<&'static str>)> {
    let n = now();
    let mut t = task();
    t["urgency"] = json!(4.0);
    t["due"] = json!("2026-09-20T00:00:00Z");
    t["tags"] = json!(["bug"]);
    let mut running = t.clone();
    running["status"] = json!("active");
    let mut blocked = t.clone();
    blocked["blocked"] = json!(true);
    blocked["unmet_blockers"] = json!([{ "short_id": 7, "title": "the blocker" }]);
    let mut closed = t.clone();
    closed["status"] = json!("done");
    let titles: Titles = [(49, "stopped one".to_string()), (52, "waits".to_string())]
        .into_iter()
        .collect();
    let undo = |op: &str, restored: Value| json!({ "reverted": { "op": op }, "short_id": 50, "restored": restored });
    vec![
        ("add", added(ctx, &t, n), vec!["added"]),
        (
            "start",
            started(
                ctx,
                &json!({ "auto_stopped": [{ "short_id": 49, "tracked": "PT5M" }] }),
                &running,
                &titles,
                n,
            ),
            vec!["started"],
        ),
        (
            "start again",
            started(
                ctx,
                &json!({ "already_running": true, "interval_started": "2026-09-11T09:00:00Z" }),
                &running,
                &titles,
                n,
            ),
            vec![],
        ),
        (
            "stop",
            stopped(
                ctx,
                &json!({ "interval": "PT5M", "tracked": "PT2H" }),
                &t,
                n,
            ),
            vec!["stopped after 5m", "tracked 2h of 4h"],
        ),
        (
            "done",
            done(
                ctx,
                &json!({ "tracked": "PT1H", "estimate": "PT4H", "unblocked": [52],
                         "completed": "2026-09-11T11:30:00Z" }),
                &closed,
                &titles,
                n,
            ),
            vec!["done today"],
        ),
        (
            "cancel",
            status_changed(
                ctx,
                "cancelled",
                &json!({ "unblocked": [52] }),
                &closed,
                &titles,
                n,
            ),
            vec!["cancelled"],
        ),
        (
            "reopen",
            status_changed(ctx, "reopened", &json!({ "blocked": [52] }), &t, &titles, n),
            vec!["reopened"],
        ),
        (
            "modify",
            modified(ctx, &t, &set(&[("due", json!("x"))]), &[], n),
            vec!["modified", "due 20 Sep"],
        ),
        (
            "tag (the tags the command named)",
            tag_changed(ctx, &json!({}), &t, Change::Added, &["bug".into()], n),
            vec!["tagged", "+bug"],
        ),
        (
            "untag",
            tag_changed(
                ctx,
                &json!({ "removed": ["bug"] }),
                &t,
                Change::Removed,
                &[],
                n,
            ),
            vec!["untagged", "+bug"],
        ),
        (
            "dep",
            dep_changed(
                ctx,
                &json!({ "inserted": true }),
                &blocked,
                Change::Added,
                "7",
                n,
            ),
            vec!["blocked by #7"],
        ),
        (
            "dep again",
            dep_changed(
                ctx,
                &json!({ "inserted": false }),
                &blocked,
                Change::Added,
                "7",
                n,
            ),
            vec![],
        ),
        (
            "undep, still blocked",
            dep_changed(
                ctx,
                &json!({ "blocked": true }),
                &blocked,
                Change::Removed,
                "1",
                n,
            ),
            vec!["no longer waits on #1"],
        ),
        (
            "annotate",
            annotated(
                ctx,
                &json!({ "annotation": { "body": "a note" } }),
                &t,
                n,
                "annotated",
            ),
            vec!["annotated"],
        ),
        (
            "unannotate",
            annotation_removed(ctx, &t, n),
            vec!["note removed"],
        ),
        (
            "undo stop",
            undone(
                ctx,
                &undo(
                    "stop",
                    json!({ "interval_started": "2026-09-11T09:00:00Z" }),
                ),
                &running,
                &Titles::new(),
                n,
            ),
            vec!["undid stop"],
        ),
        (
            "undo untag",
            undone(
                ctx,
                &undo("tag.remove", json!({ "tags": ["bug"] })),
                &t,
                &Titles::new(),
                n,
            ),
            vec!["undid untag", "+bug"],
        ),
        (
            "init",
            project_created(
                ctx,
                &json!({ "name": "r", "default": false, "current_default": "w" }),
            ),
            vec!["created"],
        ),
        (
            "use",
            default_switched(ctx, &json!({ "name": "r", "previous": "w" })),
            vec!["now the default"],
        ),
        (
            "archive",
            project_archived(
                ctx,
                &json!({ "name": "r", "default_cleared": false, "open_tasks": 2 }),
            ),
            vec!["archived"],
        ),
        (
            "archive, default cleared",
            project_archived(ctx, &json!({ "name": "r", "default_cleared": true })),
            vec!["archived", "it was your default project"],
        ),
        (
            "import",
            imported(
                ctx,
                &json!({ "imported": 3, "projects_imported": 1, "docs_imported": 0 }),
            ),
            vec!["imported"],
        ),
    ]
}

/// D126 (b), review round 1: on every line but the title, bold is the outcome
/// and what the write changed, under NO_COLOR and in `mono`, where roles carry
/// bold of their own (`danger`, `accent`, `timer.active`). `still blocked by`
/// was bold because `danger` is; `blocked again`, `unblocked` and a moved
/// task's `stopped after` were bold in mono; `tag` bolded a tag the task
/// already had; `done` bolded a total it could not know it had changed.
#[test]
fn bold_is_only_the_outcome_and_the_change_on_every_echo() {
    let mono = Ctx::new(
        theme::builtin("mono").expect("mono is built in"),
        Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    )
    .with_cols(160);
    let mut wrong = Vec::new();
    for (label, ctx) in [("NO_COLOR", no_color(160)), ("mono", mono)] {
        for (name, out, want) in every_echo(&ctx) {
            // The first line is the title; a project's name leads its one line
            // instead (D345), and `import` has neither.
            let project = ["init", "use", "archive"]
                .iter()
                .any(|p| name.starts_with(p));
            let got: Vec<String> = if project {
                out.lines().flat_map(bold_runs).skip(1).collect()
            } else {
                let skip = usize::from(name != "import");
                out.lines().skip(skip).flat_map(bold_runs).collect()
            };
            if got != want {
                wrong.push(format!("{label} {name}: bold {got:?}, want {want:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// D126: the path without Unicode prints the program's own glyphs in ASCII.
/// It printed `·` and `—`, and only `modify` was checked.
#[test]
fn without_unicode_every_echo_is_ascii() {
    let legacy = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::Ansi16,
            ansi: true,
            unicode: false,
        },
    )
    .with_cols(160);
    for ctx in [plain(160), legacy] {
        for (name, out, _) in every_echo(&ctx) {
            let text: String = out
                .split('\u{1b}')
                .enumerate()
                .map(|(i, s)| {
                    if i == 0 {
                        s
                    } else {
                        s.split_once('m').map_or(s, |(_, r)| r)
                    }
                })
                .collect();
            assert!(text.is_ascii(), "{name} is not ASCII:\n{text}");
        }
    }
    assert!(checks_note("1 open; x", 200, false).unwrap().is_ascii());
    assert!(export_note(2, 200, false).is_ascii());
}

/// A terminal that cannot draw Unicode (a legacy Windows console, colour and
/// no VT glyphs) is still a terminal with a width: the card fits it. The path
/// used to be chosen by "no Unicode", which sent it the unfitted pipe layout.
#[test]
fn a_terminal_without_unicode_still_fits_the_card() {
    let legacy = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::Ansi16,
            ansi: true,
            unicode: false,
        },
    )
    .with_cols(40);
    for (name, out, _) in every_echo(&legacy) {
        for l in out.lines() {
            let shown: String = l
                .split('\u{1b}')
                .enumerate()
                .map(|(i, s)| {
                    if i == 0 {
                        s
                    } else {
                        s.split_once('m').map_or(s, |(_, r)| r)
                    }
                })
                .collect();
            assert!(
                width(&shown) <= 40,
                "{name}: {} cells: {shown:?}",
                width(&shown)
            );
        }
    }
}
