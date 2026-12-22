//! The notes' wording.

use super::*;
use serde_json::json;

use crate::render::echo::lifecycle::done;
use crate::render::echo::Titles;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// D345: `tokens_hint` is for an agent, which reads it in the JSON; `done`'s
/// card never carries it. #214 and D126 (i) had printed it as a stderr note
/// for a person, who had no use for it.
#[test]
fn done_never_draws_the_tokens_hint() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "short_id": 1, "title": "t",
        "status": "done",
        "completed": "2026-07-31T10:00:00Z",
        "unblocked": [],
        "tokens_hint": "no token counts were self-reported; log-parse \
            attribution is a best-effort fallback",
    });
    let out = done(&ctx, &result, &result, &Titles::new(), crate::clock::now());
    assert!(
        out.contains("done"),
        "the completion line went missing: {out:?}"
    );
    assert!(!out.contains("self-reported"), "{out:?}");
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
