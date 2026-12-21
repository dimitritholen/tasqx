//! What a node is: its kind, and the id it is known by outside the store.

/// The four kinds of node the graph holds (D160).
///
/// `Memory` and not `Doc`: [`Entity::Doc`](crate::types::Entity::Doc) is the event log's spelling for the
/// same row, and the two are deliberately different words because they answer
/// different questions — `event.list {entity: "doc"}` is about the audit trail
/// and `memory:<uuid>` is a position in the graph. The wire spelling here is
/// what a node id carries, and it matches the vocabulary D160 states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeType {
    /// A task row, named by short id or uuid.
    Task,
    /// A memory document (the `docs` table).
    Memory,
    /// One note on a task. Still a node after `annotation.remove`, which
    /// tombstones the row rather than deleting it (D113).
    Annotation,
    /// A project row, named by uuid or by its name.
    Project,
}

impl NodeType {
    /// Every variant, in the order a bare uuid is probed against the store.
    /// Hand-written for [`Entity::ALL`](crate::types::Entity::ALL)'s reason, and pinned by the same kind of
    /// round-trip test.
    pub const ALL: [NodeType; 4] = [
        NodeType::Task,
        NodeType::Memory,
        NodeType::Annotation,
        NodeType::Project,
    ];

    /// The wire spelling — the prefix of a node id, and the word a
    /// `node_types` filter names.
    pub fn as_str(self) -> &'static str {
        match self {
            NodeType::Task => "task",
            NodeType::Memory => "memory",
            NodeType::Annotation => "annotation",
            NodeType::Project => "project",
        }
    }

    /// The inverse of [`NodeType::as_str`], exact match only — what lets an
    /// unknown prefix be a `bad_request` naming the four instead of a lookup
    /// that finds nothing.
    pub fn parse(s: &str) -> Option<NodeType> {
        NodeType::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// The accepted set as a message fragment, built from [`NodeType::ALL`] so
    /// a refusal cannot fall behind the enum.
    pub(in crate::engine) fn accepted() -> String {
        NodeType::ALL
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A resolved node: its kind and the uuid of the row it named.
///
/// Resolved, not merely parsed — every value of this type came back from a
/// store lookup, which is what makes the `<type>:<uuid>` id it renders stable
/// and makes a missing endpoint a `not_found` at the door rather than a
/// dangling row discovered later.
pub(super) type Node = (NodeType, String);

/// The id a node is known by everywhere outside the store: `task:<uuid>`.
pub(in crate::engine) fn node_id((ty, id): &Node) -> String {
    format!("{}:{}", ty.as_str(), id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`NodeType::ALL`] carries [`Entity::ALL`]'s silent-failure mode: a
    /// dropped entry is a node kind a link can hold and no reference can name,
    /// and a duplicate satisfies the declared length while covering one kind
    /// less than it looks like it does.
    #[test]
    fn node_type_all_lists_every_variant_exactly_once_and_round_trips() {
        let mut seen: Vec<&str> = NodeType::ALL.iter().map(|t| t.as_str()).collect();
        let before = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), before, "NodeType::ALL contains a duplicate");
        assert_eq!(before, 4, "NodeType::ALL must list every variant");
        for ty in NodeType::ALL {
            assert_eq!(NodeType::parse(ty.as_str()), Some(ty));
            assert!(NodeType::accepted().contains(ty.as_str()));
        }
        assert_eq!(NodeType::parse("doc"), None, "a near-miss must not parse");
        assert_eq!(NodeType::parse(""), None);
    }
}
