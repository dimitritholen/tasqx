//! Which column gives way, and that every one holds its width.

use super::*;
use serde_json::{json, Value};

use crate::render::table::list::task_table;
use crate::render::table::row::task_row;
use crate::render::table::test_support::{header_of, rows_of};
use crate::render::test_support::*;
use crate::theme::{Caps, Ctx};
use crate::{columns, theme};

/// A terminal column is a grid of CELLS. `format!("{s:<36}")` pads by CHAR
/// COUNT, so one CJK title or one emoji shifted every column to its right
/// and the table stopped being a table.
///
/// The assertion is on the whole ROW rather than on a helper: the rows here
/// differ ONLY in the title, and every other cell is identical, so equal
/// display width across rows is exactly "the title column holds its budget".
/// That is true no matter how the padding is implemented, which is the point
/// — it cannot be satisfied by a helper that is correct while a call site
/// still formats with `{:<36}`.
#[test]
fn task_table_title_column_holds_its_width_in_cells() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let tasks: Vec<Value> = AWKWARD
        .iter()
        .enumerate()
        .map(|(i, title)| {
            json!({ "short_id": i + 1, "urgency": 5.0, "priority": "M", "title": title,
                        "project": "work", "due": "2026-07-20T17:00:00Z", "tags": ["t"],
                        "status": "pending" })
        })
        .collect();
    let out = task_table(
        &ctx,
        &json!({ "tasks": tasks, "count": tasks.len() }),
        crate::clock::now(),
    );
    let rows: Vec<&str> = rows_of(&out).take(AWKWARD.len()).collect();
    assert_eq!(
        rows.len(),
        AWKWARD.len(),
        "expected one row per title: {out:?}"
    );
    let want = cells(rows[0]);
    for (row, title) in rows.iter().zip(AWKWARD) {
        assert_eq!(
            cells(row),
            want,
            "row for {title:?} is {} cells, not {want}: {row:?}",
            cells(row)
        );
    }
}

/// The same rule on the OTHER columns of the same table: a fix that only
/// sized `title` correctly would leave `project` and `due` shifting the
/// columns to their right.
#[test]
fn task_table_project_and_due_columns_hold_their_width_in_cells() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    for field in ["project", "due"] {
        let tasks: Vec<Value> = AWKWARD
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let mut t = json!({ "short_id": i + 1, "urgency": 5.0, "priority": "M",
                                        "title": "same", "project": "work", "due": "",
                                        "tags": ["t"], "status": "pending" });
                t[field] = json!(v);
                t
            })
            .collect();
        let out = task_table(
            &ctx,
            &json!({ "tasks": tasks, "count": tasks.len() }),
            crate::clock::now(),
        );
        let rows: Vec<&str> = rows_of(&out).take(AWKWARD.len()).collect();
        let want = cells(rows[0]);
        for (row, v) in rows.iter().zip(AWKWARD) {
            assert_eq!(cells(row), want, "{field}={v:?} broke alignment: {row:?}");
        }
    }
}

/// On a tie between PROJECT and DUE, PROJECT gives the cell.
///
/// `columns::fit` breaks ties to the right by default, which cut `agenda`'s
/// overdue dates to `due 2026-0…` on an 80-column terminal while the
/// project beside them kept its full width. The order the table had before
/// the shared fitter, STATUS then TAGS then PROJECT then DUE, is carried
/// as `tie_rank`s. A cut project name still identifies itself; a cut date
/// says nothing.
#[test]
fn on_a_tie_the_project_gives_before_the_date() {
    let mut r = task_row(
        &json!({ "short_id": 1, "urgency": 1.0, "priority": "M",
                     "title": "t".repeat(14), "project": "p".repeat(14),
                     "status": "pending" }),
        crate::clock::now(),
        false,
    );
    r.due = "d".repeat(14);
    let natural = TaskCols::fit(std::slice::from_ref(&r), 200, "DUE", false);
    assert_eq!((natural.project, natural.due), (14, 14), "not a tie");
    let budget = columns::total(&[natural.head(), natural.title, natural.project, natural.due]) - 1;
    let c = TaskCols::fit(std::slice::from_ref(&r), budget, "DUE", false);
    assert_eq!((c.project, c.due), (13, 14));
}

/// A column no row fills is not drawn, and its cells go to the columns that
/// have something to show.
///
/// This is what the reader was looking at when they said the table "doesn't
/// look aligned": on a store with no due dates, `DUE` still held 22 cells
/// plus its gaps, so the widest gap in the table sat where there was no
/// data — a hole between `PROJECT` and `TAGS` that reads as a broken grid —
/// while `TASK` was cut to 36 cells and ellipsised titles that had 40 cells
/// of empty terminal to their right.
#[test]
fn a_column_no_task_fills_is_not_drawn_and_its_room_goes_to_the_titles() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let long = "Level-1 gameplay vision walkthrough, progression and escalation";
    let with_due = json!({ "tasks": [
            task_json(1, long, "raid.game", "2026-07-20T17:00:00Z", &["design"]),
        ], "count": 1 });
    let without_due = json!({ "tasks": [
            task_json(1, long, "raid.game", "", &["design"]),
        ], "count": 1 });

    let head = |t: &Value| header_of(&task_table(&ctx, t, crate::clock::now())).to_string();
    assert!(head(&with_due).contains("DUE"), "{}", head(&with_due));
    assert!(
        !head(&without_due).contains("DUE"),
        "an empty DUE column was still drawn: {:?}",
        head(&without_due)
    );
    // And the title survives whole once the dead column is gone.
    let table = task_table(&ctx, &without_due, crate::clock::now());
    let row = rows_of(&table).next().unwrap().to_string();
    assert!(
        row.contains(long),
        "the title was truncated with room to spare: {row:?}"
    );
}

/// The table lays out for the terminal it is printing into, and never
/// overruns it — including the rule, which is drawn from the same widths.
#[test]
fn the_table_fits_the_width_it_was_given() {
    for cols in [Ctx::MIN_COLS, 60, 80, Ctx::DEFAULT_COLS, Ctx::MAX_COLS] {
        let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(cols);
        let tasks: Vec<Value> = (1..=4)
            .map(|i| {
                task_json(
                    i,
                    "a title long enough that it cannot possibly fit any of these budgets \
                         without being cut somewhere",
                    "some.rather.long.project.name",
                    "2026-07-20T17:00:00Z",
                    &["one", "two", "three", "four", "five", "six"],
                )
            })
            .collect();
        let out = task_table(
            &ctx,
            &json!({ "tasks": tasks, "count": tasks.len() }),
            crate::clock::now(),
        );
        for line in out.lines() {
            assert!(
                cells(line) <= cols,
                "a {}-cell line in a {cols}-cell terminal: {line:?}",
                cells(line)
            );
        }
    }
}

/// Wider is not a licence to spread: past `MAX_COLS` the extra cells are
/// left alone rather than poured into one enormous title column.
#[test]
fn an_ultrawide_terminal_does_not_get_an_ultrawide_table() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(400);
    assert_eq!(ctx.cols, Ctx::MAX_COLS, "the width must be clamped");
    let title = "x".repeat(300);
    let out = task_table(
        &ctx,
        &json!({ "tasks": [task_json(1, &title, "p", "", &["t"])], "count": 1 }),
        crate::clock::now(),
    );
    for line in out.lines() {
        assert!(cells(line) <= Ctx::MAX_COLS, "{line:?}");
    }
}
