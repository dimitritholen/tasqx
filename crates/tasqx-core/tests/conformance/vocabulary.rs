//! The words a frozen shape is written in, a key with its type and whether it may
//! be null or absent, and the walk that holds an answer to one.

use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// The JSON type a frozen key is pinned to.
///
/// Coarse on purpose: this is a wire contract, and what a client breaks on is a
/// string that became a number or an object that became an array, not the
/// difference between `3` and `3.0`. `Object` and `Array` carry an optional
/// nested shape (see [`Field::inner`]) for the cases where the row *is* the
/// contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ty {
    Str,
    /// An integer. `u64` and `i64` both count — serde_json picks by sign, and a
    /// count that crosses zero must not read as a type change.
    Int,
    /// Any number. Used where the value is a computed float (`urgency`, the
    /// bm25 `rank`) and an exact-integer sample would serialize as `Int`.
    Num,
    Bool,
    Array,
    Object,
}

impl Ty {
    fn matches(self, v: &Value) -> bool {
        match self {
            Ty::Str => v.is_string(),
            Ty::Int => v.is_i64() || v.is_u64(),
            Ty::Num => v.is_number(),
            Ty::Bool => v.is_boolean(),
            Ty::Array => v.is_array(),
            Ty::Object => v.is_object(),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Ty::Str => "string",
            Ty::Int => "integer",
            Ty::Num => "number",
            Ty::Bool => "boolean",
            Ty::Array => "array",
            Ty::Object => "object",
        }
    }
}

/// One frozen key of a response object.
#[derive(Clone, Copy)]
pub(super) struct Field {
    pub(super) key: &'static str,
    pub(super) ty: Ty,
    /// `null` is a legal value for this key. Part of the contract, not laxity:
    /// `previous`, `current_default` and `completed` are documented as always
    /// present and sometimes null, which is exactly what a client must be able
    /// to rely on — "absent" and "null" are different answers and §4 picks one
    /// per key.
    pub(super) null_ok: bool,
    /// The key may be absent entirely. Reserved for keys the engine emits
    /// conditionally (`spawned`, `tokens_hint`, `tracked_seconds`), each of
    /// which has a documented reason to be conditional.
    pub(super) optional: bool,
    /// For `Object`: the nested shape. For `Array`: the shape of every element.
    ///
    /// A list of groups rather than one slice, so a shape can be *composed* the
    /// way the engine composes it — `list_row_json` is `task_to_json` plus
    /// `blocked`, and this file says that instead of repeating twenty key names.
    ///
    /// Empty means "not descended into". That is a deliberate hole wherever it
    /// appears, and each one is argued at the declaration site.
    pub(super) inner: Shape,
}

/// A composed object shape: every field of every group, as one flat key set.
pub(super) type Shape = &'static [&'static [Field]];
const NO_INNER: Shape = &[];
pub(super) const fn req(key: &'static str, ty: Ty) -> Field {
    Field {
        key,
        ty,
        null_ok: false,
        optional: false,
        inner: NO_INNER,
    }
}

/// Always present, may be `null`.
pub(super) const fn nul(key: &'static str, ty: Ty) -> Field {
    Field {
        null_ok: true,
        ..req(key, ty)
    }
}

/// May be absent; when present it is not `null`.
pub(super) const fn opt(key: &'static str, ty: Ty) -> Field {
    Field {
        optional: true,
        ..req(key, ty)
    }
}
pub(super) const fn req_of(key: &'static str, ty: Ty, inner: Shape) -> Field {
    Field {
        inner,
        ..req(key, ty)
    }
}

/// Always present, may be `null`; when it is not, it carries `inner`.
pub(super) const fn nul_of(key: &'static str, ty: Ty, inner: Shape) -> Field {
    Field {
        inner,
        ..nul(key, ty)
    }
}

/// May be absent; when present it is not `null` and its rows carry `inner`.
///
/// The combination is not decoration: `store.export`'s `tokens` is conditional
/// (omitted when a task has no measurement) *and* a row shape, and it was
/// declared nowhere at all until a review caught it — which left a rename of
/// that key green through this whole suite.
pub(super) const fn opt_of(key: &'static str, ty: Ty, inner: Shape) -> Field {
    Field {
        inner,
        ..opt(key, ty)
    }
}

/// Walk `shape` (all groups, as one flat key set) against `value`.
///
/// Three failures, each named with the JSON path so a red run points at the key
/// rather than at the method:
///  * a required key is missing — the rename/removal half of a breaking change;
///  * a key's type moved;
///  * a key is present that no group declares — the *addition* half, which is
///    how a rename is told apart from a deletion, and how a genuinely additive
///    field is forced to be written down here rather than shipping unrecorded.
pub(super) fn check_shape(value: &Value, shape: Shape, path: &str) {
    let obj = value
        .as_object()
        .unwrap_or_else(|| panic!("{path}: the v1 contract makes this a JSON object, got {value}"));

    let mut declared: BTreeSet<&str> = BTreeSet::new();
    for group in shape {
        for f in *group {
            assert!(
                declared.insert(f.key),
                "{path}.{}: declared twice in this shape — a duplicate satisfies every count \
                 while covering one key less than it looks like it does",
                f.key
            );
            check_field(obj, f, path);
        }
    }

    let extra: Vec<&str> = obj
        .keys()
        .filter(|k| !declared.contains(k.as_str()))
        .map(String::as_str)
        .collect();
    assert!(
        extra.is_empty(),
        "{path}: the response carries {extra:?}, which the frozen v1 shape does not declare. \
         Adding a field is allowed by the freeze — but it has to JOIN the shape in \
         tests/conformance/, because a shape that tolerates unknown keys cannot tell an \
         addition from a rename: a rename shows up as one key missing AND one key added, and \
         only this half sees the second one."
    );
}

fn check_field(obj: &Map<String, Value>, f: &Field, path: &str) {
    let key = f.key;
    match obj.get(key) {
        None if f.optional => {}
        None => panic!(
            "{path}.{key}: the frozen v1 shape requires this key and the response does not carry \
             it. Present keys: {:?}. Removing or renaming a response field is a BREAKING change \
             to API v1 — restore the name, or bump dispatch::API_VERSION to \"2\" and rewrite \
             this suite against it.",
            obj.keys().collect::<Vec<_>>()
        ),
        Some(Value::Null) if f.null_ok => {}
        Some(Value::Null) => panic!(
            "{path}.{key}: null is not a value this key may take — v1 pins it as {}, always \
             present and never null. A key that starts answering null is a silent behaviour \
             change for every client that does not check.",
            f.ty.name()
        ),
        Some(v) => {
            assert!(
                f.ty.matches(v),
                "{path}.{key}: v1 pins this key as {}, and the response carries {v}. A type \
                 change on a live key breaks clients without breaking any behaviour test.",
                f.ty.name()
            );
            if f.inner.is_empty() {
                return;
            }
            match f.ty {
                Ty::Object => check_shape(v, f.inner, &format!("{path}.{key}")),
                Ty::Array => {
                    let arr = v.as_array().expect("type-checked as an array above");
                    // A fixture that stopped producing rows would leave every
                    // nested key below unchecked while the suite stayed green —
                    // the guard-that-guards-nothing failure this project has
                    // paid for. So the fixture, not the shape, is what fails.
                    assert!(
                        !arr.is_empty(),
                        "{path}.{key}: this array's ROW shape is frozen, and the fixture produced \
                         no rows — so nothing under it was checked. Fix the case's setup so it \
                         emits at least one element."
                    );
                    for (i, el) in arr.iter().enumerate() {
                        check_shape(el, f.inner, &format!("{path}.{key}[{i}]"));
                    }
                }
                other => panic!(
                    "{path}.{key}: a nested shape was declared under a {} — only object and \
                     array can carry one",
                    other.name()
                ),
            }
        }
    }
}
