//! Tags, checks, dependencies and notes.

use super::*;
use serde_json::json;

use crate::render::echo::test_support::{now, plain, task, unicode};
use crate::render::width;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// The user's own words wrap and are never cut, and a pipe gets them whole.
#[test]
fn an_annotation_wraps_under_itself_and_keeps_every_word() {
    let note = "word ".repeat(30).trim().to_string();
    let result = json!({ "short_id": 50, "annotation": { "body": note } });
    let out = annotated(&unicode(40), &result, &task(), now(), "annotated");
    assert_eq!(out.matches("word").count(), 30, "{out}");
    for l in out.lines() {
        assert!(width(l) <= 40, "{} cells: {l:?}", width(l));
        assert!(l.starts_with('▌'), "off the rail: {l:?}");
    }
    let piped = annotated(&plain(40), &result, &task(), now(), "annotated");
    assert_eq!(piped.lines().count(), 2, "a pipe has no width: {piped}");
}

/// D126, amendment 8: an undep that leaves a blocker names it, in the rail
/// and on the line, and never calls the task free.
#[test]
fn an_undep_that_leaves_a_blocker_names_it() {
    let ctx = unicode(100);
    let mut t = task();
    t["blocked"] = json!(true);
    t["unmet_blockers"] = json!([{ "short_id": 2, "title": "Review the draft" }]);
    let out = dep_changed(
        &ctx,
        &json!({ "blocked": true }),
        &t,
        Change::Removed,
        "1",
        now(),
    );
    let l = out.lines().nth(1).unwrap();
    assert!(l.starts_with('⊘'), "{out}");
    assert!(l.contains("no longer waits on #1"), "{out}");
    assert!(
        l.contains("still blocked by #2 · Review the draft"),
        "{out}"
    );
    assert!(!out.contains("unblocked") && !out.contains("free"), "{out}");
}

/// D126 (h): `⊘ still blocked by #N · <title>`, at 60 columns with a long
/// title: the title is cut with an ellipsis, the way a moved task's title is,
/// and not dropped whole.
#[test]
fn a_blockers_title_is_cut_not_dropped() {
    let long = "Write the migration guide for the SDK and every language binding it ships";
    let mut t = task();
    t["blocked"] = json!(true);
    t["unmet_blockers"] = json!([{ "short_id": 53, "title": long }]);
    let undep = dep_changed(
        &unicode(60),
        &json!({ "blocked": true }),
        &t,
        Change::Removed,
        "51",
        now(),
    );
    let dep = dep_changed(
        &unicode(60),
        &json!({ "inserted": true }),
        &t,
        Change::Added,
        "53",
        now(),
    );
    for out in [&undep, &dep] {
        let l = out.lines().nth(1).unwrap();
        assert!(l.contains("blocked by #53 · Write the"), "{out}");
        assert!(l.contains('…'), "cut, with an ellipsis: {out}");
        for l in out.lines() {
            assert!(width(l) <= 60, "{} cells: {l:?}", width(l));
        }
    }
}

/// The line a removal prints must name the tag that went. Rendering only
/// `tags` — the set that REMAINS — produces `#1 tags: +release` for a real
/// removal and the same string for a call that removed nothing, which is
/// the whole failure `dep_result` above was written to avoid, one noun over.
#[test]
fn an_untag_line_names_what_went_and_what_remains() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({ "short_id": 1, "tags": ["release"], "removed": ["api"] });
    let out = tag_changed(
        &ctx,
        &result,
        &result,
        Change::Removed,
        &["api".to_string()],
        crate::clock::now(),
    );
    assert!(out.contains("untagged"), "{out:?}");
    assert!(out.contains("+api"), "the removed tag must appear: {out:?}");
    assert!(
        out.contains("+release"),
        "the remaining set must appear: {out:?}"
    );
}

/// The addition half, and the empty case. `tag.add` returns no `removed`
/// key, so the changed set comes from the request there. A task left with
/// no tags used to print `tags: (none)` so the label was not followed by a
/// blank; D126 has no label to leave blank, and a zero is not a fact, so
/// the line names what went and stops.
#[test]
fn a_tag_line_names_the_added_tag_and_an_empty_set_says_so() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now = crate::clock::now();
    let added = json!({ "short_id": 7, "tags": ["api", "release"] });
    let out = tag_changed(
        &ctx,
        &added,
        &added,
        Change::Added,
        &["api".to_string()],
        now,
    );
    assert!(out.contains("#7") && out.contains("tagged"), "{out:?}");
    assert!(out.contains("+api") && out.contains("+release"), "{out:?}");
    assert!(!out.contains("untagged"), "the verb must not flip: {out:?}");

    let emptied = json!({ "short_id": 7, "tags": [], "removed": ["api"] });
    let out = tag_changed(
        &ctx,
        &emptied,
        &emptied,
        Change::Removed,
        &["api".to_string()],
        now,
    );
    assert!(out.contains("untagged   +api"), "{out:?}");
    assert!(
        !out.contains("(none)") && !out.contains("tags:"),
        "no label left blank and no placeholder: {out:?}"
    );
}

/// A tag is untrusted text: it comes from argv, from `store.import` and from
/// an MCP client, and this line goes straight to a terminal. Every other
/// renderer in this file runs its values through `san` for that reason.
#[test]
fn tag_result_sanitizes_control_bytes_in_a_tag_name() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "short_id": 1,
        "tags": ["]0;evilsafe"],
        "removed": ["[2Jgone"],
    });
    let out = tag_changed(
        &ctx,
        &result,
        &result,
        Change::Removed,
        &[],
        crate::clock::now(),
    );
    assert!(
        !out.contains(''),
        "escape byte reached the terminal: {out:?}"
    );
    assert!(
        !out.contains(''),
        "bell byte reached the terminal: {out:?}"
    );
}

/// #1124: `check add` / `check set` answer with the one criterion they touched
/// and the tally, not the whole task's card.
#[test]
fn a_check_write_echoes_the_one_check_and_the_tally() {
    let mut t = task();
    t["checks"] = json!([
        { "id": "a", "body": "first", "state": "passed", "evidence": "proof" },
        { "id": "b", "body": "second one", "state": "failed", "evidence": null },
        { "id": "c", "body": "third", "state": "open", "evidence": null },
    ]);
    for ctx in [unicode(100), plain(100)] {
        let out = check_changed(&ctx, "check failed", &t, "b", now());
        assert!(out.contains("check failed"), "{out}");
        assert!(out.contains("2 [!] second one"), "{out}");
        assert!(out.contains("1/3 passed"), "{out}");
        assert!(!out.contains("first") && !out.contains("third"), "{out}");
        assert!(!out.contains("proof"), "{out}");
    }
}
