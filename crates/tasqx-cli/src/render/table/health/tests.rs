//! The health notes.

use super::*;
use serde_json::json;

use crate::render::table::list::task_table;
use crate::render::test_support::*;
use crate::theme::{Caps, Ctx};
use crate::{theme, AGENDA_DEFAULT_DAYS};

#[test]
fn task_table_reports_a_status_the_store_could_not_read() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "tasks": [{
            "short_id": 7, "urgency": 5.0, "priority": "M", "title": "important work",
            "project": "work", "due": "", "tags": [],
            "status": "Done", "status_unrecognized": true
        }],
        "count": 1
    });
    let out = task_table(&ctx, &result, crate::clock::now());
    assert!(
        out.contains("Done"),
        "the offending value must be named: {out:?}"
    );
    assert!(
        out.contains("#7"),
        "the affected task must be identified: {out:?}"
    );
    assert!(out.contains("export"), "the way out must be named: {out:?}");

    // A clean table stays clean — the note is conditional, not a banner.
    let mut ok = result.clone();
    ok["tasks"][0] = json!({
        "short_id": 7, "urgency": 5.0, "priority": "M", "title": "important work",
        "project": "work", "due": "", "tags": [], "status": "pending"
    });
    assert!(
        !task_table(&ctx, &ok, crate::clock::now()).contains("export"),
        "clean table grew a warning"
    );
}

/// P4d: a store written before D36 can hold a BLANK title — every door
/// refuses one now, but the old ones did not. Such a row renders as an empty
/// TASK cell, so it is invisible in the one view the user is looking at,
/// and its export is a document that fails its own import (D36 refuses the
/// blank title on the way back in). That makes `export` useless as the
/// escape hatch D28 leans on, and the user cannot even tell which row is at
/// fault.
///
/// Detection, not repair: D28 already ruled that repair-on-open needs the
/// correct value to be KNOWABLE, and nothing here knows what the title was
/// meant to say. So the table names the row and the one command that fixes
/// it. Unlike the status case, `modify` really is the way out — a title is
/// freely settable, so there is no need to send the user through export.
#[test]
fn task_table_reports_a_blank_title_the_store_should_not_hold() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    for blank in ["", "   ", "	"] {
        let result = json!({
            "tasks": [{
                "short_id": 4, "urgency": 5.0, "priority": "M", "title": blank,
                "project": "work", "due": "", "tags": [], "status": "pending"
            }],
            "count": 1
        });
        let out = task_table(&ctx, &result, crate::clock::now());
        assert!(
            out.contains("#4"),
            "the affected task must be identified for {blank:?}: {out:?}"
        );
        assert!(
            out.contains("blank title"),
            "the anomaly must be labelled for {blank:?}: {out:?}"
        );
        assert!(
            out.contains("modify"),
            "the way out must be named for {blank:?}: {out:?}"
        );
    }

    // Conditional, not a banner: an ordinary table stays clean.
    let ok = json!({
        "tasks": [{
            "short_id": 4, "urgency": 5.0, "priority": "M", "title": "real work",
            "project": "work", "due": "", "tags": [], "status": "pending"
        }],
        "count": 1
    });
    assert!(
        !task_table(&ctx, &ok, crate::clock::now()).contains("blank title"),
        "clean table grew a warning"
    );
}

/// Both status-less tables print the SAME store-health notes, because they
/// call the same function.
///
/// The defect this pins: `agenda` shipped as a second table over `list`'s
/// rows and carried neither note. An unreadable status has no column to
/// appear in and a blank title draws as an empty cell, so the row sat under
/// a day heading indistinguishable from ordinary open work and the run
/// exited 0 — the invisible-field failure rebuilt one view over. Asserting
/// the two views AGREE, rather than asserting each one's text, is what makes
/// this a guard: a third view that forgets the notes fails it too, and
/// rewording a note cannot pass it on one side only.
#[test]
fn every_status_less_table_carries_the_same_store_health_notes() {
    let mut unreadable = dated(7, "important work", "2026-08-05T00:00:00Z", "");
    unreadable["status"] = json!("Done");
    unreadable["status_unrecognized"] = json!(true);
    let untitled = dated(4, "", "2026-08-06T00:00:00Z", "");
    let tasks = vec![unreadable, untitled];

    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let list = task_table(
        &ctx,
        &json!({ "tasks": tasks, "count": 2 }),
        crate::clock::now(),
    );
    let agenda = agenda_out(tasks.clone(), AGENDA_DEFAULT_DAYS);

    let notes = store_health_notes(&tasks);
    assert_eq!(
        notes.len(),
        2,
        "the fixture must trip both notes: {notes:?}"
    );
    // Compared with the line breaks folded into spaces: both views wrap
    // their notes to the terminal (#346), so a note longer than the width
    // is the same words over two lines, and agreement is about the words.
    let fold = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (list, agenda) = (fold(&list), fold(&agenda));
    for note in &notes {
        let note = fold(note);
        assert!(
            list.contains(note.as_str()),
            "`list` dropped a store-health note:\n{list}"
        );
        assert!(
            agenda.contains(note.as_str()),
            "`agenda` draws the same rows in the same layout, so it owes the \
                 reader the same note:\n{agenda}"
        );
    }
    // Named ids, not just a count: "1 unreadable row" leaves the reader with
    // a store to search by hand.
    assert!(agenda.contains("#7 (Done)"), "{agenda}");
    assert!(agenda.contains("#4"), "{agenda}");
}
