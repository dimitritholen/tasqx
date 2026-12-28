//! The `sort` param of `task.list`: the keys, and the order they give.

use super::*;
use crate::datetime::local_day::clock_instant;
use crate::embed::fold_accents;

/// The keys `task.list` can sort by. A `-` prefix on any of them sorts
/// descending; the default when `sort` is omitted is `-urgency`.
///
/// Source of truth for the same reason as [`SUMMARY_GROUP_BY`], plus one this
/// list paid for directly: `compare_by` used to match these names inline and
/// fall through to "equal" for anything else, so an unknown key was accepted,
/// ignored, and answered with exit 0 — the caller sorted by a key that was
/// never applied and had no way to find out. The list was also published
/// nowhere, so there was no way to look up what a valid key even was. Both
/// halves are fixed by having one list: `parse_sort` validates against it, its
/// rejection message is built from it, and the MCP schema and the HTML guide
/// render their key lists from it.
///
/// `tokens` (#215) ranks by the saturating sum of a task's four measurement
/// buckets. That sum is never itself reported on any surface — D48/D50 forbid
/// a blended `tokens_total` output — it exists here only to produce a total
/// order for "most expensive first", the same way `priority` sorts by a rank
/// nobody reads back as a number.
///
/// `estimate` and `tracked` (#663/D173) rank by the DURATION an `estimate`
/// string or `tracked_seconds` carries, not by the string itself — an
/// `estimate` of `PT4H` must outrank `PT90M` even though `"PT4H" < "PT90M"`
/// under `str::cmp`. Neither ever has a `None` that reaches `compare_by`:
/// `estimate` is a genuine `Option`, and `tracked` reads `tracked_seconds ==
/// 0` (never started) as the same "no value" case. Both place that case LAST
/// on the sorted list REGARDLESS of `-`. So do `due` and `priority` (#775): all
/// four go through `opt_cmp_last`, which bakes `desc` into the missing-value
/// branch so the `desc` reversal below cannot flip it to first.
///
/// `title` and `project` go by letter, not by byte, and `status` by the life of
/// a task ([`Status::ALL`]), no project last (D386).
pub const SORT_KEYS: [&str; 12] = [
    "urgency", "short_id", "priority", "due", "created", "modified", "title", "project", "status",
    "tokens", "estimate", "tracked",
];

/// A single sort directive: column key + descending flag.
pub(super) struct SortKey {
    pub(super) key: String,
    pub(super) desc: bool,
}

/// Parse the `sort` param into directives, REFUSING any key `compare_by` does
/// not implement.
///
/// It used to accept anything and let `compare_by` fall through to "equal", so
/// `sort:["bogus"]` returned rows in an order the caller never asked for, with
/// exit 0 and no way to notice. Same family as D27's unknown filter token and
/// the invalid `!priority`: on a READ path nothing is lost by refusing, and
/// refusing is the only thing that turns a wrong answer into a fixable one.
pub(super) fn parse_sort(p: &Value) -> Result<Vec<SortKey>, ApiError> {
    let mut keys: Vec<SortKey> = Vec::new();
    // D32: `sort: "urgency"` (a bare string, the obvious thing to type) used to
    // vanish here, and the rows came back in an order nobody asked for.
    for s in opt_str_array(p, "sort")? {
        // Strip the direction prefix BEFORE validating, or `-bogus` would
        // slip past a check that only ever saw the raw token.
        let (key, desc) = match s.strip_prefix('-') {
            Some(rest) => (rest, true),
            None => (s.as_str(), false),
        };
        if !SORT_KEYS.contains(&key) {
            return Err(ApiError::bad_request(format!(
                "unknown sort key \"{key}\" (valid keys: {}; prefix any with `-` for descending)",
                SORT_KEYS.join(", ")
            )));
        }
        keys.push(SortKey {
            key: key.to_string(),
            desc,
        });
    }
    if keys.is_empty() {
        // The documented default, spelled from the same list it validates.
        keys.push(SortKey {
            key: SORT_KEYS[0].to_string(),
            desc: true,
        });
    }
    Ok(keys)
}

/// Two deadlines by the clock here: a day begins, or ends, with the local one, so an
/// evening in New York is before tomorrow (D382). Of two of a kind the text says it.
fn cmp_due(a: Option<&str>, b: Option<&str>, desc: bool) -> std::cmp::Ordering {
    let (Some(a), Some(b)) = (a, b) else {
        return opt_cmp_last(a, b, desc);
    };
    let is_day = |s: &str| s.ends_with("T00:00:00Z") || s.ends_with("T23:59:59Z");
    if is_day(a) == is_day(b) {
        return a.trim_end_matches('Z').cmp(b.trim_end_matches('Z'));
    }
    let at = |s: &str| parse_ts(s).map(clock_instant);
    at(a).cmp(&at(b))
}

/// Two texts by their letters: case and accents count only between texts that
/// are otherwise the same, so two projects named alike do not mix (D386).
fn cmp_text(a: &str, b: &str) -> std::cmp::Ordering {
    // Nearly every title is plain ASCII, and a sort compares each many times.
    let plain = |s: &str| s.bytes().all(|b| (b' '..=b'~').contains(&b));
    let letters = if plain(a) && plain(b) {
        let lower = |b: u8| b.to_ascii_lowercase();
        a.bytes().map(lower).cmp(b.bytes().map(lower))
    } else {
        fold_accents(a).cmp(&fold_accents(b))
    };
    letters.then_with(|| a.cmp(b))
}

/// Two rows of `project.list` in the letter order of their names.
pub(super) fn by_name(a: &Value, b: &Value) -> std::cmp::Ordering {
    let name = [a, b].map(|p| p["name"].as_str().unwrap_or_default());
    cmp_text(name[0], name[1])
}

fn cmp_project(a: Option<&str>, b: Option<&str>, desc: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => cmp_text(a, b),
        _ => opt_cmp_last(a, b, desc),
    }
}

/// D144: `util::now` trims the fractional second at a whole second, so under
/// BINARY/`str::cmp` 'Z' outranks every digit and '.' — `...10Z` would sort
/// above `...10.9Z`. Strip the terminator before comparing, same normalisation
/// `memory.list` applies via `rtrim(modified, 'Z')` (#87).
fn cmp_stamp(a: &str, b: &str) -> std::cmp::Ordering {
    a.trim_end_matches('Z').cmp(b.trim_end_matches('Z'))
}

fn status_rank(status: Status) -> Option<usize> {
    Status::ALL.iter().position(|s| *s == status)
}

fn priority_rank(p: Option<Priority>) -> i32 {
    match p {
        Some(Priority::H) => 0,
        Some(Priority::M) => 1,
        Some(Priority::L) => 2,
        None => 3,
    }
}

pub(super) fn compare_by(
    a: &Task,
    b: &Task,
    a_tokens: u64,
    b_tokens: u64,
    keys: &[SortKey],
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for k in keys {
        let ord = match k.key.as_str() {
            "urgency" => a.urgency.partial_cmp(&b.urgency).unwrap_or(Ordering::Equal),
            "short_id" => a.short_id.cmp(&b.short_id),
            // #775: `None` last either way, so the rank is optional here (the
            // old `priority_rank` gave `None` 3, which `-priority` put first).
            "priority" => opt_cmp_last(
                a.priority.map(|p| priority_rank(Some(p))),
                b.priority.map(|p| priority_rank(Some(p))),
                k.desc,
            ),
            "due" => cmp_due(a.due.as_deref(), b.due.as_deref(), k.desc),
            "created" => cmp_stamp(&a.created, &b.created),
            "modified" => cmp_stamp(&a.modified, &b.modified),
            "title" => cmp_text(&a.title, &b.title),
            "project" => cmp_project(a.project.as_deref(), b.project.as_deref(), k.desc),
            "status" => status_rank(a.status).cmp(&status_rank(b.status)),
            // #215: a total order for "most expensive first" over the
            // saturating sum of a task's four measurement buckets. The sum
            // itself is never reported (D48/D50) — only used to rank here.
            "tokens" => a_tokens.cmp(&b_tokens),
            // #663/D173: duration order, not string order — see SORT_KEYS's
            // doc for why `PT4H` must outrank `PT90M`. `k.desc` is threaded
            // into the match arm itself (see `opt_cmp_last`) rather
            // than left to the blanket reversal below, which is exactly what
            // leaves it OUT of the value comparison: the two magnitudes stay
            // direction-agnostic here and let that reversal flip them, while
            // the "no value" placement is pre-negated so the SAME reversal
            // cancels back out to "last" either way.
            "estimate" => opt_cmp_last(
                a.estimate.as_deref().and_then(duration_secs),
                b.estimate.as_deref().and_then(duration_secs),
                k.desc,
            ),
            "tracked" => opt_cmp_last(
                Some(a.tracked_seconds).filter(|&s| s != 0),
                Some(b.tracked_seconds).filter(|&s| s != 0),
                k.desc,
            ),
            // Unreachable via the API: `parse_sort` rejects anything not in
            // SORT_KEYS. It stays as a total match rather than a panic because
            // this is a read path, and a test drives every published key
            // through here so a name added to the constant without an arm
            // added here goes red instead of silently sorting by nothing.
            _ => Ordering::Equal,
        };
        let ord = if k.desc { ord.reverse() } else { ord };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    // The final tiebreak, unconditional and never reversed by `desc` (D70).
    // Every published sort key has ties — the live store holds six tasks at
    // urgency 6.2 — and a tie broken by whatever order the rows arrived in is
    // an order that can differ between two calls. That is invisible on one
    // whole answer and corrupting the moment `offset` walks pages over it: a
    // row shows up twice, or never, with nothing for the reader to notice.
    // Same correction D63 made for the annotation window, one relation over.
    a.short_id.cmp(&b.short_id)
}

/// Compare two optional values (D173, #775), placing the missing one LAST
/// whichever way `desc` points — a plain ascending `None`-last comparator is
/// silently undone the moment `compare_by`'s blanket
/// `if k.desc { ord.reverse() }` runs on its answer too. `desc` therefore has to reach INTO this function rather than
/// stay outside it, and only half the match needs it:
///
///  * `(Some, Some)` stays a plain, direction-agnostic `cmp` — the caller's
///    reversal is exactly what turns that into "descending", so pre-flipping
///    it here would cancel out.
///  * `(Some, None)`/`(None, Some)` is pre-negated for `desc`, so that the
///    SAME reversal lands back on "the value sorts before the missing one"
///    either way, instead of flipping the "last" placement along with the
///    order it belongs to.
fn opt_cmp_last<T: Ord>(a: Option<T>, b: Option<T>, desc: bool) -> std::cmp::Ordering {
    match (&a, &b) {
        (Some(x), Some(y)) => x.cmp(y),
        // The missing side sorts after; pre-flipped so compare_by's desc reversal restores it.
        _ => {
            let o = b.is_some().cmp(&a.is_some());
            if desc {
                o.reverse()
            } else {
                o
            }
        }
    }
}
