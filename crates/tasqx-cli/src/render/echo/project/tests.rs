//! The project echoes.

use super::*;
use serde_json::json;

use crate::render::echo::imported::imported;
use crate::render::echo::test_support::unicode;
use crate::render::width;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// D126, amendment 7: a project is not a task, so no rail; its name leads.
#[test]
fn a_project_echo_draws_no_rail() {
    let ctx = unicode(80);
    for out in [
        project_created(
            &ctx,
            &json!({ "name": "research", "default": false, "current_default": "work" }),
        ),
        default_switched(&ctx, &json!({ "name": "research", "previous": "work" })),
        project_archived(
            &ctx,
            &json!({ "name": "research", "default_cleared": false, "open_tasks": 0 }),
        ),
        imported(
            &ctx,
            &json!({ "imported": 3, "projects_imported": 1, "docs_imported": 0 }),
        ),
    ] {
        assert!(!out.contains('▌'), "{out}");
    }
    assert!(imported(&ctx, &json!({ "imported": 1 })).contains("1 task · no memory docs"));
}

/// `pack` lays a record's facts too (a project is not a task, so no rail): a
/// line too long continues under the facts, cut nowhere.
#[test]
fn a_record_too_long_for_one_line_continues_under_itself() {
    let out = project_archived(
        &unicode(40),
        &json!({ "name": "prive.klussen", "default_cleared": true, "open_tasks": 12,
                 "open_overdue": 3 }),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.len() >= 4, "{out}");
    for l in &lines {
        assert!(width(l) <= 40, "{} cells: {l:?}", width(l));
    }
    // Wrapped at words where a clause is longer than the room, never cut.
    let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for piece in [
        "12 open tasks left in it, 3 overdue",
        "it was your default project",
        "tasqx use <project> sets another",
    ] {
        assert!(flat.contains(piece), "{piece} went: {out}");
    }
    assert!(lines[0].starts_with("prive.klussen   archived"), "{out}");
    let indent = " ".repeat(width("prive.klussen") + 3);
    assert!(lines[1..].iter().all(|l| l.starts_with(&indent)), "{out}");
}

/// D21 survives a long name: `init` keeps the command that moves the default.
#[test]
fn init_keeps_the_command_that_moves_the_default() {
    let name = "a-project-with-a-name-long-enough-to-crowd-the-line";
    let out = project_created(
        &unicode(40),
        &json!({ "name": name, "default": false, "current_default": "work" }),
    );
    let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains(&format!("tasqx use \"{name}\"")), "{out}");
}

/// D21: the copy must be TRUE. This line printed unconditionally, so it was
/// a lie on every `init` after the first — the user read "now your default
/// project" while the default had not moved (or, before the core fix, while
/// it had been silently stolen).
#[test]
fn project_created_only_claims_the_default_when_it_actually_became_it() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);

    let claimed = project_created(&ctx, &json!({ "name": "work", "default": true }));
    assert!(claimed.contains("work"));
    assert!(
        claimed.contains("default project"),
        "the first project really is the default; say so: {claimed:?}"
    );

    let not_claimed = project_created(&ctx, &json!({ "name": "prive.klussen", "default": false }));
    assert!(not_claimed.contains("prive.klussen"));
    assert!(
        !not_claimed.contains("default project"),
        "claimed the default when it did not become it: {not_claimed:?}"
    );
    // And it must point at the verb that would do it, so the user is not
    // left guessing (this is the whole complaint).
    assert!(
        not_claimed.contains("use"),
        "must name the way to switch: {not_claimed:?}"
    );
}

/// #229 item 13: `init " padded "` mints a project whose own printed
/// re-selection command cannot be typed — `tasqx use  padded ` reads as
/// `use`, a bare argument `padded`, and two stray tokens the shell drops,
/// which is not the name the store actually holds. `project.create`'s
/// D36 rule (`req_str_value`) is that a name's padding survives verbatim
/// — the fix belongs in the PRINTED hint, quoted the way `filter::quote`
/// already quotes a project name inside a composed filter, not in a
/// trim at the write door that would fight the store-import round trip
/// D36 exists to keep byte-identical.
#[test]
fn a_padded_project_names_own_re_selection_hint_is_typeable() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = project_created(
        &ctx,
        &json!({ "name": " padded ", "default": false, "current_default": "work" }),
    );
    assert!(
        out.contains("\" padded \"") || out.contains("' padded '"),
        "the printed `tasqx use` hint must quote a name a bare shell word \
             cannot carry: {out:?}"
    );
}

/// The default is state; a switch must show both sides of it.
#[test]
fn default_switched_names_the_new_default_and_the_old_one() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = default_switched(
        &ctx,
        &json!({ "name": "work", "previous": "prive.klussen" }),
    );
    assert!(out.contains("work"), "missing the new default: {out:?}");
    assert!(
        out.contains("prive.klussen"),
        "missing the previous default: {out:?}"
    );

    // First-ever switch has no previous — no dangling "was" clause.
    let fresh = default_switched(&ctx, &json!({ "name": "work", "previous": null }));
    assert!(fresh.contains("work"));
    assert!(
        !fresh.contains("was"),
        "invented a previous default: {fresh:?}"
    );
}

/// D345: a project echo is one line, the name and then what happened to it,
/// on a terminal and in a pipe alike; two lines read as two unrelated ones.
#[test]
fn a_project_echo_is_one_line_led_by_the_name() {
    let plain = Ctx::new(theme::default_theme(), Caps::PLAIN);
    for ctx in [&plain, &unicode(80)] {
        assert_eq!(
            project_created(ctx, &json!({ "name": "work", "default": true })),
            "work   created, now your default project\n"
        );
        assert_eq!(
            project_created(
                ctx,
                &json!({ "name": "other", "default": false, "current_default": "work" }),
            ),
            "other   created, default stays work   tasqx use \"other\"\n"
        );
        assert_eq!(
            default_switched(ctx, &json!({ "name": "work", "previous": "other" })),
            "work   now the default   was other   a bare tasqx add lands here\n"
        );
        let archived = project_archived(
            ctx,
            &json!({ "name": "work", "default_cleared": false, "open_tasks": 0 }),
        );
        assert_eq!(archived, "work   archived   default unchanged\n");
        let back = project_unarchived(ctx, &json!({ "name": "work", "open_tasks": 0 }));
        assert_eq!(back, "work   unarchived\n");
    }
}

/// D345: a name too wide to lead a line on a narrow terminal keeps a line of
/// its own, so what happened still has room beside nothing.
#[test]
fn a_name_too_wide_to_lead_keeps_its_own_line() {
    let name = "a-project-with-a-name-long-enough-to-crowd-the-line";
    let out = project_created(&unicode(40), &json!({ "name": name, "default": true }));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], name, "{out}");
    assert!(lines[1].starts_with("created, now your default"), "{out}");
}

/// Task #274: the desktop's words, wrapped whole on a narrow terminal.
#[test]
fn unarchiving_says_the_open_tasks_count_again() {
    let of = |n: i64, cols| {
        let out = project_unarchived(&unicode(cols), &json!({ "name": "work", "open_tasks": n }));
        assert!(out.lines().all(|l| width(l) <= cols), "{out}");
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    for cols in [100, 56] {
        let one = "its 1 open task counts again in the working list, as its date allows";
        assert!(of(1, cols).contains(one), "{}", of(1, cols));
        let more = "its 5 open tasks count again in the working list, as their dates allow";
        assert!(of(5, cols).contains(more), "{}", of(5, cols));
    }
}

/// #293: the `list` command a line names must select that project, so a name
/// the filter language or the shell would split is quoted for both. A plain
/// name stays bare.
#[test]
fn the_list_command_an_archive_names_selects_that_project() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    for (name, command) in [
        ("work", "tasqx list project:work"),
        ("two words", r#"tasqx list 'project:"two words"'"#),
        (r#"a "b""#, r#"tasqx list 'project:"a \"b\""'"#),
    ] {
        let result = json!({ "name": name, "open_tasks": 1 });
        for out in [
            project_archived(&ctx, &result),
            project_unarchived(&ctx, &result),
        ] {
            assert!(out.contains(command), "{command}: {out}");
        }
    }
}
