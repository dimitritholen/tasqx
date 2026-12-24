use std::collections::{BTreeMap, BTreeSet};

use tasqx_core::response_docs::{self as d, FieldDoc};

use super::rows::{occurrences, same_contract, spelling};
use super::*;
use crate::docs::params::FIELD_ROW;
use crate::docs::tests::{attribute, page};

mod engine;

/// Keys that sit inside an object and describe the RESPONSE rather than the
/// thing: which page of a task's notes came back. They belong to no object
/// page, and every one of them must still be met by the walk below.
const PAGING_KEYS: [&str; 3] = [
    "annotations_total",
    "annotations_offset",
    "annotations_next_offset",
];

/// The methods that act on no single object and answer with none.
const NO_OBJECT: [&str; 8] = [
    "report.summary",
    "report.outcomes",
    "store.import",
    "core.capabilities",
    "otlp.status",
    "sync.status",
    "sync.start",
    "sync.automatic",
];

/// The groups of a method's response by the path they sit at.
type Groups = Vec<&'static [FieldDoc]>;

/// The pages that own `group`, with the prefix they spell it under.
fn owners_of(group: &[FieldDoc]) -> Vec<(&'static Object, &'static str)> {
    let mut out = Vec::new();
    for o in OBJECTS.iter() {
        let own = o.groups.iter().filter(|(_, _, g)| same_group(group, g));
        out.extend(own.map(|(_, prefix, _)| (o, *prefix)));
    }
    out
}

/// Every place an object sits in a response: a path where at least one group
/// is on an object's page.
fn positions() -> Vec<(&'static str, &'static str, Groups)> {
    let mut out = Vec::new();
    for (method, ..) in tasqx_core::PARAMS {
        let mut by_path: BTreeMap<&'static str, Groups> = BTreeMap::new();
        for (path, group) in d::result_shape(method) {
            by_path.entry(path).or_default().push(group);
        }
        by_path.retain(|_, groups| groups.iter().any(|g| !owners_of(g).is_empty()));
        out.extend(
            by_path
                .into_iter()
                .map(|(path, groups)| (*method, path, groups)),
        );
    }
    out
}

/// Every key at such a place is a row of exactly one object's page, and a
/// paging key of none. A group put on no page fails, and so does one on two.
///
/// It cannot see a place whose groups are all on no page: a new kind of row is
/// a new object, and that is for a person to decide.
#[test]
fn every_object_field_is_on_exactly_one_object_page() {
    let positions = positions();
    let mut paging: BTreeSet<&str> = BTreeSet::new();
    for (method, path, groups) in &positions {
        for f in groups.iter().flat_map(|g| g.iter()) {
            let holding = groups.iter().filter(|g| g.iter().any(|x| x.key == f.key));
            let owners: Vec<_> = holding.flat_map(|g| owners_of(g)).collect();
            let pages: BTreeSet<&str> = owners.iter().map(|(o, _)| o.id).collect();
            let is_paging = PAGING_KEYS.contains(&f.key);
            assert_eq!(
                pages.len(),
                usize::from(!is_paging),
                "`{method}` {path}.{}: {pages:?}",
                f.key
            );
            if is_paging {
                paging.insert(f.key);
            }
            for (o, prefix) in owners {
                assert_row(o, &spelling(prefix, path, f.key), f, method);
            }
        }
    }
    assert_eq!(paging, PAGING_KEYS.into_iter().collect());
    assert!(
        positions.len() > 20,
        "only {} places walked",
        positions.len()
    );
}

/// The page of `o` has a row `name` with the contract `method` answers with.
fn assert_row(o: &Object, name: &str, f: &FieldDoc, method: &str) {
    let fits = |r: &FieldRow| {
        let labelled = r.contexts.is_empty() || r.contexts.contains(&method);
        r.name == name && same_contract(r.field, f) && labelled
    };
    assert!(
        field_rows(o).iter().any(fits),
        "`{}` has no `{name}` row for `{method}`",
        o.id
    );
    assert!(
        !rows_named(o.id, &esc(name)).is_empty(),
        "`{}` does not show `{name}`",
        o.id
    );
}

/// The rows of one page that are about `field`.
fn rows_named(id: &str, field: &str) -> Vec<&'static str> {
    let head = format!("<code class=\"fname\">{field}</code>");
    page(id)
        .split(FIELD_ROW)
        .skip(1)
        .map(|r| r.split("</tr>").next().unwrap_or(r))
        .filter(|r| r.contains(&head))
        .collect()
}

/// The one row of `field` that says it is about `method`.
fn row_for(id: &str, field: &str, method: &str) -> &'static str {
    let link = format!("href=\"#api-{method}\"");
    let rows = rows_named(id, field);
    let mut about = rows.iter().filter(|r| r.contains(&link));
    let row = about
        .next()
        .unwrap_or_else(|| panic!("`{id}`: no `{field}` row for {method}"));
    assert!(
        about.next().is_none(),
        "`{id}`: two `{field}` rows for {method}"
    );
    row
}

/// `store.export` leaves `active_since` and `tokens` out where `task.get` sends
/// them. The page once gave the first contract alone.
#[test]
fn a_field_whose_contract_differs_by_response_shows_each_variant() {
    let missing = "<em>can be missing</em>";
    let live = row_for("obj-task", "active_since", "task.get");
    assert!(live.contains("<em>can be null</em>"), "{live}");
    assert!(row_for("obj-task", "active_since", "store.export").contains(missing));
    assert!(!row_for("obj-measurement", "tokens", "task.get").contains("<em>"));
    assert!(row_for("obj-measurement", "tokens", "store.export").contains(missing));
    assert!(!row_for("obj-annotation", "annotations", "task.get").contains("<em>"));
    let export = row_for("obj-annotation", "annotations", "store.export");
    assert!(
        export.contains("unpaged") && !export.contains("annotations_offset"),
        "{export}"
    );

    let [id] = rows_named("obj-task", "id")[..] else {
        panic!("one contract, one row")
    };
    assert!(
        !id.contains("href=\"#api-"),
        "a single contract is labelled"
    );
}

/// `task.done` answers with blockers under `blocked_by[]`, not under the prefix
/// the page uses for the rest.
#[test]
fn a_group_reused_at_another_path_is_spelled_where_it_sits() {
    for (id, spelled, method, elsewhere) in [
        (
            "obj-dependency",
            "blocked_by[].short_id",
            "task.done",
            "unmet_blockers[].short_id",
        ),
        (
            "obj-annotation",
            "removed.id",
            "annotation.remove",
            "annotations_removed[].id",
        ),
    ] {
        assert_eq!(rows_named(id, spelled).len(), 1, "`{spelled}`");
        row_for(id, spelled, method);
        let link = format!("href=\"#api-{method}\"");
        assert!(
            rows_named(id, elsewhere).iter().all(|r| !r.contains(&link)),
            "`{elsewhere}`"
        );
    }
}

/// Every group an object page lists is really in some response, so a page
/// cannot document a row no method emits.
#[test]
fn every_listed_group_is_in_a_response_shape() {
    for o in OBJECTS.iter() {
        for (_, _, g) in o.groups {
            assert!(
                tasqx_core::PARAMS
                    .iter()
                    .any(|(m, ..)| d::result_shape(m).iter().any(|(_, sg)| same_group(sg, g))),
                "`{}` lists a group no response carries",
                o.id
            );
        }
    }
}

/// The operations an object's page lists.
fn operations_on(id: &str) -> BTreeSet<&'static str> {
    let ops = page(id)
        .split_once(&format!("id=\"{id}-ops\""))
        .expect("an operations part")
        .1;
    attribute(ops, "href=\"#api-").into_iter().collect()
}

#[test]
fn object_pages_and_method_pages_link_both_ways() {
    let mut links = 0;
    for (method, ..) in tasqx_core::PARAMS {
        let page = page(&format!("api-{method}"));
        let named: BTreeSet<&str> = attribute(page, "href=\"#obj-").into_iter().collect();
        for o in OBJECTS.iter() {
            let there = operations_on(o.id).contains(method);
            let back = named.contains(o.id.trim_start_matches("obj-"));
            assert_eq!(there, back, "`{}` and `{method}` link one way", o.id);
            links += usize::from(there);
        }
    }
    assert!(links > 40, "only {links} links");
    assert!(OBJECTS.iter().all(|o| !operations_on(o.id).is_empty()));
}

/// The namespace table is the one hand list: every prefix is a real group
/// of the API page, and the methods it leaves objectless are named.
#[test]
fn only_the_expected_methods_act_on_no_object() {
    let groups: BTreeSet<&str> = tasqx_core::PARAMS
        .iter()
        .map(|(m, ..)| group_of(m))
        .collect();
    for o in OBJECTS.iter() {
        for ns in o.namespaces {
            assert!(
                groups.contains(ns),
                "`{}` names namespace `{ns}`, which has no method",
                o.id
            );
        }
    }
    let orphans: BTreeSet<&str> = tasqx_core::PARAMS
        .iter()
        .map(|(m, ..)| *m)
        .filter(|m| objects_of(m).is_empty())
        .collect();
    assert_eq!(orphans, NO_OBJECT.into_iter().collect());
}

/// Every page shows an example, and every key the example carries is a
/// documented field of some object page or a paging key.
#[test]
fn every_example_carries_only_documented_fields() {
    let names: BTreeSet<String> = OBJECTS
        .iter()
        .flat_map(|o| field_rows(o).into_iter().map(|r| r.name))
        .collect();
    for o in OBJECTS.iter() {
        let v = example_value(o);
        let map = v
            .as_object()
            .unwrap_or_else(|| panic!("`{}`'s example is not an object", o.id));
        assert!(!map.is_empty(), "`{}`'s example is empty", o.id);
        for k in map.keys() {
            assert!(
                names.contains(k) || PAGING_KEYS.contains(&k.as_str()),
                "`{}`'s example carries `{k}`, which no object page documents",
                o.id
            );
        }
    }
}

/// A search hit links the Memory page without its fields becoming fields of a
/// document. A group that is only linked is on no page's list, and is real.
#[test]
fn a_method_answering_with_memory_hits_links_the_memory_page() {
    for method in ["task.brief", "memory.search"] {
        assert!(operations_on("obj-memory").contains(method), "`{method}`");
    }
    for field in ["snippet", "rank"] {
        assert!(rows_named("obj-memory", field).is_empty(), "`{field}`");
    }
    for o in OBJECTS.iter() {
        for g in o.linked {
            assert!(
                owners_of(g).is_empty(),
                "`{}` links a group some page owns",
                o.id
            );
            assert!(
                !occurrences(g).is_empty(),
                "`{}` links a group no response has",
                o.id
            );
        }
    }
}

#[test]
fn every_field_of_an_object_is_a_row() {
    for o in OBJECTS.iter() {
        assert_eq!(
            fields(o).matches(FIELD_ROW).count(),
            field_rows(o).len(),
            "`{}`",
            o.id
        );
    }
}
