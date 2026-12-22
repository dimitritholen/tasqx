//! When the dashboard opens, and which panels it draws.

use crate::theme::Caps;
use crate::tui;
use crate::tui::dashboard_screen::{
    dashboard_active, dashboard_enabled_in, dashboard_enabled_with, dashboard_refusal,
    parse_panel_list, DASHBOARD_NEEDS_A_TERMINAL,
};

fn tty_caps() -> Caps {
    Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

/// The refusal is a policy over four facts, not a question asked of the
/// process — which is what makes it testable at all. Under cargo this
/// process has a piped stdout, so a predicate that consulted it directly
/// could only ever be exercised on the refusing branch.
#[test]
fn the_dashboard_refusal_names_what_is_wrong_with_this_terminal() {
    let caps = tty_caps();
    // Not a terminal at all: the stream answer wins before size matters.
    assert_eq!(
        dashboard_refusal(&caps, false, true, Some((200, 60))).as_deref(),
        Some(DASHBOARD_NEEDS_A_TERMINAL)
    );
    assert_eq!(
        dashboard_refusal(&caps, true, false, Some((200, 60))).as_deref(),
        Some(DASHBOARD_NEEDS_A_TERMINAL)
    );

    // A real terminal, big enough.
    assert_eq!(dashboard_refusal(&caps, true, true, Some((56, 14))), None);
    assert_eq!(dashboard_refusal(&caps, true, true, Some((200, 60))), None);

    // A real terminal, too small — and the message says which, because
    // "too small" without a number leaves the reader guessing at how much
    // to resize.
    let msg = dashboard_refusal(&caps, true, true, Some((40, 10))).expect("40x10 refuses");
    assert!(msg.contains("40x10"), "must name the measured size: {msg}");
    assert!(msg.contains("56x14"), "must name the required size: {msg}");
    assert!(msg.contains("tasqx list"), "must name a way through: {msg}");
    // One cell short on either axis is short.
    assert!(dashboard_refusal(&caps, true, true, Some((55, 14))).is_some());
    assert!(dashboard_refusal(&caps, true, true, Some((56, 13))).is_some());

    // Unmeasurable is a refusal, not a default: entering the alternate
    // screen on a guess is how a half-drawn frame lands on a window nobody
    // can read.
    assert!(dashboard_refusal(&caps, true, true, None).is_some());
}

/// `--panels`/`dashboard.panels` share one parser (#152): an unknown word
/// is dropped rather than refused, `PanelId::Slot` is unreachable (there
/// is no slug for it), and the order typed is the order kept — a caller
/// that asked for `burndown,projects` must not get them back the other way.
#[test]
fn parse_panel_list_keeps_the_typed_order_and_drops_the_unknown() {
    use tui::dashboard::model::PanelId;
    assert_eq!(
        parse_panel_list("burndown, projects , bogus,tokens"),
        vec![PanelId::Burndown, PanelId::Projects, PanelId::Tokens]
    );
    assert_eq!(parse_panel_list(""), Vec::<PanelId>::new());
    assert_eq!(parse_panel_list("slot"), Vec::<PanelId>::new());
}

/// A config written against the eight-panel screen still parses.
///
/// D80 folded NOW, NEXT UP, DUE, BLOCKED and RECENT into TASKS, and a
/// setting that names them was written against a screen that existed —
/// dropping five words as "unknown" would tell a reader their config is
/// wrong when what happened is that it moved. They resolve to `tasks`,
/// deduplicated, because five names for one panel must not place it five
/// times.
#[test]
fn the_panel_names_d80_retired_still_resolve() {
    use tui::dashboard::model::PanelId;
    assert_eq!(
        parse_panel_list("now,next,due,blocked,recent"),
        vec![PanelId::Tasks]
    );
    assert_eq!(
        parse_panel_list("projects,next,burndown"),
        vec![PanelId::Projects, PanelId::Tasks, PanelId::Burndown]
    );
}

/// A window too small for the screen makes a BARE `tasqx` print the table
/// instead — it must never open an alternate screen it cannot draw in.
///
/// This is a regression guard with a real failure behind it. Without the
/// `fits` term, bare `tasqx` in a 40x10 window entered the alternate
/// screen, painted nothing at all (`layout` returns `None` below 56x14 and
/// `render` returns early), blocked until `q`, and created a 208 KB store
/// on the way in — D55's refused-screen-leaves-a-store failure, one screen
/// over.
#[test]
fn a_window_too_small_to_draw_in_falls_back_to_the_table() {
    let caps = tty_caps();
    assert!(
        dashboard_active(&caps, false, true, true, true, true),
        "a big enough interactive terminal opens the screen"
    );
    assert!(
        !dashboard_active(&caps, false, true, false, true, true),
        "a window too small must fall through to run_list, not open a blank screen"
    );
    // Every other signal still refuses on its own.
    assert!(
        !dashboard_active(&caps, true, true, true, true, true),
        "--json never opens a screen"
    );
    assert!(
        !dashboard_active(&caps, false, false, true, true, true),
        "dashboard.enabled = false is the escape hatch"
    );
    assert!(
        !dashboard_active(&caps, false, true, true, false, true),
        "a piped stdout never opens a screen"
    );
    assert!(
        !dashboard_active(&caps, false, true, true, true, false),
        "a piped stdin never opens a screen — the key loop would block on it"
    );
}

/// `dashboard.enabled` is read from the config FILE, not only the
/// environment.
///
/// `dashboard_active` took `enabled` as a parameter and the test above pins
/// what it does with it — but nothing pinned where the caller got it, and
/// the caller read `TASQX_DASHBOARD` and stopped. `config edit` drew the
/// row, `config set dashboard.enabled false` wrote it to `config.toml` and
/// printed the new value, and the next bare `tasqx` opened the dashboard
/// anyway. A setting that acknowledges a write and ignores it is worse than
/// one that was never offered.
///
/// The file value is passed in rather than written to disk under
/// `$TASQX_CONFIG_DIR`: cargo runs these threads in one process, and a test
/// that mutates env is a test that flakes when another one reads it.
#[test]
fn the_escape_hatch_is_read_from_the_config_file() {
    assert!(
        !dashboard_enabled_with(Some("false")),
        "`dashboard.enabled = false` in config.toml must switch the screen off"
    );
    assert!(
        dashboard_enabled_with(Some("true")),
        "and `true` must switch it back on"
    );
    assert!(
        dashboard_enabled_with(None),
        "with nothing in the file the default is on — the dashboard IS a bare tasqx"
    );
    // The shell spellings `resolve` hands through uncoerced from the env.
    for off in ["false", "0", "no", "NO", " false "] {
        assert!(
            !dashboard_enabled_with(Some(off)),
            "{off:?} must read as off"
        );
    }
}

/// The environment layer of the escape hatch: `TASQX_DASHBOARD` alone
/// switches the screen off, beats the file, and is read only because the
/// setting registers it as its `env`. (The piped-stdout CLI case in
/// `bare_invocation.rs` cannot see this: a pipe prints the table anyway.)
#[test]
fn the_escape_hatch_is_read_from_the_environment() {
    let var = |v: &'static str| move |n: &str| (n == "TASQX_DASHBOARD").then(|| v.to_string());
    for off in ["0", "false", "no", "NO"] {
        assert!(
            !dashboard_enabled_in(None, var(off)),
            "TASQX_DASHBOARD={off} must switch the screen off"
        );
    }
    assert!(
        !dashboard_enabled_in(Some("true"), var("0")),
        "the environment must beat the file"
    );
    assert!(
        dashboard_enabled_in(Some("false"), var("1")),
        "and a truthy environment must beat an off file"
    );
    assert!(dashboard_enabled_in(None, |_| None), "unset reads as on");
    assert!(
        dashboard_enabled_in(None, var("   ")),
        "blank reads as unset"
    );
}

/// The help of `--panels` names the panels `--json` has data for, and only
/// those (task #218). It named eight from a screen that is gone, typed by hand.
#[test]
fn the_panels_help_names_the_panels_the_document_carries() {
    let mut cmd = crate::command::cli_command();
    let dashboard = cmd
        .find_subcommand_mut("dashboard")
        .expect("dashboard is a command");
    let help = dashboard
        .get_arguments()
        .find(|a| a.get_id() == "panels")
        .and_then(|a| a.get_help())
        .expect("--panels has a help")
        .to_string();
    let listed = tui::dashboard::json::PAYLOAD_PANELS.join(", ");
    assert!(help.contains(&format!(": {listed}.")), "{help}");
    for old in tui::dashboard::model::RETIRED_PANEL_NAMES {
        assert!(!help.contains(old), "`{old}` in {help}");
    }
}
