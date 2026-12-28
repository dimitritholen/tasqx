//! `modify` names what it set.

use super::*;
use serde_json::{json, Value};

use crate::render::echo::test_support::{bold_runs, no_color, now, plain, set, task, unicode};
use crate::render::width;

/// D126, review round 3: a `modify` that changed only the title said
/// `modified` and nothing else on a terminal. The new title is line 1, but
/// line 1's title is bold on EVERY echo — its own role — so nothing on the
/// card marked which field had moved. `renamed` is that mark; the title
/// itself is not repeated (rule 11).
#[test]
fn a_title_only_modify_says_which_field_moved() {
    let mut t = task();
    t["title"] = json!("Renew the TLS certificate");
    let out = modified(
        &unicode(100),
        &t,
        &set(&[("title", json!("Renew the TLS certificate"))]),
        &[],
        now(),
    );
    let line = out.lines().nth(1).expect("a second line");
    assert!(line.contains("renamed"), "{out}");
    // Once, not twice: the title is line 1 and is not repeated below it.
    assert_eq!(
        out.matches("Renew the TLS certificate").count(),
        1,
        "the title was said twice: {out}"
    );
    // And it is the bold, so the mark survives NO_COLOR.
    let no = modified(
        &no_color(100),
        &t,
        &set(&[("title", json!("Renew the TLS certificate"))]),
        &[],
        now(),
    );
    let line2 = no.lines().nth(1).expect("a second line");
    assert_eq!(bold_runs(line2), ["modified", "renamed"], "{no:?}");
}

/// Plain has no bold, so it has to say in words what `modify` set; the old
/// echo listed `due <- … / priority <- M` and the first D126 plain line did
/// not say which of its facts were the change.
#[test]
fn plain_modify_names_what_it_set() {
    let out = modified(
        &plain(100),
        &task(),
        &set(&[("due", json!("x")), ("priority", json!("H"))]),
        &["urgent".to_string()],
        now(),
    );
    let l = out.lines().nth(1).unwrap();
    assert!(
        l.starts_with("modified   set priority H, due tomorrow 17:00, tags +bug +urgent"),
        "{out}"
    );
}

/// `rev` is what `--expected-rev` needs (#188), so a narrow terminal keeps it
/// and lets `list`'s context go first.
#[test]
fn modify_keeps_rev_on_a_narrow_terminal() {
    let out = modified(
        &unicode(44),
        &task(),
        &set(&[("due", json!("x"))]),
        &[],
        now(),
    );
    assert!(out.lines().nth(1).unwrap().contains("rev 3"), "{out}");
    for l in out.lines() {
        assert!(width(l) <= 44, "{} cells: {l:?}", width(l));
    }
}

/// Off a terminal `modify` names every change in words, a new title and a
/// cleared field included: it printed `modified   H 17.2 …` for a new title,
/// and `set remind cleared` for a clear.
#[test]
fn plain_modify_names_a_new_title_and_a_cleared_field() {
    let retitled = modified(
        &plain(100),
        &task(),
        &set(&[("title", json!("x"))]),
        &[],
        now(),
    );
    assert!(
        retitled
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("modified   set title"),
        "{retitled}"
    );
    let cleared = modified(
        &plain(100),
        &task(),
        &set(&[("remind", Value::Null)]),
        &[],
        now(),
    );
    let l = cleared.lines().nth(1).unwrap();
    assert!(l.starts_with("modified   cleared remind"), "{cleared}");
    assert!(!l.contains("set"), "{cleared}");
}

/// Rule 3 on `modify`'s reminder: an absolute reminder is a day, not the
/// stored instant (`remind 2026-09-12T00:00:00Z`).
#[test]
fn modify_spells_an_absolute_reminder_as_a_day() {
    let mut t = task();
    t["remind"] = json!("2026-09-12T09:00:00Z");
    for ctx in [unicode(120), plain(120)] {
        let out = modified(&ctx, &t, &set(&[("remind", json!("x"))]), &[], now());
        assert!(out.contains("remind tomorrow 09:00"), "{out}");
        assert!(!out.contains("2026-"), "{out}");
    }
    t["remind"] = json!("-1h");
    let out = modified(
        &unicode(120),
        &t,
        &set(&[("remind", json!("x"))]),
        &[],
        now(),
    );
    assert!(
        out.contains("remind -1h"),
        "an offset stays an offset: {out}"
    );
}

/// The title under `was`, its lines put together again.
fn unwrapped(out: &str) -> String {
    out.lines().map(|line| &line[7..]).collect()
}

/// D385: the replaced title is what the user types back, so a narrow terminal
/// wraps it and cuts nothing.
#[test]
fn the_replaced_title_wraps_and_is_never_cut() {
    let old = "Call the customer about the offer that was sent in the second week of May";
    let result = json!({ "previous_title": old });
    let out = replaced_title(&no_color(44), &result, &task());
    assert!(out.starts_with("  was  Call the customer"), "{out}");
    assert!(out.lines().count() > 1, "{out}");
    for line in out.lines() {
        assert!(width(line) <= 44, "{} cells: {line:?}", width(line));
    }
    assert_eq!(unwrapped(&out), old);

    let spaced = "Call  the customer   about the offer    that was sent  in May";
    let result = json!({ "previous_title": spaced });
    for cols in 24..44 {
        let out = replaced_title(&no_color(cols), &result, &task());
        assert_eq!(unwrapped(&out), spaced, "{cols} columns");
    }

    let same = json!({ "previous_title": task()["title"] });
    assert_eq!(replaced_title(&plain(100), &same, &task()), "");
}
