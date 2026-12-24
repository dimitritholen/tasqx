//! What `theme list` and `theme show` print.

use super::support::{bin, fresh_config_dir};

/// `tasqx theme show <unknown>` printed the DEFAULT theme and exited 0.
///
/// `theme::load` falls back to the default for an unknown name, which is right
/// on the render path — a bad theme must never fail a task capture — but wrong
/// for the one command whose entire job is showing you the theme you named. A
/// user who typed `gruvbux` was shown nord, told nothing, and had no way to
/// tell the difference from a theme that simply looks like nord.
#[test]
fn theme_show_rejects_an_unknown_name() {
    let dir = fresh_config_dir("show-unknown");
    let out = bin("show-unknown", &dir)
        .args(["theme", "show", "geen-thema-xyz"])
        .output()
        .expect("run theme show");

    assert_eq!(
        out.status.code(),
        Some(2),
        "an unknown theme must be bad_request, like `theme set`"
    );
    assert!(
        out.stdout.is_empty(),
        "a rejected name must not print a theme the user did not ask for: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("geen-thema-xyz"),
        "the message must name the typo: {err}"
    );
    assert!(
        err.contains("tasqx theme list"),
        "and the way to find the real names: {err}"
    );
}

/// The valid case must keep working — a guard that rejects everything would
/// pass the assertions above while breaking the command outright.
#[test]
fn theme_show_still_renders_a_known_name() {
    let dir = fresh_config_dir("show-known");
    let out = bin("show-known", &dir)
        .args(["theme", "show", "gruvbox"])
        .output()
        .expect("run theme show");

    assert!(out.status.success(), "a real theme must still render");
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Theme: gruvbox"), "{s}");
    assert!(
        s.contains("urgency.ramp"),
        "the full role list must still print: {s}"
    );
}

/// `theme show` with no argument shows the ACTIVE theme and must not be
/// validated into failing. It takes a different branch, and a validator hoisted
/// above the match would reject the empty name and break the command's most
/// common form.
#[test]
fn theme_show_without_a_name_still_works() {
    let dir = fresh_config_dir("show-bare");
    let out = bin("show-bare", &dir)
        .args(["theme", "show"])
        .output()
        .expect("run theme show");

    assert!(out.status.success(), "the bare form must keep working");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Theme: slate"));
}

/// #346: `theme list` is a table. The active theme is marked in a rail, the
/// way `git branch` marks the checked-out one, and the column header is a
/// `table.label`, not a `header`.
///
/// It printed `Built-in themes` in the `header` role, a group label painted
/// as a title (`docs/maintainers/terminal-style.md` rule 12), and spent nine cells of
/// `← active` on one row.
#[test]
fn theme_list_marks_the_active_theme_in_a_rail() {
    let dir = fresh_config_dir("theme-list-table");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("broken.toml"),
        "name = \"broken\"\n[roles\n",
    )
    .unwrap();
    let out = bin("theme-list-table", &dir)
        .env("COLUMNS", "160") // Room for the whole path of the theme folder.
        .args(["--theme", "gruvbox", "theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].contains("THEME"),
        "the table opens on its header: {text}"
    );
    let row = |name: &str| {
        lines
            .iter()
            .find(|l| l.get(2..).is_some_and(|rest| rest.starts_with(name)))
            .unwrap_or_else(|| panic!("no row for {name}: {text}"))
    };
    assert!(
        row("gruvbox").starts_with("* "),
        "the active theme is not marked in the rail: {text}"
    );
    assert!(row("nord").starts_with("  "), "{text}");
    assert!(!text.contains("← active"), "{text}");
    assert!(!text.contains("Built-in themes"), "{text}");
    let broken = row("broken");
    assert!(
        broken.contains("user") && broken.contains("parse error"),
        "a user theme says it is one and that it does not load: {broken:?}"
    );
    // Where user themes come from is said once, not on every row.
    assert!(
        text.contains(&*dir.join("themes").to_string_lossy()),
        "the user theme directory is not named: {text}"
    );
}

/// Round 2 review of D125: `theme show` draws no COLOUR column where no role
/// has a colour. In `mono` it was seventeen rows of `-` (D51's rule, one
/// screen over: a column no row fills is not drawn).
#[test]
fn theme_show_drops_the_colour_column_when_no_role_has_one() {
    let dir = fresh_config_dir("theme-show-mono-colour");
    let show = |theme: &str| {
        let out = bin("theme-show-mono-colour", &dir)
            .env("COLUMNS", "100")
            .args(["theme", "show", theme])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let mono = show("mono");
    assert!(!mono.contains("COLOUR"), "a column of dashes: {mono}");
    assert!(
        !mono.lines().any(|l| l.contains("sample  -")),
        "a column of dashes: {mono}"
    );
    assert!(
        mono.contains("bold"),
        "the emphasis column went too: {mono}"
    );
    let nord = show("nord");
    assert!(
        nord.contains("COLOUR") && nord.contains("#88c0d0"),
        "{nord}"
    );
}

/// #346 review: a user file named like a built-in is the theme in effect
/// (`theme::load` prefers the file), so the rail marks that row and not the
/// built-in it shadows.
#[test]
fn theme_list_marks_the_user_file_that_shadows_a_builtin() {
    let dir = fresh_config_dir("theme-list-shadow");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("nord.toml"),
        "name = \"nord\"\nextends = \"nord\"\n",
    )
    .unwrap();
    let out = bin("theme-list-shadow", &dir)
        .env("COLUMNS", "100")
        .args(["--theme", "nord", "theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let nords: Vec<&str> = text
        .lines()
        .filter(|l| l.get(2..).is_some_and(|rest| rest.starts_with("nord ")))
        .collect();
    assert_eq!(nords.len(), 2, "{text}");
    assert!(
        nords
            .iter()
            .any(|l| l.starts_with("* ") && l.contains("user")),
        "the file in effect is not the marked row: {text}"
    );
    assert!(
        nords
            .iter()
            .any(|l| l.starts_with("  ") && l.contains("built-in")),
        "the shadowed built-in is marked: {text}"
    );
}

/// Round 1 review of #346: FROM is drawn only when some theme came from a
/// user file. On a machine with the built-ins alone it would say `built-in`
/// on every row (D51's rule for a column no row distinguishes).
#[test]
fn theme_list_draws_from_only_when_a_user_theme_exists() {
    let dir = fresh_config_dir("theme-list-plain");
    let out = bin("theme-list-plain", &dir)
        .env("COLUMNS", "100")
        .args(["theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(text.lines().next(), Some("  THEME"), "{text}");
    assert!(!text.contains("built-in"), "{text}");
}

/// The themes-dir note is cut from the FRONT, and that direction is the half a
/// fit guard cannot see.
///
/// `every_table_fits_a_sixty_column_terminal` pins that this line fits, and a
/// head-first `truncate` fits exactly as well — so the whole reason a path is
/// fitted differently from a title went unguarded. What a reader needs off this
/// line is WHICH config dir the themes came from, and that is the tail: every
/// path on one machine shares its front, and the leaf is `themes` for everybody
/// alive, so it is the parent directly above it that identifies the directory.
#[test]
fn theme_list_cuts_its_themes_dir_from_the_front() {
    use unicode_width::UnicodeWidthStr;

    // Long for the same reason the fit guard's dir is: so the path is over
    // sixty cells on every platform rather than only on the runners'.
    let tag = "theme-list-tail-in-a-config-dir-whose-path-no-sixty-column-terminal-can-hold";
    let dir = fresh_config_dir(tag);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("ocean.toml"),
        "name = \"ocean\"\nextends = \"nord\"\n",
    )
    .unwrap();
    let out = bin(tag, &dir)
        .env("COLUMNS", "60")
        .args(["theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    // The note closes the screen, so the path is the last thing printed.
    let path_line = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or_else(|| panic!("the note names the themes dir: {text}"));
    assert!(
        path_line.starts_with("...") || path_line.starts_with('…'),
        "cut at the front means the ellipsis leads: {path_line:?}"
    );
    assert!(
        path_line.ends_with("themes"),
        "the directory it actually reads is the end of the path: {path_line:?}"
    );
    // The pid CLOSES this dir's name, so a tail-first cut keeps it; `tasqx-reg-`
    // OPENS it, so a head-first cut would have kept that instead. One pair of
    // assertions, and they swap places the moment the direction does.
    assert!(
        path_line.contains(&std::process::id().to_string()),
        "the name telling this config dir from another was cut away: {path_line:?}"
    );
    assert!(
        !path_line.contains("tasqx-reg-"),
        "the front every path shares survived in place of the tail: {path_line:?}"
    );
    assert!(path_line.width() <= 60, "{path_line:?}");
}

/// Round 1 review of #346: `theme show` paints a sample in each role and
/// leaves the role's NAME at the terminal's own colour. Painting the name in
/// its role made the faint roles (`muted`, `card.frame`, `priority.L`) hard to
/// read, which is rule 1 broken on the one screen about colour. And where the
/// terminal draws no hue (NO_COLOR, `mono`) the ramp row draws no swatches,
/// which were three identical grey blocks, only the band starts in the
/// emphasis each band keeps.
#[test]
fn theme_show_paints_a_sample_and_leaves_the_name_readable() {
    let dir = fresh_config_dir("theme-show-sample");
    let show = |theme: &str, no_color: bool| {
        let mut c = bin("theme-show-sample", &dir);
        c.env("COLUMNS", "100")
            .env("TASQX_FORCE_COLOR", "1")
            .env("COLORTERM", "truecolor")
            .env("TERM", "xterm-256color")
            .args(["theme", "show", theme]);
        if no_color {
            c.env("NO_COLOR", "1");
        } else {
            c.env_remove("NO_COLOR");
        }
        String::from_utf8(c.output().expect("run tasqx").stdout).expect("UTF-8")
    };
    let nord = show("nord", false);
    let muted = nord
        .lines()
        .find(|l| l.starts_with("muted"))
        .unwrap_or_else(|| panic!("the muted row's name is painted: {nord:?}"));
    let sample = muted.find("sample").expect("a sample cell");
    assert!(
        muted[..sample].contains('\u{1b}'),
        "the sample is not painted: {muted:?}"
    );
    let ramp = nord
        .lines()
        .find(|l| l.starts_with("urgency.ramp"))
        .expect("a ramp row");
    assert!(
        ramp.contains('█'),
        "the hued ramp lost its swatches: {ramp:?}"
    );

    for (theme, no_color) in [("nord", true), ("mono", false)] {
        let out = show(theme, no_color);
        let ramp = out
            .lines()
            .find(|l| l.starts_with("urgency.ramp"))
            .expect("a ramp row");
        assert!(
            !ramp.contains('█'),
            "{theme}, NO_COLOR={no_color}: swatches with no hue to show: {ramp:?}"
        );
    }
}

/// #346: `theme show` says what each role IS, not seventeen times `sample
/// text`. Each row names the role, draws a sample in it, and gives its
/// colour and its emphasis in words.
///
/// Under `NO_COLOR` and in `mono` the old preview was the same grey bar on
/// every row, so it said nothing on exactly the terminals where a theme author
/// most needs to know what a role does.
#[test]
fn theme_show_names_each_roles_colour_and_emphasis() {
    let dir = fresh_config_dir("theme-show-table");
    let show = |theme: &str| {
        let out = bin("theme-show-table", &dir)
            .env("COLUMNS", "100")
            .args(["theme", "show", theme])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let nord = show("nord");
    assert!(!nord.contains("sample text"), "{nord}");
    assert!(
        nord.lines()
            .any(|l| l.contains("ROLE") && l.contains("COLOUR")),
        "no header: {nord}"
    );
    let accent = nord
        .lines()
        .find(|l| l.trim_start().starts_with("accent"))
        .unwrap_or_else(|| panic!("no accent row: {nord}"));
    assert!(
        accent.contains("#88c0d0"),
        "the accent row does not name its colour: {accent:?}"
    );

    let mono = show("mono");
    let header = mono
        .lines()
        .find(|l| l.trim_start().starts_with("header"))
        .unwrap_or_else(|| panic!("no header row: {mono}"));
    assert!(
        header.contains("bold"),
        "mono's roles differ only in emphasis, so the row must say which: {header:?}"
    );
}

/// D301: a role that paints a background says so in both of `theme show`'s
/// answers. The text preview names the pair even piped, where the sample
/// cannot show it, and the JSON carries `bg` beside `fg`.
#[test]
fn theme_show_names_a_roles_background() {
    let dir = fresh_config_dir("theme-show-bg");
    let out = bin("theme-show-bg", &dir)
        .env("COLUMNS", "120")
        .args(["theme", "show", "slate"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let band = text
        .lines()
        .find(|l| l.trim_start().starts_with("surface.selected"))
        .unwrap_or_else(|| panic!("no surface.selected row: {text}"));
    assert!(
        band.contains("#0c2424") && band.contains("#9ce7d4"),
        "the band row must name its text and its background: {band:?}"
    );

    let out = bin("theme-show-bg", &dir)
        .args(["--json", "theme", "show", "slate"])
        .output()
        .expect("run tasqx");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let roles = v
        .get("roles")
        .or_else(|| v.pointer("/data/roles"))
        .expect("roles");
    assert_eq!(roles["surface.selected"]["bg"], "#9ce7d4", "{v}");
    assert_eq!(roles["surface.selected"]["fg"], "#0c2424", "{v}");
    assert_eq!(roles["accent"]["bg"], serde_json::Value::Null, "{v}");
}

/// D119's `theme show` ramp line fits the terminal it is printed on.
///
/// The band preview carries a note saying what 12 means, and at 60 columns the
/// line ran to 66 and wrapped. The note is dropped rather than the line cut,
/// because the swatches and their band starts are the preview and the note
/// only explains it (`docs/maintainers/terminal-style.md` rule 9). It returns at a width
/// that holds it.
#[test]
fn the_theme_show_ramp_line_fits_and_drops_its_note_rather_than_wrap() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("theme-show-width");
    let show = |cols: &str| {
        let out = bin("theme-show-width", &dir)
            .env("COLUMNS", cols)
            .args(["theme", "show", "nord"])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };

    let narrow = show("60");
    let ramp = narrow
        .lines()
        .find(|l| l.contains("urgency.ramp"))
        .unwrap_or_else(|| panic!("no ramp line:\n{narrow}"));
    assert!(ramp.width() <= 60, "{} cells at 60: {ramp:?}", ramp.width());
    assert!(ramp.contains(" 12"), "the band starts were cut: {ramp:?}");

    let wide = show("100");
    assert!(
        wide.contains("as urgent as overdue"),
        "the note is gone even where it fits:\n{wide}"
    );
}
