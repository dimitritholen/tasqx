//! The D160 knowledge graph: the node reference every graph surface resolves,
//! and the explicit `link.*` family that persists edges between nodes.
//!
//! # Why a node reference is not a task ref
//!
//! Every other method here names ONE kind of thing, so `resolve_ref` can answer
//! "which task" from a bare integer or a uuid and be done. A graph edge spans
//! four kinds — a task, a memory doc, an annotation, a project — so a bare uuid
//! is ambiguous and a bare integer is not. [`Engine::parse_node_ref_on`] is the
//! one place that ambiguity is settled, and it is settled once: `graph.query`'s
//! `root` and both ends of a link go through it, so a reference that works on
//! one cannot be refused by the other.

use super::*;

mod answer;
mod expand;
mod graph_params;
mod graph_query;
mod inferred;
mod link_add;
mod link_list;
mod link_rows;
mod load;
mod node;
mod node_ref;
mod projection;
mod selects;

pub use link_rows::LINK_RELATIONS;
pub(super) use link_rows::{insert_link, link_row, link_tasks, LINK_COLS};
pub(super) use node::node_id;
pub use node::NodeType;
pub(super) use node_ref::node_exists;
