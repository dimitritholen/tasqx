//! What a `task.list` call asks for beside its filter.

use super::list::resolve_task_list_limit;
#[cfg(doc)]
use super::list::{DEFAULT_TASK_LIST_LIMIT, MAX_TASK_LIST_LIMIT};
use super::*;

/// What a `task.list` call asks for beside its filter.
///
/// Read before the load: projecting `depends_on` (or `tokens`, #215) is the one
/// thing that makes this reader need a side table, and `-tokens` needs the same
/// one, so the gate sees `fields` and `sort` together.
pub(super) struct ListAsk {
    /// D236: a list chooses work — and leaves out what someone ELSE holds a
    /// live claim on — only when it names its `actor` AND asks for `@working`.
    /// Every other list (`@claimed`, `status:active`, any filter without
    /// `@working`, any list with no actor) is a view.
    pub(super) caller: Option<String>,
    pub(super) fields: Option<Vec<String>>,
    pub(super) sort_keys: Vec<SortKey>,
    /// The window: offset first, then limit. Both are optional and the pair is
    /// meaningless without the stable tiebreak `compare_by` ends on — a page
    /// walked over an order that varies between calls shows a row twice or
    /// skips it, and nothing about the response would say so.
    pub(super) offset: usize,
    /// D110: [`DEFAULT_TASK_LIST_LIMIT`] when none was named, and an explicit
    /// one clamped to [`MAX_TASK_LIST_LIMIT`] rather than honoured as named, so
    /// a caller cannot opt back into an unbounded response by spelling a large
    /// number.
    pub(super) limit: u64,
}

/// Read what `p` asks for. A name of its own, because the check of the accepted
/// keys knows a fn by its bare name.
pub(super) fn list_ask(p: &Value) -> Result<ListAsk, ApiError> {
    Ok(ListAsk {
        caller: opt_str_nonempty(p, "actor")?,
        fields: parse_fields(p)?,
        sort_keys: parse_sort(p)?,
        offset: opt_u64(p, "offset")?.unwrap_or(0) as usize,
        limit: resolve_task_list_limit(p)?,
    })
}

impl ListAsk {
    /// Whether `fields` names `key`.
    pub(super) fn names(&self, key: &str) -> bool {
        self.fields
            .as_ref()
            .is_some_and(|keys| keys.iter().any(|k| k == key))
    }

    pub(super) fn want_deps(&self) -> bool {
        crate::engine::fields_want_depends_on(self.fields.as_ref())
    }

    /// The projection and the sort both need the measurements, but only the
    /// projection means the row promises to CARRY them — sorting by spend is
    /// silent about the numbers, as sorting by `priority` puts no rank in the
    /// row.
    pub(super) fn want_tokens(&self) -> bool {
        crate::engine::fields_want_tokens(self.fields.as_ref())
            || self.sort_keys.iter().any(|k| k.key == "tokens")
    }

    /// D275: a projection that does not name `tags` never reads the page's
    /// tags, on either path.
    pub(super) fn want_tags(&self) -> bool {
        self.fields.is_none() || self.names("tags")
    }
}
