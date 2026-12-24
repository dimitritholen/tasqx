use super::*;
use crate::test_common::strip_sgr;
use crate::theme::{builtin, default_theme, Caps, ColorDepth};

fn facts() -> Facts {
    Facts {
        version: crate::VERSION,
        store: "/home/x/.local/share/tasqx/tasqx.db".to_string(),
        zone: "Europe/Amsterdam (UTC+01:00)".to_string(),
        pin: None,
    }
}

fn at(cols: usize) -> Ctx {
    let caps = Caps {
        depth: ColorDepth::None,
        ansi: false,
        unicode: true,
    };
    Ctx::new(default_theme(), caps).with_cols(cols)
}

/// [`at`] for a console that cannot draw `·` — a legacy Windows code page,
/// a dumb terminal, anything `Caps::detect_from` reads as non-Unicode.
fn ascii_at(cols: usize) -> Ctx {
    let caps = Caps {
        depth: ColorDepth::None,
        ansi: false,
        unicode: false,
    };
    Ctx::new(default_theme(), caps).with_cols(cols)
}

/// A URL is copied text: whole on one line, undecorated, at every width a
/// terminal can have. It may run PAST the terminal — that is the only
/// honest answer, since a cut URL is a different URL and a wrapped one
/// pastes as two — and nothing else on the screen may.
#[test]
fn a_url_prints_whole_and_only_a_url_may_overflow() {
    let f = facts();
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        let screen = render(&at(cols), &f);
        for url in [LINKEDIN, GITHUB] {
            assert!(
                screen.lines().any(|l| l.ends_with(url)),
                "{url} is broken or decorated at {cols}:\n{screen}"
            );
        }
        for line in screen.lines() {
            if crate::render::width(line) <= cols {
                continue;
            }
            let copied = [LINKEDIN, GITHUB, f.store.as_str(), f.version];
            assert!(
                copied.iter().any(|c| line.ends_with(c)),
                "a line that is not copied text runs past {cols}: {line:?}"
            );
        }
    }
}

/// A label is never cut: `made b…` is not a label. Checked at every width
/// a terminal can have.
///
/// What can break this is a `truncate` on the label, and that is the drift
/// this guard answers. A narrower COLUMN cannot: `render::pad` only ever
/// adds spaces, so a shrunken label column pads less and cuts nothing, and
/// the overflow guard above cannot see it either, since a narrower column
/// makes rows shorter. The column is `fixed` for the alignment and the
/// gap, not as the thing that keeps a label whole.
#[test]
fn a_label_is_never_cut() {
    let f = facts();
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        let screen = render(&at(cols), &f);
        for label in ["made by", "linkedin", "github", "build", "store", "times"] {
            assert!(
                screen.lines().any(|l| l.starts_with(&format!("  {label}"))),
                "the label {label:?} is cut or moved at {cols}:\n{screen}"
            );
        }
    }
}

/// The screen credits its author, by name — the literal name, spelled
/// here as the second copy that catches an edit to the first.
///
/// The first cut asserted `ends_with(AUTHOR)`, which every line satisfies
/// the moment `AUTHOR` is emptied: a guard that could not tell a credit
/// from a blank.
#[test]
fn the_author_is_named() {
    let screen = render(&at(100), &facts());
    let row = screen
        .lines()
        .find(|l| l.starts_with("  made by"))
        .expect("a made by row");
    assert!(
        row.ends_with("Dimitri Tholen"),
        "the author is not credited: {row:?}"
    );
}

/// The build row says what `--version` says, from the one constant both
/// read. A second source would let a credits screen disagree with the flag
/// about which commit this is — and on a tarball build the id is `unknown`,
/// so this is pinned to VERSION itself, never to a sha-shaped pattern.
///
/// Checked at the SOURCE, on `Facts::gather`, which is the path the binary
/// takes. The first cut asserted only against facts the test had built
/// itself, so it proved the renderer prints what it is handed and stayed
/// green while `gather` grew a second source.
#[test]
fn the_build_row_is_what_version_prints() {
    assert_eq!(
        Facts::gather().version,
        crate::VERSION,
        "the screen reads a different build string from `--version`"
    );
    let screen = render(&at(100), &facts());
    let row = screen
        .lines()
        .find(|l| l.trim_start().starts_with("build"))
        .expect("a build row");
    assert!(
        row.ends_with(crate::VERSION),
        "the build row is not `--version`'s own string: {row:?}"
    );
}

/// D382: the times on every screen are on this computer's clock, and `about`
/// says which one that is.
#[test]
fn the_screen_names_the_clock() {
    let screen = render(&at(100), &facts());
    let row = screen
        .lines()
        .find(|l| l.trim_start().starts_with("times"))
        .expect("a times row");
    assert!(
        row.ends_with("  Europe/Amsterdam (UTC+01:00)"),
        "the times row does not name the zone: {row:?}"
    );
}

/// House style rule 7: weight and whitespace separate, nothing is drawn.
#[test]
fn the_screen_draws_no_rule() {
    for cols in [40, 80, 140] {
        for line in render(&at(cols), &facts()).lines() {
            let t = line.trim();
            assert!(
                !(t.chars().count() >= 3 && t.chars().all(|c| c == '─' || c == '-')),
                "a rule is drawn at {cols}: {line:?}"
            );
        }
    }
}

/// Rule 12: the title takes `header`, a label takes `table.label`, and the
/// two differ in the BYTES drawn in every built-in theme and under
/// `NO_COLOR` — `mono` paints `accent` and `header` alike, so naming a role
/// is not enough on its own.
///
/// Compared against the label's OWN paint. The first cut of this test
/// compared the label row's leading escapes with the title's, which cannot
/// fail while the row starts with a two-cell indent: it stayed green with
/// the labels painted `header`.
#[test]
fn the_title_and_the_labels_are_told_apart_in_every_theme() {
    let truecolor = Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let no_color = Caps {
        depth: ColorDepth::None,
        ansi: true,
        unicode: true,
    };
    let mut ctxs: Vec<(String, Ctx)> = crate::theme::BUILTINS
        .iter()
        .map(|n| (n.to_string(), Ctx::new(builtin(n).unwrap(), truecolor)))
        .collect();
    ctxs.push(("NO_COLOR".to_string(), Ctx::new(default_theme(), no_color)));
    // The escapes a role opens with, taken with a sentinel the text never
    // holds. Empty where a role paints nothing at this capability.
    let opener = |ctx: &Ctx, role: &str| -> String {
        let painted = ctx.paint(role, "\u{0}");
        painted[..painted.find('\u{0}').expect("the sentinel survives")].to_string()
    };
    for (theme, ctx) in &ctxs {
        let screen = render(ctx, &facts());
        let lines: Vec<&str> = screen.lines().collect();
        let title = opener(ctx, "header");
        let label = opener(ctx, "table.label");
        assert_ne!(
            title, label,
            "{theme}: the title and a label are drawn with the same bytes"
        );
        assert_eq!(
            lines[0],
            ctx.paint("header", "tasqx"),
            "{theme}: the title is not painted as one"
        );
        let row = lines
            .iter()
            .find(|l| strip_sgr(l).trim_start().starts_with("made by"))
            .expect("the made by row");
        assert!(
            row.contains(&format!("{label}made by")),
            "{theme}: the label does not carry `table.label`'s own paint: {row:?}"
        );
        assert!(
            row.ends_with(AUTHOR),
            "{theme}: the value a label names carries paint of its own: {row:?}"
        );
    }
}

/// A pinned clock is stated, an unpinned one is not (D149).
///
/// The pin reaches the STORE — `created`, `completed` and `active_since`
/// are stamped with it — so a `TASQX_NOW` left exported in a shell silently
/// backdates real work. This row is what makes that visible on the screen
/// that already answers which store and which build, and it names both the
/// variable to unset and the instant in effect, because "pinned" alone
/// tells a reader nothing about what is being written. When there is no
/// pin there is no row: the ordinary case says nothing, so the unusual one
/// is the thing that stands out.
#[test]
fn a_pinned_clock_is_stated_beside_the_store_and_an_unpinned_one_is_silent() {
    let plain = render(&at(100), &facts());
    assert!(
        !plain.contains("clock"),
        "an unpinned run must not carry a clock row:\n{plain}"
    );

    let pinned = Facts {
        pin: Some("2026-09-16T09:00:00Z".to_string()),
        ..facts()
    };
    let screen = strip_sgr(&render(&at(100), &pinned));
    let clock_row = |screen: &str| -> String {
        screen
            .lines()
            .find(|l| l.trim_start().starts_with("clock"))
            .unwrap_or_else(|| panic!("no clock row under a pin:\n{screen}"))
            .to_string()
    };
    let row = clock_row(&screen);
    assert!(row.contains("TASQX_NOW"), "{row:?}");
    assert!(row.ends_with("2026-09-16T09:00:00Z"), "{row:?}");
    assert!(
        row.contains('·'),
        "the Unicode separator is missing: {row:?}"
    );

    // A console that cannot draw `·` gets the house fallback, not mojibake
    // on the one row whose job is to be believed. `Facts` therefore carries
    // the instant alone and the separator is chosen at render time.
    let ascii = clock_row(&strip_sgr(&render(&ascii_at(100), &pinned)));
    assert!(
        !ascii.contains('·') && ascii.contains("TASQX_NOW - 2026-09-16T09:00:00Z"),
        "the non-Unicode clock row must use `-`: {ascii:?}"
    );
    // Directly under the row that says what kind of clock it is.
    let labels: Vec<&str> = screen
        .lines()
        .filter_map(|l| l.trim_start().split("  ").next())
        .collect();
    let times = labels
        .iter()
        .position(|l| *l == "times")
        .expect("times row");
    assert_eq!(labels.get(times + 1), Some(&"clock"), "{labels:?}");
    // The store is still named: the pin is an addition, not a replacement.
    assert!(screen.contains(&pinned.store), "{screen}");
}

/// `about` is a declared `--json` carve-out, with its reason written down:
/// a credits screen is not data, and a method would freeze its shape in the
/// conformance suite (D56).
#[test]
fn about_is_a_declared_json_carve_out() {
    let reason = crate::JSON_CARVE_OUTS
        .iter()
        .find(|(n, _)| *n == "about")
        .map(|(_, why)| *why)
        .expect("`about` is not a declared carve-out");
    assert!(
        !reason.trim().is_empty(),
        "the carve-out must say why, not merely exist"
    );
}
