//! What the two reads of `task.list` share: the rows, their scope and the window.

use super::*;

/// Sort `rows` by `cmp` and keep the window `offset..offset + limit` (#13).
///
/// Only the rows that can land in the window are sorted: `next` asks for one
/// row of thousands. `cmp` must be a total order (`compare_by` ends on a
/// tiebreak that never calls two tasks equal), so selecting the first
/// `offset + limit` and sorting those is the same window a full sort gives.
pub(super) fn sort_window<T>(
    rows: &mut Vec<T>,
    offset: usize,
    limit: usize,
    mut cmp: impl FnMut(&T, &T) -> std::cmp::Ordering,
) {
    let end = offset.saturating_add(limit);
    if end < rows.len() {
        rows.select_nth_unstable_by(end, &mut cmp);
        rows.truncate(end);
    }
    rows.sort_by(&mut cmp);
    rows.drain(..offset.min(rows.len()));
    rows.truncate(limit);
}

/// A row `task.list` returns: the snapshot, its token totals, its live claim.
pub(super) type ListRow = (
    TaskSnapshot,
    crate::tokens::TokenTotals,
    Option<(String, String)>,
);

/// A `task.list` window: the returned rows, how many rows matched, and the
/// id → short id map a `depends_on` projection names edges by (empty otherwise).
pub(super) type ListWindow = (Vec<ListRow>, usize, HashMap<String, i64>);

/// The facts `task.list` decides a row by, beside the filter itself.
pub(super) struct ListScope<'a> {
    pub(super) filter: &'a Filter,
    /// The caller when the list chooses work (an `actor` and `@working`).
    pub(super) choosing_for: Option<&'a str>,
    pub(super) now: Timestamp,
}

/// A snapshot's live claim as the owned `(holder, expiry)` pair a listed row
/// carries (D236).
pub(super) fn live_claim_pair(snapshot: &TaskSnapshot) -> Option<(String, String)> {
    snapshot
        .live_claim()
        .zip(snapshot.live_claim_expires())
        .map(|(by, until)| (by.to_string(), until.to_string()))
}
