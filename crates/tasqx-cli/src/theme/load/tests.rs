//! Which name wins, and the complaints a user file earns.

use super::*;

use crate::theme::builtin::{builtin, DEFAULT_THEME};
use crate::theme::rgb::Rgb;
use crate::theme::style::Style;
use crate::theme::test_support::{hex, scratch_themes_dir, write_theme};

#[test]
fn precedence_flag_beats_all() {
    let n = resolve_name(Some("dracula"), Some("gruvbox"), Some("mono"));
    assert_eq!(n, "dracula");
}

#[test]
fn precedence_env_beats_config() {
    let n = resolve_name(None, Some("gruvbox"), Some("mono"));
    assert_eq!(n, "gruvbox");
}

#[test]
fn precedence_config_beats_default() {
    let n = resolve_name(None, None, Some("solarized"));
    assert_eq!(n, "solarized");
}

#[test]
fn precedence_empty_falls_to_default() {
    let n = resolve_name(Some(""), Some(""), None);
    assert_eq!(n, DEFAULT_THEME);
}

// ---- user-file diagnostics ----------------------------------------------
//
// Every case below used to fall through to nord in silence: the `if let Ok`
// pair in `load` threw away both the io error and the toml error (which
// already carries the line and column the user needs), `builtin(&base_name)`
// turned an unknown `extends` into the default, and both hex parsers are
// `filter_map`s. A mistyped bracket in `~/.config/tasqx/themes/mine.toml`
// therefore rendered every subsequent `tasqx list` in nord with nothing on
// stderr and exit 0.

#[test]
fn missing_user_file_reports_nothing() {
    // The common case: every built-in name resolves with no file on disk, so
    // a NotFound must stay silent or the warning fires on every single run.
    let dir = scratch_themes_dir("absent");
    let loaded = load_reporting("gruvbox", Some(&dir));
    assert_eq!(loaded.theme.name, "gruvbox");
    assert_eq!(loaded.file, FileOutcome::Untouched);
}

/// The property is that the io error REACHES the user, so they learn why the
/// file could not be read — not that the operating system phrases it any
/// particular way.
///
/// # Why this asks the platform instead of naming the message
///
/// The assertion used to be `msg.contains("directory")`, which is Linux's
/// phrasing of this failure ("Is a directory (os error 21)") and is not
/// Windows's ("Access is denied. (os error 5)"). The technique below — a
/// DIRECTORY where a file belongs, so the read fails without depending on
/// chmod, which root ignores — is genuinely portable; only the assertion on
/// top of it was not, and it turned `test (windows-latest)` red from
/// 2026-07-26 until it was fixed. A permanently red platform job is worse
/// than a missing one: it trains everyone to stop reading the only signal
/// that would catch a real Windows regression.
///
/// So the expected text is obtained by performing the SAME read here and
/// asking the resulting `io::Error` what it says. That is stronger than the
/// old spelling as well as portable: it pins the exact error the user is
/// shown rather than one word that happened to appear in it.
#[test]
fn unreadable_user_file_is_rejected_with_the_io_error() {
    let dir = scratch_themes_dir("unreadable");
    let path = dir.join("mine.toml");
    std::fs::create_dir_all(&path).expect("mkdir mine.toml");

    // What this platform says about reading a directory as a file. Taken
    // from the same call `load_reporting` makes, so the two cannot disagree.
    let expected = std::fs::read_to_string(&path)
        .expect_err("reading a directory as a file must fail on every platform")
        .to_string();

    let loaded = load_reporting("mine", Some(&dir));
    let msg = loaded
        .file
        .rejection()
        .expect("an unreadable theme file must be rejected, not swallowed");
    assert!(msg.contains("mine.toml"), "must name the file: {msg}");
    assert!(
        msg.contains(&expected),
        "must carry the io error this platform reports ({expected:?}), so the \
         user learns why it could not be read: {msg}"
    );
    assert_eq!(loaded.theme.name, DEFAULT_THEME, "falls back, as before");
}

#[test]
fn malformed_toml_is_rejected_with_line_and_column() {
    let dir = scratch_themes_dir("malformed");
    write_theme(&dir, "mine", "[palette\ndanger = \"#ff0000\"\n");
    let loaded = load_reporting("mine", Some(&dir));
    let msg = loaded
        .file
        .rejection()
        .expect("invalid TOML must be rejected, not swallowed");
    assert!(msg.contains("mine.toml"), "must name the file: {msg}");
    assert!(
        msg.contains("invalid theme TOML"),
        "must carry the parser's own complaint: {msg}"
    );
    // parse_user_theme already formats the position; it was being dropped at
    // the `if let Ok`. Line 1 is where the unclosed bracket is.
    assert!(
        msg.contains("line 1"),
        "must carry the position the parser knows: {msg}"
    );
}

#[test]
fn unknown_extends_is_reported_but_the_file_still_applies() {
    let dir = scratch_themes_dir("extends");
    write_theme(
        &dir,
        "mine",
        "extends = \"nosuchbase\"\n[roles]\ntag = { fg = \"#123456\" }\n",
    );
    let loaded = load_reporting("mine", Some(&dir));
    assert!(
        loaded.file.rejection().is_none(),
        "the user's own overrides still applied, so this is not a rejection"
    );
    let msgs = loaded.file.messages();
    assert_eq!(msgs.len(), 1, "one complaint, about extends: {msgs:?}");
    assert!(msgs[0].contains("nosuchbase"), "names the value: {msgs:?}");
    // `builtin()` knows built-ins ONLY, so `extends = "myothertheme"` naming
    // another user file is dropped too — the message has to say so.
    assert!(
        msgs[0].contains("built-in"),
        "must say the base has to be a built-in: {msgs:?}"
    );
    assert_eq!(
        loaded.theme.role("tag").fg,
        Some(Rgb::new(0x12, 0x34, 0x56)),
        "the rest of the file is still the user's"
    );
}

#[test]
fn unparsable_palette_hex_is_reported() {
    // Parse-clean file, color simply never applies: the quietest case of all.
    let dir = scratch_themes_dir("badhex");
    write_theme(
        &dir,
        "mine",
        "extends = \"nord\"\n[palette]\ndanger = \"#gggggg\"\n",
    );
    let msgs = load_reporting("mine", Some(&dir)).file.messages().to_vec();
    assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
    assert!(msgs[0].contains("danger"), "names the anchor: {msgs:?}");
    assert!(msgs[0].contains("#gggggg"), "names the value: {msgs:?}");
}

#[test]
fn unparsable_ramp_entry_is_reported() {
    let dir = scratch_themes_dir("badramp");
    write_theme(
        &dir,
        "mine",
        "extends = \"nord\"\n[roles]\nurgency.ramp = [\"#000000\", \"nope\"]\n",
    );
    let msgs = load_reporting("mine", Some(&dir)).file.messages().to_vec();
    assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
    assert!(msgs[0].contains("ramp"), "names the role: {msgs:?}");
    assert!(msgs[0].contains("nope"), "names the value: {msgs:?}");
}

#[test]
fn role_fg_naming_nothing_is_reported() {
    // `merge` resolves an unknown fg to None, which does not fall back to the
    // base color — it strips it. Worse than ignored, and equally silent.
    let dir = scratch_themes_dir("badrole");
    write_theme(
        &dir,
        "mine",
        "extends = \"nord\"\n[roles]\nheader = { fg = \"dangre\" }\n",
    );
    let loaded = load_reporting("mine", Some(&dir));
    let msgs = loaded.file.messages();
    assert_eq!(msgs.len(), 1, "expected one complaint: {msgs:?}");
    assert!(msgs[0].contains("header"), "names the role: {msgs:?}");
    assert!(msgs[0].contains("dangre"), "names the typo: {msgs:?}");
    assert_eq!(loaded.theme.role("header").fg, None, "color really is gone");
}

#[test]
fn a_good_user_file_reports_nothing() {
    // The guard on every message above: none of them may fire on a file that
    // is simply correct, or the render path warns on every run forever.
    let dir = scratch_themes_dir("clean");
    write_theme(
        &dir,
        "mine",
        r##"
name    = "mine"
extends = "gruvbox"

[palette]
danger = "#ff0000"

[roles]
tag          = { fg = "#123456" }
priority.H   = { fg = "danger", bold = true }
urgency.ramp = ["#000000", "#ffffff"]
"##,
    );
    let loaded = load_reporting("mine", Some(&dir));
    assert_eq!(loaded.file, FileOutcome::Merged(Vec::new()));
    assert_eq!(loaded.theme.name, "mine");
}

#[test]
fn load_is_load_reporting_without_the_diagnostic() {
    // The 8 existing call sites keep the old signature; only the two that can
    // print anything need the richer one.
    let dir = scratch_themes_dir("delegates");
    write_theme(
        &dir,
        "mine",
        "extends = \"nord\"\n[roles]\ntag = { fg = \"#123456\" }\n",
    );
    assert_eq!(
        load("mine", Some(&dir)).role("tag").fg,
        load_reporting("mine", Some(&dir)).theme.role("tag").fg
    );
}

/// A theme file written before slate, with no `extends`, inherited nord,
/// and still does: the default moving must not repaint a file its owner
/// tuned against nord.
#[test]
fn a_user_file_without_extends_still_extends_nord() {
    let dir = scratch_themes_dir("implicit-base");
    write_theme(&dir, "mine", "[roles]\ntag = { fg = \"#123456\" }\n");
    let t = load("mine", Some(&dir));
    let nord = builtin("nord").unwrap();
    assert_eq!(t.role("tag").fg, Some(hex("#123456")));
    assert_eq!(t.role("header"), nord.role("header"));
    assert_eq!(t.role("surface.canvas"), Style::default());
}

#[test]
fn a_role_bg_naming_nothing_is_reported() {
    let dir = scratch_themes_dir("bad-bg");
    write_theme(
        &dir,
        "mine",
        "extends = \"slate\"\n[roles]\nsurface.keys = { bg = \"nope\" }\n",
    );
    let got = load_reporting("mine", Some(&dir));
    let FileOutcome::Merged(notes) = got.file else {
        panic!("{:?}", got.file)
    };
    assert!(
        notes.iter().any(|n| n.contains("surface.keys bg \"nope\"")),
        "{notes:?}"
    );
}
