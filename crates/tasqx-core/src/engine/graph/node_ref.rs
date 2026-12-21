//! From a node reference as a caller spells it to the row it names.

use super::node::Node;
use super::*;

impl Engine {
    /// Resolve one node reference against `conn`'s view of the store.
    ///
    /// Takes `&Connection` so a mutation can pass its IMMEDIATE transaction and
    /// have the endpoint check share the write-locked snapshot of its own
    /// INSERT — `require_live_project`'s trick, and the reason a link cannot be
    /// written against a doc a concurrent `memory.remove` is deleting.
    ///
    /// The grammar, in the order it is tried:
    ///
    ///  * an integer, or a string that parses as one — a task short id;
    ///  * `<type>:<rest>`, where `<type>` is a [`NodeType`] and `<rest>` is a
    ///    uuid (or a short id for `task:`, or a name for `project:`);
    ///  * a bare uuid, probed against each kind in [`NodeType::ALL`] order.
    ///
    /// An unrecognized prefix or a string that is none of these is a
    /// `bad_request`; a well-formed reference naming nothing is a `not_found`
    /// quoting it back. That split is `require_uuid_shape`'s (engine/memory/get.rs)
    /// and exists for the same reason: exit 2 and exit 4 let a script branch
    /// without parsing JSON, so "you typed it wrong" and "it is not here" must
    /// not share one.
    pub(super) fn parse_node_ref_on(&self, conn: &Connection, r: &Value) -> Result<Node, ApiError> {
        if let Some(n) = r.as_i64() {
            return Ok((NodeType::Task, self.task_by_short_on(conn, n)?.id));
        }
        let Some(s) = r.as_str() else {
            return Err(ApiError::bad_request(format!(
                "a node reference must be an integer or a string, but {} was given ({r}) — \
                 send a short id like 42, a uuid, or `<{}>:<id>`",
                crate::params::type_of(r),
                NodeType::accepted()
            )));
        };
        if let Ok(n) = s.parse::<i64>() {
            return Ok((NodeType::Task, self.task_by_short_on(conn, n)?.id));
        }
        if let Some((prefix, rest)) = s.split_once(':') {
            let Some(ty) = NodeType::parse(prefix) else {
                return Err(ApiError::bad_request(format!(
                    "`{prefix}` is not a node type in {s:?} — expected one of {}",
                    NodeType::accepted()
                )));
            };
            return self.resolve_node_of(conn, ty, rest, s);
        }
        if Uuid::parse_str(s).is_ok() {
            // A bare uuid says nothing about which table it came from, so the
            // store is asked. The order is NodeType::ALL's, and it is not a
            // tie-break rule dressed up as a lookup: a v4/v7 collision across
            // two of these tables is not a case anybody has to arbitrate.
            for ty in NodeType::ALL {
                if node_exists(conn, ty, s)? {
                    return Ok((ty, s.to_string()));
                }
            }
            return Err(ApiError::not_found(
                format!(
                    "no task, memory doc, annotation or project with id {s} — prefix the \
                     reference (`memory:{s}`) to say which was meant"
                ),
                Some(json!({ "ref": s })),
            ));
        }
        Err(ApiError::bad_request(format!(
            "`{s}` is not a node reference — expected a task short id like 42, a uuid, or \
             `<{}>:<id>`",
            NodeType::accepted()
        )))
    }

    /// The `<type>:<rest>` half of [`Engine::parse_node_ref_on`], split out so
    /// the grammar above reads as the three shapes it is.
    fn resolve_node_of(
        &self,
        conn: &Connection,
        ty: NodeType,
        rest: &str,
        whole: &str,
    ) -> Result<Node, ApiError> {
        let missing = || {
            ApiError::not_found(
                format!("no {} with reference {whole}", ty.as_str()),
                Some(json!({ "ref": whole })),
            )
        };
        match ty {
            // `task:42` as well as `task:<uuid>`: the prefix says which kind of
            // node, not which spelling, and refusing the short id here while
            // accepting a bare `42` would be a distinction nobody can predict.
            NodeType::Task => match rest.parse::<i64>() {
                Ok(n) => Ok((NodeType::Task, self.task_by_short_on(conn, n)?.id)),
                Err(_) => {
                    require_node_uuid(ty, rest, whole)?;
                    Ok((NodeType::Task, self.task_by_id_on(conn, rest)?.id))
                }
            },
            // A project is the one node with a human name of its own, and that
            // name is what every task stores, so `project:work` has to work.
            // The uuid is tried first: a project NAMED like a uuid would
            // otherwise shadow the row with that id.
            NodeType::Project => {
                if Uuid::parse_str(rest).is_ok() && node_exists(conn, ty, rest)? {
                    return Ok((ty, rest.to_string()));
                }
                let id: Option<String> = conn
                    .query_row(
                        "SELECT id FROM projects WHERE name = ?1",
                        params![rest],
                        |r| r.get(0),
                    )
                    .optional()?;
                id.map(|id| (ty, id)).ok_or_else(missing)
            }
            NodeType::Memory | NodeType::Annotation => {
                require_node_uuid(ty, rest, whole)?;
                match node_exists(conn, ty, rest)? {
                    true => Ok((ty, rest.to_string())),
                    false => Err(missing()),
                }
            }
        }
    }
}

/// One required node-reference param, present and not null — `link.add`'s two
/// endpoints and `graph.query`'s `root`.
///
/// Its own function rather than `req_str`, because a node reference is legally
/// an integer as well as a string — the same reason `dependency.add` reaches
/// for `p.get("depends_on")` instead. Deliberately NOT named `*ref_param`:
/// `dispatch`'s accepted-key guard matches a helper call by substring, and a
/// name ending in `ref_param(` would make its callers look like they read
/// `ref`.
pub(super) fn required_node_ref<'a>(p: &'a Value, key: &str) -> Result<&'a Value, ApiError> {
    p.get(key)
        .filter(|v| !v.is_null())
        .ok_or_else(|| ApiError::bad_request(format!("missing required field: {key}")))
}

/// Does a row of this kind exist with this id?
///
/// The table and column are literals chosen by the match, never caller text.
/// An annotation `annotation.remove` tombstoned (D113) does not count: every
/// other reader of `annotations` treats `removed IS NULL` as "the row is
/// here" (`task/annotations.rs`'s listings, `relationships/`'s own guards), and a node
/// existence check that disagreed would let `link.add` and `store.import`
/// (D181) attach an edge to a row that is a corpse everywhere else — an edge
/// D181's own export then drops on the next round trip, so import refuses it
/// up front instead of writing a link that cannot survive a backup.
pub(in crate::engine) fn node_exists(
    conn: &Connection,
    ty: NodeType,
    id: &str,
) -> Result<bool, ApiError> {
    let sql = match ty {
        NodeType::Task => "SELECT 1 FROM tasks WHERE id = ?1",
        NodeType::Memory => "SELECT 1 FROM docs WHERE id = ?1",
        NodeType::Annotation => "SELECT 1 FROM annotations WHERE id = ?1 AND removed IS NULL",
        NodeType::Project => "SELECT 1 FROM projects WHERE id = ?1",
    };
    Ok(conn
        .query_row(sql, params![id], |_| Ok(()))
        .optional()?
        .is_some())
}

/// A node id that can only ever be a uuid must LOOK like one before the store
/// is asked — `require_uuid_shape`'s rule (engine/memory/get.rs), extended to the
/// three prefixes that mint nothing else.
fn require_node_uuid(ty: NodeType, id: &str, whole: &str) -> Result<(), ApiError> {
    match Uuid::parse_str(id).is_ok() {
        true => Ok(()),
        false => Err(ApiError::bad_request(format!(
            "{whole} is not a {} reference: {id} is not a UUID",
            ty.as_str()
        ))),
    }
}

/// `link.add`'s `expected_rev` guard, on the endpoints that carry a `rev`.
///
/// An annotation and a project have no revision counter, so there is nothing to
/// compare and the guard passes — stated here once rather than at the call
/// site, so the two halves of the rule cannot drift apart.
pub(super) fn check_node_rev(
    conn: &Connection,
    node: &Node,
    expected: i64,
) -> Result<(), ApiError> {
    let (what, sql) = match node.0 {
        NodeType::Task => ("task", "SELECT rev FROM tasks WHERE id = ?1"),
        NodeType::Memory => ("doc", "SELECT rev FROM docs WHERE id = ?1"),
        NodeType::Annotation | NodeType::Project => return Ok(()),
    };
    let current: i64 = conn.query_row(sql, params![node.1], |r| r.get(0))?;
    if current == expected {
        return Ok(());
    }
    Err(ApiError::new(
        crate::ErrorCode::Conflict,
        format!(
            "expected_rev {expected} but {what} {} is at rev {current}: re-read it and retry \
             with expected_rev {current}",
            node_id(node)
        ),
        Some(json!({ "expected": expected, "current": current, "node": node_id(node) })),
    ))
}
