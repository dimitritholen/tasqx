//! What the README says about itself: platforms, the Rust floor, the theme count
//! and its one picture.

use super::support::{readme, root, word};
use std::fs;

/// The README names the platforms CI tests on, and that sentence must agree with
/// the matrix in `.github/workflows/ci.yml`.
///
/// # Why this is worth a guard
///
/// It has now drifted twice, in opposite directions. It said "Linux and Windows"
/// while the Windows job had been red for a week, and then it went on saying
/// "macOS binaries are built and released but not yet covered by the test matrix"
/// in the very commit that added `macos-latest` to the matrix. Both readings were
/// wrong at the moment somebody would have relied on them, and no gate could see
/// either: the workflow is YAML that no Rust test parses, and the README is prose.
///
/// The matrix is the registry and the README restates it, which is the D30 shape
/// this repository keeps paying for. So the list is READ out of the workflow — a
/// deliberately small parse, since pulling in a YAML crate for one line would be
/// a dependency the supply-chain job then has to carry — and every platform in it
/// must be named in the sentence.
///
/// # The check is scoped to the CI SENTENCES, and that is load-bearing
///
/// The first version of this guard asked whether the README contained the word
/// "macos" anywhere. It passed while the CI sentence still said "Linux and
/// Windows", because the install section mentions macOS binaries three
/// paragraphs earlier — a guard that cannot fail, written in the commit whose
/// whole purpose was to stop unguarded prose. So membership is decided by the
/// lines that ANNOUNCE the matrix, found by the phrase they open with.
///
/// Deliberately one-directional: it fails when the workflow gains a platform
/// those lines do not name, which is the direction that misleads a reader. It
/// cannot catch a line naming a platform the workflow dropped; that would need
/// the sentence itself to be machine-readable, and rewriting English to suit a
/// parser is a worse trade than the half-guard.
#[test]
fn readme_names_every_platform_the_ci_matrix_tests() {
    let ci = fs::read_to_string(root().join(".github/workflows/ci.yml"))
        .expect("the CI workflow is readable");
    let line = ci
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("os: ["))
        .expect("ci.yml declares an `os: [...]` matrix; if that moved, fix this guard");
    let platforms: Vec<&str> = line
        .trim_start_matches("os: [")
        .trim_end_matches(']')
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    assert!(
        platforms.len() >= 2,
        "parsed {platforms:?} out of {line:?} — the matrix format changed and \
         this guard is checking almost nothing"
    );

    // The sentences that announce the matrix, not the whole document. Both
    // README paragraphs about CI open with this phrase; anything else that
    // happens to mention a platform (the install section lists the release
    // targets) is none of this guard's business and must not satisfy it.
    const ANNOUNCES_THE_MATRIX: &str = "ci runs the suite on";
    let readme = readme().to_lowercase();
    let claims: Vec<&str> = readme
        .lines()
        .filter(|l| l.contains(ANNOUNCES_THE_MATRIX))
        .collect();
    assert!(
        !claims.is_empty(),
        "no README line contains {ANNOUNCES_THE_MATRIX:?}, so this guard is \
         checking nothing. Either the sentence was reworded — update the phrase \
         here — or the README stopped saying which platforms CI covers."
    );

    for platform in &platforms {
        // `ubuntu-latest` is called Linux in prose, and rightly: the README is
        // for humans choosing a machine, not for someone reading a runner label.
        let prose = match *platform {
            p if p.starts_with("ubuntu") => "linux",
            p if p.starts_with("windows") => "windows",
            p if p.starts_with("macos") => "macos",
            other => panic!(
                "unknown runner {other:?} in the CI matrix; teach this guard what \
                 to call it in prose rather than dropping it from the check"
            ),
        };
        let named = claims.iter().filter(|c| c.contains(prose)).count();
        assert_eq!(
            named,
            claims.len(),
            "the CI matrix tests on {platform}, and only {named} of the \
             {} README sentence(s) announcing the matrix say {prose:?}. A reader \
             deciding whether their platform is covered is given the wrong \
             answer, and nothing else in the build can tell.",
            claims.len()
        );
    }
}

/// The README's "Rust N.M or newer" is a hand-copy of the workspace
/// `rust-version` — a MEASURED floor (see the comment on the field) that moves
/// with the lockfile. A stale figure sends a builder to a toolchain the build
/// then fails on with an error that names neither the README nor the floor.
#[test]
fn readme_rust_floor_equals_the_workspace_rust_version() {
    let readme = readme();
    let manifest = fs::read_to_string(root().join("Cargo.toml")).expect("workspace Cargo.toml");
    let real = manifest
        .lines()
        .find_map(|l| l.trim().strip_prefix("rust-version = \""))
        .and_then(|rest| rest.split('"').next())
        .expect("the workspace Cargo.toml declares rust-version");

    // The claim must be present with the real figure…
    let needle = format!("Rust {real} or newer");
    assert!(
        readme.contains(&needle),
        "the README no longer says {needle:?} — did the measured floor move?"
    );
    // …and no other versioned "Rust N.M" claim may contradict it. Scanned, not
    // assumed singular: a second paragraph restating the floor is exactly how
    // the first copy went stale.
    let mut checked = 0;
    for (i, _) in readme.match_indices("Rust ") {
        let tail = &readme[i + "Rust ".len()..];
        if !tail.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let claimed: String = tail
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        assert_eq!(
            claimed, real,
            "the README claims Rust {claimed} somewhere, but the measured floor is {real}"
        );
        checked += 1;
    }
    assert!(checked >= 1, "the version scan found no 'Rust N.M' claim");
}

/// "Five built-in themes" is a count of `theme::BUILTINS`, restated by hand.
/// The verb table taught this lesson already: a spelled-out number reads
/// exactly like a right one after the list underneath it grows.
#[test]
fn readme_theme_count_matches_the_builtins() {
    let builtins = tasqx_cli::THEME_BUILTINS.len();
    assert!(builtins >= 5, "the built-in theme set shrank: {builtins}");
    let claim = format!("{} built-in themes", word(builtins));
    assert!(
        readme().contains(&claim),
        "the README no longer says {claim:?} — did theme::BUILTINS change?"
    );
}

/// The README shows no picture but the logo (D290): no screenshot, no
/// recording, no badge. A picture of a screen goes stale with every change to
/// that screen and nothing here can tell, and the pitch has to read without
/// one. Every image the README embeds, as markdown `![..](..)` or as an HTML
/// `src=` / `srcset=`, must come from `docs/brand/` and sit above the first
/// `## ` heading, which is the logo slot; and there must be one, so an empty
/// scan cannot pass for a clean one.
#[test]
fn readme_shows_no_picture_but_the_logo() {
    let readme = readme();
    let first_heading = readme.find("\n## ").expect("the README has sections");
    let mut sources: Vec<(usize, &str)> = Vec::new();
    for (at, open) in readme.match_indices("![") {
        let tail = &readme[at + open.len()..];
        let src = tail
            .split_once("](")
            .and_then(|(_, rest)| rest.split(')').next())
            .unwrap_or("");
        sources.push((at, src));
    }
    for attr in ["src=\"", "srcset=\""] {
        for (at, open) in readme.match_indices(attr) {
            let tail = &readme[at + open.len()..];
            sources.push((at, tail.split('"').next().unwrap_or("")));
        }
    }
    assert!(
        !sources.is_empty(),
        "the README embeds no image at all, so the logo slot at its top is gone"
    );
    for (at, src) in sources {
        assert!(
            src.starts_with("docs/brand/"),
            "the README embeds {src:?}; since D290 the only picture it shows is \
             the logo from docs/brand/"
        );
        // The relative-link guard reads `](` only, so an `<img>` or a
        // `<source srcset>` naming a deleted brand file is checked here.
        assert!(
            root().join(src).is_file(),
            "the README embeds {src:?}, and that file does not exist"
        );
        assert!(
            at < first_heading,
            "the README embeds {src:?} below its first section heading; the logo \
             slot is the top of the page"
        );
    }
}
