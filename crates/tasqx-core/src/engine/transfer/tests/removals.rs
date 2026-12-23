//! Removals that travel through a merge (D197).

use super::*;

// ---- #880: removals travel through `import --merge` (D197) -------------

/// One of every removable row, on two machines that share its history: A
/// wrote them, B was seeded from A's export.
struct Removables {
    a: Engine,
    b: Engine,
    id: String,
    sid: i64,
    blocker: String,
    note: String,
    check: String,
    link: String,
    doc: String,
}

const SECRET: &str = "the password is hunter2";

fn removables_on_two_machines() -> Removables {
    let a = Engine::open_in_memory().expect("open a");
    let blocker = a.task_add(&json!({ "title": "blocker" })).expect("blocker");
    let added = a
        .task_add(&json!({ "title": "shared work", "tags": ["x"] }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    let note = a
        .annotation_add(&json!({ "ref": sid, "body": SECRET }))
        .expect("note")["annotation"]["id"]
        .as_str()
        .expect("note id")
        .to_string();
    let check = a
        .check_add(&json!({ "ref": sid, "body": "a criterion" }))
        .expect("check")["check"]["id"]
        .as_str()
        .expect("check id")
        .to_string();
    a.dependency_add(&json!({ "ref": sid, "depends_on": blocker["short_id"].clone() }))
        .expect("dependency");
    let link = a
        .link_add(&json!({
            "from": sid,
            "to": blocker["short_id"].clone(),
            "relation": "references",
        }))
        .expect("link")["id"]
        .as_str()
        .expect("link id")
        .to_string();
    let doc = a
        .memory_add(&json!({
            "title": "the ruling",
            "body": "why it is so",
            "source": "docs/ruling.md",
        }))
        .expect("doc")["id"]
        .as_str()
        .expect("doc id")
        .to_string();
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&a.store_export(&json!({})).expect("export the seed"))
        .expect("seed b");
    tick(&[&a, &b]);
    Removables {
        a,
        b,
        id,
        sid,
        blocker: blocker["id"].as_str().expect("blocker id").to_string(),
        note,
        check,
        link,
        doc,
    }
}

/// Whether `e` still holds the row of kind `kind` the fixture wrote.
fn holds(e: &Engine, r: &Removables, kind: &str) -> bool {
    let row = exported_row(e, &r.id);
    let has = |field: &str, key: Option<&str>, want: &str| {
        row[field]
            .as_array()
            .expect(field)
            .iter()
            .any(|v| match key {
                Some(k) => v[k] == json!(want),
                None => *v == json!(want),
            })
    };
    match kind {
        "tag" => has("tags", None, "x"),
        "check" => has("checks", Some("id"), &r.check),
        "annotation" => has("annotations", Some("id"), &r.note),
        "dependency" => has("depends_on", None, &r.blocker),
        "link" => e.link_list(&json!({})).expect("link.list")["links"]
            .as_array()
            .expect("links")
            .iter()
            .any(|l| l["id"] == json!(r.link)),
        "doc" => e.store_export(&json!({})).expect("export")["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .any(|d| d["id"] == json!(r.doc)),
        other => panic!("unknown kind {other}"),
    }
}

/// A's removal of the row of `kind`, through the ordinary API.
fn remove_on_a(r: &Removables, kind: &str) {
    let a = &r.a;
    match kind {
        "tag" => a
            .tag_remove(&json!({ "ref": r.sid, "tags": ["x"] }))
            .map(drop),
        "check" => a
            .check_remove(&json!({ "ref": r.sid, "check_id": r.check }))
            .map(drop),
        "annotation" => a
            .annotation_remove(&json!({ "ref": r.sid, "annotation_id": r.note }))
            .map(drop),
        "dependency" => a
            .dependency_remove(&json!({ "ref": r.sid, "depends_on": r.blocker }))
            .map(drop),
        "link" => a.link_remove(&json!({ "id": r.link })).map(drop),
        "doc" => a.memory_remove(&json!({ "id": r.doc })).map(drop),
        other => panic!("unknown kind {other}"),
    }
    .unwrap_or_else(|e| panic!("remove the {kind} on a: {}", e.message));
}

/// Everything a merge could move, minus `urgency`, which is scored
/// against the clock at export time.
fn merge_state(e: &Engine) -> Value {
    let mut doc = e.store_export(&json!({})).expect("export");
    for t in doc["tasks"].as_array_mut().expect("tasks") {
        t.as_object_mut().expect("task").remove("urgency");
    }
    doc
}

/// #880's contract for one kind: A removes the row; merging B's older
/// copy into A does not bring it back, merging A's into B removes it
/// there too, and a second merge of the same document changes nothing.
fn removal_travels_both_ways(kind: &str) {
    let r = removables_on_two_machines();
    assert!(
        holds(&r.a, &r, kind) && holds(&r.b, &r, kind),
        "{kind}: seeded"
    );
    remove_on_a(&r, kind);
    assert!(!holds(&r.a, &r, kind), "{kind}: removed on a");

    merge_into(&r.a, &r.b);
    assert!(
        !holds(&r.a, &r, kind),
        "{kind}: merging B's older copy must not bring A's removed row back"
    );

    merge_into(&r.b, &r.a);
    assert!(
        !holds(&r.b, &r, kind),
        "{kind}: A's removal must travel to B through the merge"
    );

    let before = merge_state(&r.b);
    merge_into(&r.b, &r.a);
    assert_eq!(
        merge_state(&r.b),
        before,
        "{kind}: merging the same document twice changes nothing the second time"
    );
    let before = merge_state(&r.a);
    merge_into(&r.a, &r.b);
    assert_eq!(
        merge_state(&r.a),
        before,
        "{kind}: and neither does merging back the store that already agrees"
    );
}

#[test]
fn a_removed_tag_travels_through_a_merge() {
    removal_travels_both_ways("tag");
}

#[test]
fn a_removed_check_travels_through_a_merge() {
    removal_travels_both_ways("check");
}

#[test]
fn a_removed_annotation_travels_through_a_merge() {
    removal_travels_both_ways("annotation");
}

#[test]
fn a_removed_dependency_travels_through_a_merge() {
    removal_travels_both_ways("dependency");
}

#[test]
fn a_removed_link_travels_through_a_merge() {
    removal_travels_both_ways("link");
}

#[test]
fn a_removed_memory_doc_travels_through_a_merge() {
    removal_travels_both_ways("doc");
}

/// The secret D113 scrubbed on A is not in B's file after B merges A's
/// export — not in the row, not in any event — and B's older copy does
/// not write it back into A either.
#[test]
fn a_merged_annotation_removal_scrubs_the_body_from_the_file() {
    let r = removables_on_two_machines();
    remove_on_a(&r, "annotation");
    let scrubbed = |e: &Engine, side: &str| {
        let (body, removed): (String, Option<String>) = e
            .conn()
            .query_row(
                "SELECT body, removed FROM annotations WHERE id = ?1",
                params![r.note],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("the tombstone stays");
        assert_eq!(body, "", "{side}: the annotations.body column is scrubbed");
        assert!(removed.is_some(), "{side}: and the row is a tombstone");
        let leaks: i64 = e
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM events WHERE payload LIKE '%' || ?1 || '%'",
                params!["hunter2"],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(leaks, 0, "{side}: no event still carries the secret");
    };
    merge_into(&r.a, &r.b);
    scrubbed(&r.a, "a after merging b");
    merge_into(&r.b, &r.a);
    scrubbed(&r.b, "b after merging a");
}

/// A removal older than a re-add of the same row loses, in both
/// directions: A drops the tag, then B drops it and adds it back.
#[test]
fn a_removal_older_than_a_re_add_loses() {
    let r = removables_on_two_machines();
    remove_on_a(&r, "tag");
    tick(&[&r.a, &r.b]);
    r.b.tag_remove(&json!({ "ref": r.sid, "tags": ["x"] }))
        .expect("remove on b");
    r.b.tag_add(&json!({ "ref": r.sid, "tags": ["x"] }))
        .expect("re-add on b");

    merge_into(&r.a, &r.b);
    assert!(holds(&r.a, &r, "tag"), "B's later re-add wins on A");
    merge_into(&r.b, &r.a);
    assert!(
        holds(&r.b, &r, "tag"),
        "and A's older removal does not undo it on B"
    );
}

/// The same for a link, whose re-add mints a new id for the same edge.
#[test]
fn a_link_removal_older_than_the_same_edge_re_added_loses() {
    let r = removables_on_two_machines();
    remove_on_a(&r, "link");
    tick(&[&r.a, &r.b]);
    r.b.link_remove(&json!({ "id": r.link }))
        .expect("remove on b");
    r.b.link_add(&json!({
        "from": r.sid,
        "to": format!("task:{}", r.blocker),
        "relation": "references",
    }))
    .expect("re-add on b");

    let edges = |e: &Engine| {
        e.link_list(&json!({})).expect("link.list")["links"]
            .as_array()
            .expect("links")
            .len()
    };
    merge_into(&r.a, &r.b);
    assert_eq!(edges(&r.a), 1, "B's later re-add wins on A");
    merge_into(&r.b, &r.a);
    assert_eq!(
        edges(&r.b),
        1,
        "and A's older removal does not undo it on B"
    );
}

/// D185's restore contract is unchanged: without `merge` a document's
/// removal events are history, not instructions.
#[test]
fn a_plain_import_does_not_apply_removal_events() {
    let r = removables_on_two_machines();
    remove_on_a(&r, "link");
    remove_on_a(&r, "doc");
    r.b.store_import(&r.a.store_export(&json!({})).expect("export a"))
        .expect("plain import");
    assert!(
        holds(&r.b, &r, "link"),
        "a restore keeps what it does not carry"
    );
    assert!(
        holds(&r.b, &r, "doc"),
        "a restore keeps what it does not carry"
    );
}

/// (a): the two removals that used to record `{}` name the row they took,
/// in the terms another store can find it by, and the export carries them
/// although the rows themselves are gone.
#[test]
fn link_and_doc_removal_events_name_their_row_and_travel_in_the_export() {
    let r = removables_on_two_machines();
    remove_on_a(&r, "link");
    remove_on_a(&r, "doc");
    let document = r.a.store_export(&json!({})).expect("export");
    let event = |op: &str| {
        document["events"]
            .as_array()
            .expect("events")
            .iter()
            .find(|e| e["op"] == json!(op))
            .cloned()
            .unwrap_or_else(|| panic!("the export carries the {op} event: {document}"))
    };
    let link = event("link.remove");
    assert_eq!(link["entity_id"], json!(r.link));
    assert_eq!(link["payload"]["id"], json!(r.link));
    assert_eq!(link["payload"]["from"], json!(format!("task:{}", r.id)));
    assert_eq!(link["payload"]["to"], json!(format!("task:{}", r.blocker)));
    assert_eq!(link["payload"]["relation"], json!("references"));
    let doc = event("memory.remove");
    assert_eq!(doc["entity_id"], json!(r.doc));
    assert_eq!(doc["payload"]["id"], json!(r.doc));
    assert_eq!(doc["payload"]["source"], json!("docs/ruling.md"));
}

// ---- task #240: a link whose end is a project that a merge joined by name

/// The ends of a link, each a project in one place at least.
const PROJECT_ENDS: [[&str; 2]; 3] = [
    ["project:shared", "task:1"],
    ["task:1", "project:shared"],
    ["project:shared", "project:other"],
];

fn link(e: &Engine, [from, to]: [&str; 2]) {
    let link = json!({ "from": from, "to": to, "relation": "references" });
    e.link_add(&link).expect("link");
}

fn links(e: &Engine) -> Vec<String> {
    let doc = e.store_export(&json!({})).expect("export");
    let ids = doc["links"].as_array().expect("links").iter();
    ids.map(|l| l["id"].as_str().unwrap().to_string()).collect()
}

fn unlink(e: &Engine) {
    for id in links(e) {
        e.link_remove(&json!({ "id": id })).expect("link.remove");
    }
}

/// Three stores with one history, in which each then made the same projects and
/// the same link, and which have seen each other's.
fn joined_by_name(ends: [&str; 2]) -> [Engine; 3] {
    let all = [(); 3].map(|()| Engine::open_in_memory().expect("open"));
    all[0].task_add(&json!({ "title": "same" })).expect("add");
    merge_into(&all[1], &all[0]);
    merge_into(&all[2], &all[0]);
    for e in &all {
        for name in ["shared", "other"] {
            e.project_create(&json!({ "name": name })).expect("project");
        }
        link(e, ends);
    }
    for (into, from) in [(0, 1), (0, 2), (1, 0), (2, 0)] {
        merge_into(&all[into], &all[from]);
    }
    tick(&[&all[0], &all[1], &all[2]]);
    all
}

#[test]
fn a_removed_link_to_a_project_joined_by_name_stays_removed() {
    for ends in PROJECT_ENDS {
        for (by, other) in [(0, 1), (1, 0)] {
            let all = joined_by_name(ends);
            assert_eq!(all.each_ref().map(|e| links(e).len()), [1; 3], "{ends:?}");
            unlink(&all[by]);
            merge_into(&all[other], &all[by]);
            assert!(links(&all[other]).is_empty(), "{ends:?}, by {by}");
            merge_into(&all[by], &all[other]);
            assert!(links(&all[by]).is_empty(), "{ends:?}, by {by}: back");
            // One that hears of it from the store it did not happen in.
            merge_into(&all[2], &all[other]);
            assert!(links(&all[2]).is_empty(), "{ends:?}, by {by}: the third");
        }
    }
}

#[test]
fn a_link_to_a_joined_project_made_again_outlives_an_older_removal() {
    for ends in PROJECT_ENDS {
        for (by, other) in [(0, 1), (1, 0)] {
            let all = joined_by_name(ends);
            unlink(&all[by]);
            tick(&[&all[by]]);
            unlink(&all[other]);
            link(&all[other], ends);
            for (into, from) in [(other, by), (by, other), (2, by), (other, by)] {
                merge_into(&all[into], &all[from]);
                assert_eq!(links(&all[into]).len(), 1, "{ends:?}, {into} from {from}");
            }
        }
    }
}

/// A store that took the removal in before this was fixed holds its event with
/// the project id of the other store, and still has the link.
#[test]
fn a_removal_that_an_older_merge_filed_under_the_other_project_is_applied_later() {
    let [a, b, c] = joined_by_name(["project:shared", "task:1"]);
    unlink(&b);
    let doc = b.store_export(&json!({})).unwrap();
    let events = doc["events"].as_array().unwrap().iter();
    let removal = events.into_iter().find(|e| e["op"] == "link.remove");
    let removal = removal.expect("the removal");
    let text = |key: &str| removal[key].as_str().unwrap();
    a.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts) \
             VALUES (?1, 'link', ?2, 'link.remove', ?3, ?4)",
            params![
                text("id"),
                text("entity_id"),
                removal["payload"].to_string(),
                text("ts")
            ],
        )
        .unwrap();
    assert_eq!(links(&a).len(), 1);
    merge_into(&a, &b);
    assert!(links(&a).is_empty());
    merge_into(&c, &a);
    assert!(links(&c).is_empty(), "and it is passed on");
}
