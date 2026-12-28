//! What hangs off a task and is written through it: its tags, checks,
//! annotations and dependencies, one file each. The two `_ref` files read which
//! check or annotation a call names.

use super::*;

mod annotation_ref;
mod annotation_removal;
mod annotations;
mod check_ref;
mod checks;
mod dependencies;
pub(in crate::engine) mod tags;

pub(super) use annotation_removal::scrub_annotation;
pub(super) use check_ref::{check_id_on, no_such_check, CheckRef};
pub use checks::CHECK_STATES;
