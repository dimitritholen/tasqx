//! The order `sort` gives: total, and the same rule for a missing value both ways.

use super::*;

/// `compare_by` is a TOTAL order: it never calls two distinct tasks equal,
/// on any published sort key, in either direction.
///
/// Without that, `offset` paging is unsound. Two tasks tying on the sort
/// key are ordered by whatever the underlying sort does with equals, which
/// is not a contract — and a page boundary landing inside a tie shows a row
/// twice or skips it, with nothing in either response for a reader to
/// notice. Same correction D63 made for the annotation window, which
/// carries `id` as a tiebreak in both directions for exactly this reason.
#[test]
fn compare_by_never_calls_two_distinct_tasks_equal() {
    use std::cmp::Ordering;

    let a = Task {
        id: "a".to_string(),
        short_id: 1,
        title: "same".to_string(),
        status: Status::Pending,
        status_raw: None,
        priority: Some(Priority::M),
        project: None,
        due: None,
        scheduled: None,
        wait: None,
        estimate: None,
        recurrence: None,
        remind: None,
        urgency: 6.2,
        active_since: None,
        tracked_seconds: 0,
        rev: 1,
        created: "2026-08-30T12:00:00Z".to_string(),
        modified: "2026-08-30T12:00:00Z".to_string(),
        completed: None,
        budget_tokens: None,
        delivered_annotation_id: None,
        tracked_adjustment_seconds: 0,
    };
    let mut b = a.clone();
    b.id = "b".to_string();
    b.short_id = 2;

    for key in SORT_KEYS.iter() {
        for desc in [false, true] {
            let keys = vec![SortKey {
                key: (*key).to_string(),
                desc,
            }];
            let ord = compare_by(&a, &b, 0, 0, &keys);
            assert_ne!(
                ord,
                Ordering::Equal,
                "sort key `{key}` (desc={desc}) leaves #1 and #2 unordered"
            );
            assert_eq!(
                compare_by(&b, &a, 0, 0, &keys),
                ord.reverse(),
                "sort key `{key}` (desc={desc}) is not antisymmetric"
            );
        }
    }

    // And the tiebreak is ascending short_id whichever way the named key
    // points: it is a stabiliser, not a second sort the caller asked for.
    for desc in [false, true] {
        let keys = vec![SortKey {
            key: "urgency".to_string(),
            desc,
        }];
        assert_eq!(compare_by(&a, &b, 0, 0, &keys), Ordering::Less);
    }
}

/// #87: `created`/`modified` are `util::now` stamps whose fractional
/// second is trimmed at a whole second, so under plain text comparison
/// `...10Z` (BINARY 'Z' > any digit or '.') outranks `...10.9Z`, and
/// `...10.12Z` outranks `...10.123Z` — a task can sort as newer than one
/// that is chronologically later. D144 ruled the fix for `memory.list`:
/// strip the trailing 'Z' terminator before comparing. `compare_by` must
/// do the same for `sort:created`/`sort:modified`, in true time order.
#[test]
fn compare_by_created_and_modified_strip_terminator_before_comparing() {
    use std::cmp::Ordering;

    fn task_at(short_id: i64, stamp: &str) -> Task {
        Task {
            id: short_id.to_string(),
            short_id,
            title: "same".to_string(),
            status: Status::Pending,
            status_raw: None,
            priority: None,
            project: None,
            due: None,
            scheduled: None,
            wait: None,
            estimate: None,
            recurrence: None,
            remind: None,
            urgency: 0.0,
            active_since: None,
            tracked_seconds: 0,
            rev: 1,
            created: stamp.to_string(),
            modified: stamp.to_string(),
            completed: None,
            budget_tokens: None,
            delivered_annotation_id: None,
            tracked_adjustment_seconds: 0,
        }
    }

    // Chronological order, oldest first — but the text is inverted: a
    // longer fraction sorts as text-smaller because 'Z' beats every
    // digit and '.'.
    let oldest = task_at(1, "2026-08-30T12:00:10Z");
    let a_tenth = task_at(2, "2026-08-30T12:00:10.1Z");
    let a_hundredth = task_at(3, "2026-08-30T12:00:10.12Z");
    let newest = task_at(4, "2026-08-30T12:00:10.123Z");

    for field in ["created", "modified"] {
        let asc = vec![SortKey {
            key: field.to_string(),
            desc: false,
        }];
        assert_eq!(
            compare_by(&oldest, &a_tenth, 0, 0, &asc),
            Ordering::Less,
            "`{field}` ascending: whole-second stamp must sort before a \
             later fractional one"
        );
        assert_eq!(
            compare_by(&a_hundredth, &newest, 0, 0, &asc),
            Ordering::Less,
            "`{field}` ascending: a shorter fraction must sort before a \
             longer, later one"
        );

        let desc = vec![SortKey {
            key: field.to_string(),
            desc: true,
        }];
        assert_eq!(
            compare_by(&newest, &oldest, 0, 0, &desc),
            Ordering::Less,
            "`{field}` descending: the newest stamp must sort first"
        );
    }
}

/// #215: `tokens` ranks by the sum of the four buckets, independent of
/// every other field — the `-tokens` sort key itself, isolated from
/// `task_list`'s snapshot plumbing.
#[test]
fn compare_by_tokens_ranks_by_the_saturating_sum() {
    use std::cmp::Ordering;

    let a = Task {
        id: "a".to_string(),
        short_id: 1,
        title: "cheap".to_string(),
        status: Status::Pending,
        status_raw: None,
        priority: None,
        project: None,
        due: None,
        scheduled: None,
        wait: None,
        estimate: None,
        recurrence: None,
        remind: None,
        urgency: 0.0,
        active_since: None,
        tracked_seconds: 0,
        rev: 1,
        created: "2026-08-30T12:00:00Z".to_string(),
        modified: "2026-08-30T12:00:00Z".to_string(),
        completed: None,
        budget_tokens: None,
        delivered_annotation_id: None,
        tracked_adjustment_seconds: 0,
    };
    let mut b = a.clone();
    b.id = "b".to_string();
    b.short_id = 2;

    let keys = vec![SortKey {
        key: "tokens".to_string(),
        desc: true,
    }];
    // b spent more: descending `-tokens` must put b first.
    assert_eq!(compare_by(&a, &b, 15, 3_300, &keys), Ordering::Greater);
    assert_eq!(compare_by(&b, &a, 3_300, 15, &keys), Ordering::Less);
}

/// #775: a task lacking an optional sort key's value sorts LAST whichever
/// way `-` points. `due` and `priority` used to lose that placement to
/// `compare_by`'s blanket `desc` reversal.
#[test]
fn compare_by_places_a_missing_value_last_in_both_directions() {
    use std::cmp::Ordering;

    let has = Task {
        id: "a".to_string(),
        short_id: 1,
        title: "has".to_string(),
        status: Status::Pending,
        status_raw: None,
        priority: Some(Priority::H),
        project: None,
        due: Some("2026-10-01".to_string()),
        scheduled: None,
        wait: None,
        estimate: None,
        recurrence: None,
        remind: None,
        urgency: 0.0,
        active_since: None,
        tracked_seconds: 0,
        rev: 1,
        created: "2026-08-30T12:00:00Z".to_string(),
        modified: "2026-08-30T12:00:00Z".to_string(),
        completed: None,
        budget_tokens: None,
        delivered_annotation_id: None,
        tracked_adjustment_seconds: 0,
    };
    let mut lacks = has.clone();
    lacks.id = "b".to_string();
    lacks.short_id = 2;
    lacks.priority = None;
    lacks.due = None;

    for key in ["due", "priority"] {
        for desc in [false, true] {
            let keys = vec![SortKey {
                key: key.to_string(),
                desc,
            }];
            assert_eq!(
                compare_by(&has, &lacks, 0, 0, &keys),
                Ordering::Less,
                "{}{key}: the task with a value sorts before the one without",
                if desc { "-" } else { "" }
            );
            assert_eq!(compare_by(&lacks, &has, 0, 0, &keys), Ordering::Greater);
        }
    }
}

/// The titles of every task, in the order `task.list` gives for `sort`.
fn titles_by(e: &Engine, sort: &str) -> Vec<String> {
    let listed = e
        .task_list(&json!({ "filter": "", "sort": [sort], "fields": ["title"] }))
        .unwrap();
    let rows = listed["tasks"].as_array().unwrap();
    rows.iter()
        .map(|t| t["title"].as_str().unwrap().to_string())
        .collect()
}

/// Task #741: byte order put every capital before every small letter, and
/// every accented letter behind both.
#[test]
fn a_title_sorts_by_its_letters_not_their_case_or_accents() {
    let e = Engine::open_in_memory().unwrap();
    for title in ["Élan", "zebra", "aap", "Zon"] {
        e.task_add(&json!({ "title": title })).unwrap();
    }
    assert_eq!(titles_by(&e, "title"), ["aap", "Élan", "zebra", "Zon"]);
    assert_eq!(titles_by(&e, "-title"), ["Zon", "zebra", "Élan", "aap"]);
}

/// Two names that differ in case only are two projects: their tasks do not mix.
#[test]
fn a_project_sorts_by_its_letters_with_no_project_last() {
    let e = Engine::open_in_memory().unwrap();
    for name in ["zon", "Work", "work", "Élan"] {
        e.project_create(&json!({ "name": name })).unwrap();
    }
    for (title, project) in [
        ("1", Some("zon")),
        ("2", None),
        ("3", Some("Work")),
        ("4", Some("work")),
        ("5", Some("Work")),
        ("6", Some("Élan")),
    ] {
        e.task_add(&json!({ "title": title, "project": project }))
            .unwrap();
    }
    // An add with no project goes to the default one.
    e.task_modify(&json!({ "ref": "2", "set": { "project": null } }))
        .unwrap();
    assert_eq!(titles_by(&e, "project"), ["6", "3", "5", "4", "1", "2"]);
    assert_eq!(titles_by(&e, "-project"), ["1", "4", "3", "5", "6", "2"]);

    let listed = e.project_list(&json!({})).unwrap();
    let rows = listed["projects"].as_array().unwrap();
    let names: Vec<_> = rows.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Élan", "Work", "work", "zon"]);
}

#[test]
fn a_status_sorts_by_the_life_of_a_task() {
    let e = Engine::open_in_memory().unwrap();
    for title in ["cancelled", "done", "active", "pending", "backlog"] {
        e.task_add(&json!({ "title": title })).unwrap();
    }
    e.task_cancel(&json!({ "ref": "1" })).unwrap();
    e.task_done(&json!({ "ref": "2" })).unwrap();
    e.task_start(&json!({ "ref": "3" })).unwrap();
    e.task_modify(&json!({ "ref": "5", "set": { "wait": "2999-01-01" } }))
        .unwrap();
    let life = ["backlog", "pending", "active", "done", "cancelled"];
    assert_eq!(titles_by(&e, "status"), life);
    assert!(titles_by(&e, "-status").iter().eq(life.iter().rev()));
}

/// The quick path for plain text and the table for the rest are one order:
/// a sort that is given two orders may panic.
#[test]
fn plain_text_folds_as_the_accent_table_folds_it() {
    let plain: String = (' '..='~').collect();
    assert_eq!(
        crate::embed::fold_accents(&plain),
        plain.to_ascii_lowercase()
    );
}
