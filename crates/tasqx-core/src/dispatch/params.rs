//! The gate in front of every method: a params object may carry only the keys
//! its method reads. The rows of each object are in a file of their own.

use serde_json::Value;

use crate::error::ApiError;

mod memory;
mod store;
mod task_parts;
mod tasks;

/// A method, the params keys it accepts, and whether its params object is a
/// document (see [`PARAMS`]).
type Row = (&'static str, &'static [&'static str], bool);

/// The guard a write takes: the task revision its caller read (D160).
const REV: &str = "expected_rev";

/// The rows of every object, in the order `core.capabilities` publishes them.
const GROUPS: &[&[Row]] = &[tasks::ROWS, task_parts::ROWS, memory::ROWS, store::ROWS];

/// The params keys each method accepts, and whether its params object is a
/// *document* rather than a *request*.
///
/// D33. The gate this feeds exists because a misspelled key was accepted and
/// ignored: `task.add {"prioritee":"H"}` answered `ok:true` and created a task
/// with no priority, and nothing anywhere recorded that one had been asked for.
/// That is D27's silent-widening failure moved from the filter grammar to the
/// params object, and on a write it is worse than a wrong answer — it is an
/// unfalsifiable one.
///
/// **This table is not hand-maintained in the sense that has cost this project
/// before.** It is data at runtime (the gate and `core.capabilities` both read
/// it) but it is *checked against the code that does the reading*: the drift
/// guard in `dispatch/tests.rs` extracts, from the engine's source, the
/// literal keys each handler pulls out of its params, and fails the build if
/// the two disagree. A param added tomorrow joins this table the day it is
/// written or the suite goes red (D30's rule: derive it).
///
/// **The `document` flag is the D12 compatibility carve-out.** An export from a
/// *newer* tasqx must stay readable by an older binary, so the gate stops at the
/// request surface: `store.import`'s params object is a data document, and a
/// top-level key this build has never heard of is a future field, not a typo.
/// That is D28's inversion again — refuse bad input at the door, never become
/// unable to read data that already exists. The tolerance is safe only because
/// `tasks` is required, so a misspelled `taskss` is still refused, by absence.
pub const PARAMS: &[(&str, &[&str], bool)] = &joined::<{ row_count() }>();

const fn row_count() -> usize {
    let (mut group, mut rows) = (0, 0);
    while group < GROUPS.len() {
        rows += GROUPS[group].len();
        group += 1;
    }
    rows
}

/// [`GROUPS`] as one array, at compile time, so `PARAMS` stays a constant.
const fn joined<const N: usize>() -> [Row; N] {
    let mut all: [Row; N] = [("", &[], false); N];
    let (mut group, mut row, mut next) = (0, 0, 0);
    while next < N {
        if row == GROUPS[group].len() {
            group += 1;
            row = 0;
        } else {
            all[next] = GROUPS[group][row];
            row += 1;
            next += 1;
        }
    }
    all
}

/// Refuse a params object carrying a key the method does not read.
///
/// Runs at `dispatch`, the one seam every surface shares, rather than in each
/// handler — the D31 move: a contract kept by *remembering to check* becomes a
/// contract a method cannot be reached without honouring.
pub(super) fn check_params(method: &str, params: &Value) -> Result<(), ApiError> {
    // An unknown method is the match's error to raise, with its own wording.
    let Some((_, accepted, document)) = PARAMS.iter().find(|(m, _, _)| *m == method) else {
        return Ok(());
    };
    let obj = match params {
        // `null` and an omitted `params` are both "no params" (handle_envelope
        // already substitutes `{}` for the latter).
        Value::Null => return Ok(()),
        Value::Object(o) => o,
        other => {
            return Err(ApiError::bad_request(format!(
                "`params` must be an object, but {other} was given — send {{ … }} or omit it"
            )))
        }
    };
    if *document {
        return Ok(());
    }
    let unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !accepted.contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    // Naming the accepted set is the whole point: the caller mistyped a name,
    // so the fix is one glance away only if the right names are in the error.
    let accepted_list = if accepted.is_empty() {
        "no params".to_string()
    } else {
        accepted.join(", ")
    };
    let (label, names) = if unknown.len() == 1 {
        ("unknown params key", format!("`{}`", unknown[0]))
    } else {
        (
            "unknown params keys",
            unknown
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    Err(ApiError::bad_request(format!(
        "{label} {names} for {method} (accepted: {accepted_list}) — check the spelling or drop it; \
         it was silently ignored before, which meant the answer looked fine and was not"
    )))
}
