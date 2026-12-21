//! The `[dashboard]` settings: panels, window, auto-refresh.

use crate::{config, tui};

/// Read `dashboard.panels` — which panels the screen draws, in which order.
///
/// Total rather than fallible, and that is `coerce`'s doing: a value outside the
/// vocabulary is not a value, so it never reaches here and the resolver hands
/// back the default. What arrives is either the user's list or the built-in one.
pub(crate) fn dashboard_panels() -> Vec<tui::dashboard::model::PanelId> {
    let s = config::find("dashboard.panels").expect("dashboard.panels is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    parse_panel_list(&v)
}

/// Parse a comma-separated panel list into the panels it names, in the order
/// given — the same vocabulary and the same "unknown word is dropped, not
/// refused" rule `dashboard.panels` applies through `coerce`, so a `--panels`
/// typo on the CLI and a bad value in `config.toml` fail the same quiet way
/// rather than the CLI inventing a second policy for the same string.
pub(crate) fn parse_panel_list(v: &str) -> Vec<tui::dashboard::model::PanelId> {
    use tui::dashboard::model::PanelId;
    // Deduplicated, in first-mention order. Five of D80's retired names now
    // resolve to the same panel, so a config saying `now,next,due` would
    // otherwise place TASKS three times — and a panel placed twice is a column
    // drawn twice over the same rows.
    let mut out: Vec<PanelId> = Vec::new();
    for name in v.split(',') {
        if let Some(id) = PanelId::from_slug(name.trim()) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// Read `dashboard.window` as a day count.
///
/// Converted through `WINDOW_CHOICES` BY NAME, never by inventing a number:
/// `App::new` maps a day count back to an index with `unwrap_or(0)`, so a count
/// that is not in the list would silently become "week" and the `w` key would
/// start from somewhere the config never asked for.
pub(crate) fn dashboard_window_days() -> usize {
    let s = config::find("dashboard.window").expect("dashboard.window is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    tui::dashboard::WINDOW_CHOICES
        .iter()
        .find(|(name, _)| *name == v)
        .map(|(_, days)| *days)
        .unwrap_or(7)
}

/// Read `dashboard.refresh` — whether the screen re-reads on a timer.
pub(crate) fn dashboard_auto_refresh() -> bool {
    let s = config::find("dashboard.refresh").expect("dashboard.refresh is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v != "manual"
}
