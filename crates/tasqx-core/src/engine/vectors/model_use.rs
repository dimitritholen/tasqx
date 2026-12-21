//! When a model was last recorded as searching a store (#838).

use rusqlite::{params, Connection, OptionalExtension};

use crate::embed::MODEL_ID;

/// When a model was last recorded as searching a store: by the wall clock
/// and by memory's own clock, the generation (#838).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Touch {
    pub(super) at: i64,
    pub(super) generation: i64,
}

impl Touch {
    /// Recent enough by both clocks: the same day (either way, so a wrong
    /// clock cannot freeze it) and fewer than [`TOUCH_EVERY_GENERATIONS`]
    /// changes ago.
    fn fresh(self, now: Touch) -> bool {
        now.at.abs_diff(self.at) < TOUCH_EVERY_SECS.unsigned_abs()
            && now.generation - self.generation < TOUCH_EVERY_GENERATIONS
    }
}

/// Whether the current model's record is due to be written: `(Some(now),
/// _)` when neither this process (`touched`) nor the store has it fresh;
/// otherwise `(None, Some(the store's))` when the store had to be asked.
pub(super) fn due_touch(
    conn: &Connection,
    touched: Option<Touch>,
) -> rusqlite::Result<(Option<Touch>, Option<Touch>)> {
    let now = Touch {
        at: crate::clock::now().as_second(),
        generation: conn.query_row("SELECT gen FROM memory_generation WHERE id = 1", [], |r| {
            r.get(0)
        })?,
    };
    if touched.is_some_and(|t| t.fresh(now)) {
        return Ok((None, None));
    }
    let recorded: Option<Touch> = conn
        .query_row(
            "SELECT last_used, last_used_generation FROM memory_vector_models WHERE model = ?1",
            params![MODEL_ID],
            |r| {
                Ok(Touch {
                    at: r.get(0)?,
                    generation: r.get(1)?,
                })
            },
        )
        .optional()?;
    Ok(match recorded {
        Some(t) if t.fresh(now) => (None, Some(t)),
        _ => (Some(now), None),
    })
}

/// How many memory changes may pass before a process records again that
/// its model searched a store (#838).
const TOUCH_EVERY_GENERATIONS: i64 = 500;

/// How often a process records that its model searched a store.
const TOUCH_EVERY_SECS: i64 = 24 * 3600;
