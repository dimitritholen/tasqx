//! The brief.

use super::*;
use serde_json::json;

use crate::theme;
use crate::theme::{Caps, Ctx};

/// The brief's reason for existing, on the screen: the prerequisite's own
/// last word, under the prerequisite.
#[test]
fn a_brief_prints_what_each_prerequisite_concluded() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 2, "title": "Audit the retry path", "status": "pending" },
        "neighbourhood": {
            "depends_on": [{
                "short_id": 1, "title": "Freeze the envelope", "status": "done",
                "annotation": { "body": "the key is the request id, never the order id",
                                "created": "2026-09-01T00:00:00Z" }
            }],
            "blocks": [{ "short_id": 3, "title": "Ship the notes", "status": "pending" }],
        },
        "memory": { "hits": [
            { "title": "Idempotency", "source": "docs/adr/014.md",
              "snippet": "retries must not double-charge" }
        ], "total": 1 },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    assert!(out.contains("DEPENDS ON"), "{out}");
    assert!(
        out.contains("the key is the request id, never the order id"),
        "the prerequisite's conclusion is the row this section exists for: {out}"
    );
    assert!(
        out.contains("BLOCKS") && out.contains("Ship the notes"),
        "{out}"
    );
    assert!(
        out.contains("FROM MEMORY") && out.contains("Idempotency"),
        "{out}"
    );
}

/// D147 on the terminal: the brief groups its memory hits by kind, docs
/// first, each group labelled with shown-of-matched, so a ruling is not read
/// as a sibling's note.
#[test]
fn a_brief_labels_memory_docs_and_annotations_with_their_counts() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 1, "title": "t", "status": "pending" },
        "neighbourhood": { "depends_on": [], "blocks": [] },
        "memory": { "hits": [
            { "kind": "doc", "title": "The ruling", "source": "DESIGN.md", "snippet": "s" },
            { "kind": "doc", "title": "Second ruling", "source": "docs/b.md", "snippet": "s" },
            { "kind": "annotation", "title": "A note", "source": "task:#7", "snippet": "n" },
        ], "total": 9, "reserved_docs": 2, "docs_total": 4, "annotations_total": 5 },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    let docs = out.find("Docs — 2 of 4").unwrap_or_else(|| panic!("{out}"));
    let notes = out
        .find("Annotations — 1 of 5")
        .unwrap_or_else(|| panic!("{out}"));
    let (second, note) = (
        out.find("Second ruling").unwrap(),
        out.find("A note").unwrap(),
    );
    assert!(docs < second && second < notes && notes < note, "{out}");
}

/// D170: a recurrence spawn's brief quotes what the previous occurrence
/// delivered, and its detail names that occurrence on the repeats row.
#[test]
fn a_spawns_brief_prints_last_times_delivery_and_its_predecessor() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 625, "title": "ledger", "status": "pending",
                  "recurrence": "every week", "spawned_from": 604 },
        "neighbourhood": { "depends_on": [], "blocks": [] },
        "memory": { "hits": [], "total": 0 },
        "last_time": { "short_id": 604, "title": "ledger",
                       "completed": "2026-09-14T08:00:00Z",
                       "delivered": "Balanced to the cent." },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    assert!(out.contains("LAST TIME"), "{out}");
    assert!(out.contains("Balanced to the cent."), "{out}");
    assert!(out.contains("every week from #604"), "{out}");
}

/// An empty section is omitted, not printed with nothing under it: a brief
/// is read before work starts and a heading that says nothing costs
/// attention at the worst moment (house style rule 12).
#[test]
fn a_brief_with_no_neighbours_prints_no_empty_headings() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 1, "title": "alone", "status": "pending" },
        "neighbourhood": { "depends_on": [], "blocks": [] },
        "memory": { "hits": [], "total": 0 },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    for heading in ["DEPENDS ON", "BLOCKS", "FROM MEMORY"] {
        assert!(
            !out.contains(heading),
            "{heading} printed over nothing: {out}"
        );
    }
}

/// D70's rule one surface over: a bounded page that does not say it is
/// bounded is read as the whole answer.
#[test]
fn a_brief_says_when_it_withheld_memory_hits() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 1, "title": "t", "status": "pending" },
        "neighbourhood": { "depends_on": [], "blocks": [] },
        "memory": { "hits": [{ "title": "one", "snippet": "s" }], "total": 9 },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    assert!(out.contains("1 of 9 matches shown"), "{out}");
}

/// D196 (#838 review): the brief's memory rows say why a hit is there when
/// it is not every word — by meaning, with its similarity, or some words.
#[test]
fn a_brief_memory_hit_says_when_meaning_or_some_words_found_it() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "task": { "short_id": 2, "title": "Audit the retry path", "status": "pending" },
        "memory": { "hits": [
            { "title": "Idempotency", "source": "docs/adr/014.md", "snippet": "retries",
              "via": "semantic", "similarity": 0.412, "partial": false },
            { "title": "Retry budget", "snippet": "one word", "via": "lexical",
              "similarity": null, "partial": true },
            { "title": "Retry path", "snippet": "every word", "via": "both",
              "similarity": 0.6, "partial": false }
        ], "total": 3 },
    });
    let out = task_brief(&ctx, &result, crate::clock::now());
    let line = |t: &str| {
        out.lines()
            .find(|l| l.contains(t))
            .unwrap_or_else(|| panic!("{t}: {out}"))
            .to_string()
    };
    assert!(line("Idempotency").ends_with("~ 0.41"), "{out}");
    // The brief's words side is its derived OR, which never claims every
    // word: no hit of it is marked partial (#838 review).
    assert_eq!(line("Retry budget").trim(), "Retry budget", "{out}");
    assert_eq!(line("Retry path").trim(), "Retry path", "{out}");
}
