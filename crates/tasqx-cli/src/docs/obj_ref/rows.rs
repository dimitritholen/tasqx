//! The rows of an object's field tables.

use tasqx_core::response_docs::{self as d, FieldDoc};

use super::objects::Object;

/// Two groups are the same group when they carry the same rows. Compared by
/// content, because a `const` slice has no address it is guaranteed to keep.
pub(super) fn same_group(a: &[FieldDoc], b: &[FieldDoc]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.key == y.key && x.desc == y.desc)
}

/// One row of an object's field table.
pub(in crate::docs) struct FieldRow {
    pub(in crate::docs) caption: &'static str,
    /// The field as the page names it: the group's page prefix plus its key.
    /// Variants of one field share it.
    pub(in crate::docs) base: String,
    /// The field as the responses in `contexts` spell it — `base`, unless a
    /// response carries the group under a container of its own.
    pub(in crate::docs) name: String,
    pub(in crate::docs) field: &'static FieldDoc,
    /// The methods whose responses carry this spelling and contract of the
    /// field, in `PARAMS` order. Empty when the field has one spelling and one
    /// contract everywhere, so only a field that really differs is labelled.
    pub(in crate::docs) contexts: Vec<&'static str>,
}

/// The same field, the same contract: type, nullability, optionality and
/// description all equal.
pub(super) fn same_contract(a: &FieldDoc, b: &FieldDoc) -> bool {
    a.ty == b.ty && a.null_ok == b.null_ok && a.optional == b.optional && a.desc == b.desc
}

/// Every `(method, path)` whose documented response carries `group`, in
/// `PARAMS` order.
pub(super) fn occurrences(group: &[FieldDoc]) -> Vec<(&'static str, &'static str)> {
    tasqx_core::PARAMS
        .iter()
        .flat_map(|(m, ..)| {
            d::result_shape(m)
                .iter()
                .filter(|(_, g)| same_group(g, group))
                .map(move |(path, _)| (*m, *path))
        })
        .collect()
}

/// How a response at `path` spells a key of a group the page lists under
/// `prefix`.
///
/// An empty prefix is a field of the object itself, wherever the object sits.
/// A prefix names a container (`unmet_blockers[].`): a response carrying the
/// group inside that container spells it that way, and one carrying it
/// anywhere else spells it under its own last path segment —
/// `task.done`'s `result.blocked_by[]` gives `blocked_by[].short_id`.
pub(super) fn spelling(prefix: &str, path: &str, key: &str) -> String {
    let Some(container) = prefix.strip_suffix('.') else {
        return format!("{prefix}{key}");
    };
    if path == container || path.ends_with(&format!(".{container}")) {
        return format!("{prefix}{key}");
    }
    let last = path.rsplit('.').next().unwrap_or(path);
    format!("{last}.{key}")
}

/// A page's field rows: one per distinct spelling and contract of each field.
///
/// A later group repeating a key is the same field as another response carries
/// it. Where the spelling and the contract are identical the responses share
/// one row; where either differs — `store.export` omits `active_since` and
/// `tokens` where `task.get` sends them, `task.done` carries blocker rows under
/// `blocked_by[]` rather than `unmet_blockers[]` — each is its own row,
/// labelled with the responses that carry it, rather than the first one
/// silently standing for all. A field's variants are adjacent, in the order
/// the field first appears.
pub(super) fn field_rows(o: &Object) -> Vec<FieldRow> {
    let mut rows = carried_rows(o);
    let mut out: Vec<FieldRow> = Vec::new();
    while let Some(first) = rows.first() {
        let (caption, base) = (first.caption, first.base.clone());
        let (mut variants, rest): (Vec<FieldRow>, Vec<FieldRow>) = rows
            .into_iter()
            .partition(|r| r.caption == caption && r.base == base);
        rows = rest;
        label(&mut variants);
        out.extend(variants);
    }
    out
}

/// Name the responses of each variant of one field, or of none when it has one.
fn label(variants: &mut [FieldRow]) {
    if let [only] = variants {
        only.contexts.clear();
        return;
    }
    let rank = |m: &str| tasqx_core::PARAMS.iter().position(|(p, ..)| *p == m);
    for v in variants.iter_mut() {
        v.contexts.sort_by_key(|m| rank(m));
    }
    variants.sort_by_key(|v| v.contexts.first().and_then(|m| rank(m)));
}

/// One row per spelling and contract, with every method whose response has it.
fn carried_rows(o: &Object) -> Vec<FieldRow> {
    let mut rows: Vec<FieldRow> = Vec::new();
    for (caption, prefix, group) in o.groups {
        for (method, path) in occurrences(group) {
            for field in *group {
                let row = FieldRow {
                    caption,
                    base: format!("{prefix}{}", field.key),
                    name: spelling(prefix, path, field.key),
                    field,
                    contexts: vec![method],
                };
                merge(&mut rows, row);
            }
        }
    }
    rows
}

/// Add `row`, or its method to the row that says the same already.
fn merge(rows: &mut Vec<FieldRow>, row: FieldRow) {
    let same = rows.iter_mut().find(|r| {
        r.caption == row.caption
            && r.base == row.base
            && r.name == row.name
            && same_contract(r.field, row.field)
    });
    match same {
        Some(r) if r.contexts.contains(&row.contexts[0]) => {}
        Some(r) => r.contexts.extend(row.contexts),
        None => rows.push(row),
    }
}
