//! Response-shape documentation: one line of English per key the JSON API
//! answers with (#647).
//!
//! # Why this lives in the engine, beside the freeze
//!
//! `tests/conformance.rs` already knows every key of every response — it is the
//! contract of record, and it fails the build when a key is renamed, removed or
//! added without being written down. What it cannot hold is what a key MEANS,
//! because a test file is not linkable from `src/` and the documentation
//! generator lives in the other crate. So the descriptions live here, in the
//! same crate as the engine that emits the keys, and
//! `documented_response_shapes_match_the_freeze` asserts this module and that
//! suite describe the same shape: same keys, same types, same nullable and
//! optional flags, per method and per nested object. A field added to the
//! freeze without a description is red, and a description with no field behind
//! it is red.
//!
//! That is the whole point. A shape that can change without its description
//! changing is a stale page, and the generated reference
//! (`tasqx-cli/src/docs/api_ref.rs`) renders these tables verbatim — nothing on
//! it is retyped prose about a response somebody once read.
//!
//! # The path vocabulary
//!
//! [`result_shape`] returns `(path, group)` pairs. `result` is the envelope's
//! `result` object itself; `result.tasks[]` is the shape of every element of
//! its `tasks` array; `result.groups[].cost` is an object inside such an
//! element. Several groups may share one path — that is how a composed shape is
//! spelled, exactly as the conformance suite composes it (a task row is the
//! core task, plus its live time, plus its blocked flag), and a renderer walks
//! them as one table per path.

mod annotations;
mod checks;
mod git;
mod links;
mod memory;
mod memory_files;
mod notes;
mod projects;
mod reports;
mod service;
mod store;
mod sync;
mod task_intake;
mod task_reads;
mod task_row;
mod task_verbs;
mod tokens;

pub use annotations::*;
pub use checks::*;
pub use git::*;
pub use links::*;
pub use memory::*;
pub use memory_files::*;
pub use notes::*;
pub use projects::*;
pub use reports::*;
pub use service::*;
pub use store::*;
pub use sync::*;
pub use task_intake::*;
pub use task_reads::*;
pub use task_row::*;
pub use task_verbs::*;
pub use tokens::*;

/// One key of a response object: what it is called, what it holds, whether it
/// can be `null` or absent, and one line of what it means.
///
/// The first four are the conformance suite's own vocabulary, mirrored so the
/// guard can compare them; `desc` is the half only a human can write.
#[derive(Debug, Clone, Copy)]
pub struct FieldDoc {
    /// The JSON key, as the wire spells it.
    pub key: &'static str,
    /// `string`, `integer`, `number`, `boolean`, `array` or `object` — the same
    /// coarse names `Ty::name` gives in the conformance suite, and coarse for
    /// the same reason: a client breaks on a string that became a number, not
    /// on the difference between `3` and `3.0`.
    pub ty: &'static str,
    /// The key is always present, and `null` is one of its legal values.
    pub null_ok: bool,
    /// The key may be absent entirely.
    pub optional: bool,
    /// One line: what this key means to a caller. Markdown-free; the renderer
    /// escapes it and spells `backticked` spans as code.
    pub desc: &'static str,
}

/// Always present, never `null`.
const fn f(key: &'static str, ty: &'static str, desc: &'static str) -> FieldDoc {
    FieldDoc {
        key,
        ty,
        null_ok: false,
        optional: false,
        desc,
    }
}

/// Always present, may be `null`.
const fn n(key: &'static str, ty: &'static str, desc: &'static str) -> FieldDoc {
    FieldDoc {
        null_ok: true,
        ..f(key, ty, desc)
    }
}

/// May be absent; when present it is not `null`.
const fn o(key: &'static str, ty: &'static str, desc: &'static str) -> FieldDoc {
    FieldDoc {
        optional: true,
        ..f(key, ty, desc)
    }
}

/// A method and the groups its response is made of, as [`result_shape`]
/// answers them.
type MethodShape = (&'static str, &'static [(&'static str, &'static [FieldDoc])]);

/// The shapes of every object, each kept beside the groups it names.
const SHAPES: &[&[MethodShape]] = &[
    annotations::SHAPES,
    checks::SHAPES,
    git::SHAPES,
    links::SHAPES,
    memory::SHAPES,
    memory_files::SHAPES,
    notes::SHAPES,
    projects::SHAPES,
    reports::SHAPES,
    service::SHAPES,
    store::SHAPES,
    sync::SHAPES,
    task_intake::SHAPES,
    task_reads::SHAPES,
    task_row::SHAPES,
    task_verbs::SHAPES,
    tokens::SHAPES,
];

/// Every documented group of one method's `result`, as `(path, fields)`.
///
/// Composed the way the conformance suite composes the same shape, and checked
/// against it key for key. An unknown method answers with an empty slice rather
/// than panicking: the generator's own guard is what reports a method with no
/// documented shape, with the method's name in the message, which is more use
/// than a panic from inside a lookup.
pub fn result_shape(method: &str) -> &'static [(&'static str, &'static [FieldDoc])] {
    SHAPES
        .iter()
        .copied()
        .flatten()
        .find(|(name, _)| *name == method)
        .map_or(&[], |(_, shape)| *shape)
}
