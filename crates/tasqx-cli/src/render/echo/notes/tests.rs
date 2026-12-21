//! The notes' wording.

use super::*;
use serde_json::{json, Value};

use crate::render::echo::lifecycle::done;
use crate::render::echo::Titles;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// The terminal's sentence for core's `tokens_hint` keys on how core words
/// the variant that needs nothing from the reader. If core rewords it, this
/// goes red here rather than the terminal nagging a reader who already
/// reported.
#[test]
fn the_token_note_tracks_cores_hint_wording() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let call = |m: &str, p: Value| tasqx_core::dispatch(&e, m, &p).unwrap();
    call("project.create", json!({ "name": "p" }));
    call("task.add", json!({ "title": "a", "project": "p" }));
    call("task.add", json!({ "title": "b", "project": "p" }));

    let bare = call("task.done", json!({ "ref": "1" }));
    let hint = bare["tokens_hint"]
        .as_str()
        .expect("a bare done carries a hint");
    let note = tokens_note(hint, 200, true).expect("and the reader can act on it");
    assert!(note.starts_with("note: no token counts"), "{note}");

    call(
        "token.add",
        json!({ "ref": "2", "input_tokens": 10, "output_tokens": 5, "source": "self-report", "confidence": "medium", "tool": "claude-code" }),
    );
    let covered = call("task.done", json!({ "ref": "2" }));
    let hint = covered["tokens_hint"]
        .as_str()
        .expect("a covered done still hints");
    assert!(
        hint.starts_with(ALREADY_COVERED),
        "core reworded the covered hint: {hint}"
    );
    assert_eq!(tokens_note(hint, 200, true), None);
}

/// #214: `tokens_hint` used to target machine callers only, on the theory
/// that the CLI `done` verb had no token flags of its own — so printing
/// the hint would recommend the impossible. `done` now HAS those flags
/// (`--input-tokens` etc., D50/D65), so the theory no longer holds: a
/// terminal user who never passes them is exactly the reader the hint is
/// for, and hiding it is how the feature stayed invisible from its
/// primary surface. D126 moved it off the card: it is one line on stderr,
/// after the card, and it still renders exactly once.
#[test]
fn done_renders_the_tokens_hint_once_muted() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let hint = "no token counts were self-reported; log-parse \
            attribution is a best-effort fallback";
    let result = json!({
        "short_id": 1, "title": "t",
        "status": "done",
        "completed": "2026-07-31T10:00:00Z",
        "unblocked": [],
        "tokens_hint": hint,
    });
    let out = done(&ctx, &result, &result, &Titles::new(), crate::clock::now());
    assert!(
        out.contains("done"),
        "the completion line itself went missing: {out:?}"
    );
    assert!(
        !out.contains("self-reported"),
        "the hint is stderr's: {out:?}"
    );
    let note = tokens_note(hint, 200, true).expect("a hint the reader can act on prints");
    assert_eq!(note.lines().count(), 1, "{note:?}");
    assert_eq!(
        note.matches("no token counts were self-reported").count(),
        1,
        "the hint should render exactly once: {note:?}"
    );
}

/// D237: one `note:` line per candidate `similar` names, a task by its short
/// id and a doc by its id, and nothing when the list is empty or absent.
#[test]
fn similar_notes_name_each_candidate() {
    let task = json!({ "similar": [
        { "id": "u1", "short_id": 12, "title": "Flaky\ttest", "similarity": 0.734 },
        { "id": "u2", "short_id": 7, "title": "Other", "similarity": 0.7 },
    ]});
    assert_eq!(
        similar_notes(&task),
        vec![
            "note: looks like open task #12 \"Flaky test\" (similarity 0.734)",
            "note: looks like open task #7 \"Other\" (similarity 0.7)",
        ]
    );
    let doc = json!({ "similar": [
        { "id": "01a0-doc", "title": "Ruling", "similarity": 0.81 },
    ]});
    assert_eq!(
        similar_notes(&doc),
        vec!["note: looks like doc 01a0-doc \"Ruling\" (similarity 0.81)"]
    );
    assert!(similar_notes(&json!({ "similar": [] })).is_empty());
    assert!(similar_notes(&json!({ "similar": [], "similar_skipped": false })).is_empty());
    assert!(similar_notes(&json!({})).is_empty());
    assert_eq!(
        similar_notes(&json!({ "similar": [], "similar_skipped": true })),
        vec!["note: the duplicate check could not run; the add went ahead"]
    );
}
