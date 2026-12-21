//! `tasqx dashboard --json`.

use super::data::dashboard_data;
use super::options::{dashboard_panels, dashboard_window_days, parse_panel_list};
use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{chart, tui, CmdOutcome};

/// `tasqx --json dashboard` — the panels as data, with no screen involved.
///
/// This is why the verb is not a `JSON_CARVE_OUTS` entry (D58): the whole data
/// layer — every mapper, every join, the burndown reconstruction — becomes
/// reachable from a script and from a test that has no terminal, which is
/// otherwise only testable through a pty.
///
/// The human rendering is the document too. A `--json` carve-out would have
/// been dishonest, and a prose summary here would be a second surface to keep
/// true; anyone who wants prose has the screen.
///
/// `panels` is the CLI's `--panels`, honoured on this path only (#152): the
/// interactive screen keeps reading `dashboard.panels` from config no matter
/// what was typed alongside the bare verb, because a flag that reached a
/// screen already sized and drawn on this terminal would need a redraw
/// nothing here triggers. `None` falls back to `dashboard_panels()`, same as
/// before this parameter existed.
pub(crate) fn run_dashboard_json(be: &mut Backend, _ctx: &Ctx, panels: Option<&str>) -> CmdOutcome {
    let days = dashboard_window_days();
    let order = panels
        .map(parse_panel_list)
        .unwrap_or_else(dashboard_panels);
    let data = dashboard_data(be, days, crate::clock::now(), chart::today())?;
    let doc = tui::dashboard::json::document(&data, days, &order);
    let render = serde_json::to_string_pretty(&doc).unwrap_or_default();
    Ok((doc, render))
}
