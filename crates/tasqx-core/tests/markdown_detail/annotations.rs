//! The annotation history in the view: its pages, a body that was cut, and the
//! tombstone of a removed one.

use crate::iso_opts;
use serde_json::{json, Value};
use tasqx_core::markdown::task_detail;

/// An elided history says so IN THE VIEW, because the view is what leads.
///
/// D49 puts the rendered block first precisely because a model reading in order
/// takes its cue from what leads. So a notice that lived only in the JSON block
/// behind it would be a notice the reader most likely to be misled never sees:
/// they would read twenty annotations of a two-hundred-annotation history and
/// have no way to tell it was not the whole story.
#[test]
fn an_elided_annotation_history_names_its_total_and_how_to_continue() {
    let task = json!({
        "short_id": 59,
        "title": "A task with a long history",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a9", "created": "2026-07-29T09:01:45Z", "body": "the newest note\n" }
        ],
        "annotations_total": 200,
        "annotations_offset": 0,
        "annotations_next_offset": 1
    });

    let expected = "## #59 · A task with a long history

| | |
|---|---|
| status | pending |
| priority | - |
| project |  |
| created | 2026-07-29T09:00:58Z |
| modified | 2026-07-29T09:01:45Z |
| rev | 2 |

### Annotations (1 of 200)

_Showing the 1 most recent, oldest first. 199 older elided — re-read this task with `annotations_offset: 1` for the next page._

---
**2026-07-29T09:01:45Z**

the newest note
";

    assert_eq!(task_detail(&task, &iso_opts()), expected);
}

/// `annotations_limit: 0` — the documented way to read a task's fields
/// without its history — must not read as "this task has no annotations" on
/// a task that has some (audit #173). Before this, an empty `annotations`
/// array made the whole section vanish regardless of what `annotations_total`
/// said, which is exactly the combination `tasqx_get_task`'s own description
/// recommends for a cheap read (`annotations_limit: 0` plus `include_json:
/// false`, which routes the FULL result — including `annotations_total` —
/// through this same renderer with no JSON block behind it to carry the
/// count instead).
#[test]
fn a_task_get_with_annotations_limit_zero_still_names_its_history_size() {
    let task = json!({
        "short_id": 79,
        "title": "A task with elided history",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 5,
        "annotations": [],
        "annotations_total": 4
    });

    let expected = "## #79 · A task with elided history

| | |
|---|---|
| status | pending |
| priority | - |
| project |  |
| created | 2026-07-29T09:00:58Z |
| modified | 2026-07-29T09:01:45Z |
| rev | 5 |

_Annotations: 4, none shown (`annotations_limit: 0`, or none requested) — re-read with a higher `annotations_limit` to see them._
";

    assert_eq!(task_detail(&task, &iso_opts()), expected);
}

/// The same shape on a task that genuinely has none must still render
/// nothing: `annotations_total: 0` is not "history withheld", it is "there is
/// no history".
#[test]
fn a_task_with_genuinely_no_annotations_still_emits_no_section() {
    let task = json!({
        "short_id": 80,
        "title": "Bare",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 1,
        "annotations": [],
        "annotations_total": 0
    });
    let out = task_detail(&task, &iso_opts());
    assert!(!out.contains("Annotations"), "got:\n{out}");
}

/// A page past the first must not claim to be the newest, and must not call
/// the annotations it skipped "older".
///
/// It said both. With `annotations_limit: 4, annotations_offset: 4` over ten
/// annotations the heading read "4 of 10, newest first" and the note read "6
/// older annotations elided" — while four of those six were NEWER than
/// everything on the page, and the page was the second-newest four, not the
/// newest anything. The renderer had no offset to reason with, so it assumed
/// zero; `task.get` now echoes the offset it paged from.
#[test]
fn a_page_past_the_first_says_what_it_skipped_on_both_sides() {
    let task = json!({
        "short_id": 59,
        "title": "A task with a long history",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a3", "created": "2026-07-29T09:01:45Z", "body": "note 3\n" }
        ],
        "annotations_total": 10,
        "annotations_offset": 4,
        "annotations_next_offset": 5
    });

    let out = task_detail(&task, &iso_opts());
    assert!(
        out.contains(
            "### Annotations (1 of 10)
"
        ),
        "got:\n{out}"
    );
    assert!(
        out.contains(
            "_Showing 1, oldest first, after the 4 most recent. 5 older elided — re-read \
             this task with `annotations_offset: 5` for the next page._"
        ),
        "got:\n{out}"
    );
    assert!(!out.contains("newest first"), "got:\n{out}");
}

/// The oldest page has nothing behind it, and says so by not offering a next
/// one — a "next page" advertised at the end of the history is a loop.
#[test]
fn the_oldest_page_names_what_it_skipped_and_offers_no_next() {
    let task = json!({
        "short_id": 59,
        "title": "A task with a long history",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a1", "created": "2026-07-29T09:01:45Z", "body": "note 1\n" }
        ],
        "annotations_total": 10,
        "annotations_offset": 9,
        "annotations_next_offset": Value::Null
    });

    let out = task_detail(&task, &iso_opts());
    assert!(
        out.contains(
            "### Annotations (1 of 10)
"
        ),
        "got:\n{out}"
    );
    assert!(
        out.contains("_Showing 1, oldest first, after the 9 most recent._"),
        "got:\n{out}"
    );
    assert!(!out.contains("elided"), "got:\n{out}");
    assert!(!out.contains("annotations_offset"), "got:\n{out}");
}

/// A history returned whole must read exactly as it always has: no count of a
/// count, no page furniture, nothing to make an ordinary task look truncated.
#[test]
fn a_complete_annotation_history_gains_no_paging_furniture() {
    let task = json!({
        "short_id": 59,
        "title": "A short one",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a1", "created": "2026-07-29T09:01:45Z", "body": "only note\n" }
        ],
        "annotations_total": 1,
        "annotations_next_offset": Value::Null
    });

    let out = task_detail(&task, &iso_opts());
    assert!(out.contains("### Annotations (1)\n"), "got:\n{out}");
    assert!(!out.contains("elided"), "got:\n{out}");
    assert!(!out.contains("annotations_offset"), "got:\n{out}");
}

/// A cut body says it was cut, how big it really is, and the EXACT call that
/// reads it whole (D148).
///
/// The whole defence of truncating at all is this line. D63/D66 refused to cut
/// a body because prose that stops mid-sentence with nothing marking the cut is
/// worse than an oversized answer — an UNMARKED cut. Marked, the reader knows
/// the original size and holds a call that returns every byte of it, so nothing
/// was silently altered.
///
/// The offset in that call is the row's own distance from the newest, which is
/// NOT the page's offset: the page is rendered oldest-first, so the middle row
/// of a three-row page at offset 2 sits at `2 + (3 - 1 - 1) = 3`. A marker that
/// handed back the page's offset would send the reader to a different note.
#[test]
fn a_truncated_body_names_its_size_and_the_call_that_reads_it_whole() {
    let task = json!({
        "short_id": 609,
        "title": "One enormous note",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a1", "created": "2026-07-29T09:01:00Z", "body": "the oldest on this page\n" },
            {
                "id": "a2",
                "created": "2026-07-29T09:01:30Z",
                "body": "cut here",
                "body_bytes": 240_000,
                "body_truncated": true
            },
            { "id": "a3", "created": "2026-07-29T09:01:45Z", "body": "the newest on this page\n" }
        ],
        "annotations_total": 6,
        "annotations_offset": 2,
        "annotations_next_offset": 5
    });

    let expected = "## #609 · One enormous note

| | |
|---|---|
| status | pending |
| priority | - |
| project |  |
| created | 2026-07-29T09:00:58Z |
| modified | 2026-07-29T09:01:45Z |
| rev | 2 |

### Annotations (3 of 6)

_Showing 3, oldest first, after the 2 most recent. 1 older elided — re-read this task with `annotations_offset: 5` for the next page._

---
**2026-07-29T09:01:00Z**

the oldest on this page
---
**2026-07-29T09:01:30Z**

cut here

_(truncated: 240000 bytes, 8 shown — read it whole with `annotations_offset: 3`, \
`annotations_limit: 1`, `max_body_bytes: 240000`)_
---
**2026-07-29T09:01:45Z**

the newest on this page
";

    assert_eq!(task_detail(&task, &iso_opts()), expected);
}

/// A row that carries neither key renders exactly as it always has — the
/// marker is emitted for a MARKED row, never inferred from a body's shape.
#[test]
fn an_uncut_body_gains_no_marker() {
    let task = json!({
        "short_id": 59,
        "title": "A short one",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a1", "created": "2026-07-29T09:01:45Z", "body": "only note\n" }
        ],
        "annotations_total": 1
    });

    let out = task_detail(&task, &iso_opts());
    assert!(!out.contains("truncated"), "got:\n{out}");
    assert!(!out.contains("max_body_bytes"), "got:\n{out}");
}

/// D113's tombstone, printed under the history it is missing from (D148).
///
/// `annotation.remove` scrubs the text and keeps the row, and until now the
/// only trace in the view was a count that had gone down. A reader comparing
/// two reads of the same task watched a note vanish with nothing saying it went
/// on purpose — which is exactly the silent-drop shape this view's paging
/// notices exist against.
#[test]
fn a_removed_annotation_prints_its_tombstone_under_the_page() {
    let task = json!({
        "short_id": 181,
        "title": "Rotate the leaked key",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 3,
        "annotations": [
            { "id": "a2", "created": "2026-07-29T09:01:45Z", "body": "key rotated\n" }
        ],
        "annotations_total": 1,
        "annotations_removed": [
            { "id": "a1", "removed": "2026-07-29T09:30:00Z" }
        ]
    });

    let expected = "## #181 · Rotate the leaked key

| | |
|---|---|
| status | pending |
| priority | - |
| project |  |
| created | 2026-07-29T09:00:58Z |
| modified | 2026-07-29T09:01:45Z |
| rev | 3 |

### Annotations (1)

---
**2026-07-29T09:01:45Z**

key rotated

_(annotation a1 removed 2026-07-29T09:30:00Z)_
";

    assert_eq!(task_detail(&task, &iso_opts()), expected);
}

/// The tombstone is the LAST thing left when the scrub took the only note, so
/// the branch that renders no annotation rows has to print it too.
///
/// That branch returns early, and an early return is where a second surface
/// quietly loses a field: the task then reads as one that never had a history
/// at all, which is the reading D113's audit trail exists to prevent.
#[test]
fn a_task_whose_only_annotation_was_removed_still_shows_the_tombstone() {
    let task = json!({
        "short_id": 181,
        "title": "Rotate the leaked key",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 3,
        "annotations": [],
        "annotations_total": 0,
        "annotations_removed": [
            { "id": "a1", "removed": "2026-07-29T09:30:00Z" },
            { "id": "a2", "removed": "2026-07-29T09:31:00Z" }
        ]
    });

    let expected = "## #181 · Rotate the leaked key

| | |
|---|---|
| status | pending |
| priority | - |
| project |  |
| created | 2026-07-29T09:00:58Z |
| modified | 2026-07-29T09:01:45Z |
| rev | 3 |

_(annotation a1 removed 2026-07-29T09:30:00Z)_
_(annotation a2 removed 2026-07-29T09:31:00Z)_
";

    assert_eq!(task_detail(&task, &iso_opts()), expected);
}

/// Nothing removed prints nothing: an empty array is not a section.
#[test]
fn an_empty_tombstone_list_prints_nothing() {
    let task = json!({
        "short_id": 59,
        "title": "A short one",
        "status": "pending",
        "created": "2026-07-29T09:00:58Z",
        "modified": "2026-07-29T09:01:45Z",
        "_rev": 2,
        "annotations": [
            { "id": "a1", "created": "2026-07-29T09:01:45Z", "body": "only note\n" }
        ],
        "annotations_total": 1,
        "annotations_removed": []
    });

    let out = task_detail(&task, &iso_opts());
    assert!(!out.contains("removed"), "got:\n{out}");
}
