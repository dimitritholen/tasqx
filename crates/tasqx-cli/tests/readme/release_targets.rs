//! What a release ships, and every script and document that names it.

use super::support::{readme, root, wiki};
use std::collections::BTreeSet;
use std::fs;

/// The version this tree builds has a `CHANGELOG.md` section, spelled the way
/// the release workflow looks for it.
///
/// `release.yml` lifts the `## X.Y.Z` section into the release notes, and a tag
/// whose section is missing still publishes — with only the generated commit
/// list, which is the release page nobody reads. The version bump is the moment
/// the section has to exist, and nothing else notices its absence until the
/// release is already public. So the bump is what goes red.
#[test]
fn the_changelog_has_a_section_for_the_workspace_version() {
    let changelog =
        fs::read_to_string(root().join("CHANGELOG.md")).expect("CHANGELOG.md is readable");
    let heading = format!("## {}", env!("CARGO_PKG_VERSION"));
    let body: Vec<&str> = changelog
        .lines()
        .skip_while(|l| *l != heading)
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert!(
        changelog.lines().any(|l| l == heading),
        "CHANGELOG.md has no `{heading}` line, so the release workflow would publish \
         this version with generated notes only"
    );
    assert!(
        !body.is_empty(),
        "CHANGELOG.md's `{heading}` section is empty"
    );
}

/// Every archive the Homebrew formula points at is one the release workflow
/// actually builds.
///
/// `scripts/brew-formula.sh` names three targets and `release.yml` builds five;
/// nothing connected the two lists. A target renamed or dropped in the matrix
/// leaves the formula rendering URLs to files the release never published, and
/// the formula is generated per tag precisely so that it is never checked in
/// and never reviewed — so the first reader of the mistake is somebody running
/// `brew install`, getting a 404, and having no reason to suspect the tap.
///
/// One-directional on purpose, like the CI-platform guard in
/// `readme_claims.rs`: it fails when
/// the formula names something the matrix does not build, which is the
/// direction that ships a broken install. The matrix building a target the
/// formula ignores is deliberate — Homebrew has nowhere to put the Windows zip.
#[test]
fn the_brew_formula_names_targets_the_release_workflow_builds() {
    let script = fs::read_to_string(root().join("scripts/brew-formula.sh"))
        .expect("scripts/brew-formula.sh is readable");
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect("the release workflow is readable");

    let built: Vec<&str> = workflow
        .lines()
        .filter_map(|l| l.trim().strip_prefix("target: "))
        .map(str::trim)
        .collect();
    assert!(
        built.len() >= 3,
        "parsed {built:?} out of release.yml — the matrix format changed and this \
         guard is checking almost nothing"
    );

    // The archive names the script builds its URLs from, read out of the
    // `tasqx-${TAG}-<target>.tar.gz` assignments rather than re-listed here.
    let named: Vec<&str> = script
        .lines()
        .filter_map(|l| l.split_once("=\"tasqx-${TAG}-"))
        .filter_map(|(_, rest)| rest.split(".tar.gz").next())
        .collect();
    assert_eq!(
        named.len(),
        3,
        "found {named:?} archive names in brew-formula.sh; expected the three \
         Homebrew can serve"
    );

    for target in &named {
        assert!(
            built.contains(target),
            "the formula points at a {target} archive, which release.yml does not \
             build — it builds {built:?}. `brew install` would 404."
        );
    }

    // And the stem the script assumes is the stem the workflow writes.
    assert!(
        workflow.contains("STAGE=\"tasqx-${VERSION}-${{ matrix.target }}\""),
        "release.yml no longer names archives `tasqx-<version>-<target>`, which is \
         the shape brew-formula.sh builds its URLs from"
    );
}

/// The one target the Scoop manifest serves is one the release workflow
/// actually builds.
///
/// `scripts/scoop-manifest.sh` is a fourth declaration site for the platform
/// list, with the same failure shape as the brew formula above: the manifest is
/// generated per tag precisely so it is never checked in and never reviewed,
/// so a target renamed or dropped in the matrix leaves it rendering a URL —
/// and an `autoupdate` template — to files the release never published, and
/// the first reader of the mistake is somebody running `scoop install`,
/// getting a 404, and having no reason to suspect the bucket.
///
/// The script funnels every use of the triple (URL, `extract_dir`, the
/// autoupdate template) through a single `TARGET=` assignment, which is the
/// line read here — so one declaration site is guarded and covers all four
/// uses. One-directional on purpose, like both guards above: the matrix
/// building targets Scoop ignores is deliberate — Scoop has nowhere to put a
/// darwin or linux archive.
#[test]
fn the_scoop_manifest_names_a_target_the_release_workflow_builds() {
    let script = fs::read_to_string(root().join("scripts/scoop-manifest.sh"))
        .expect("scripts/scoop-manifest.sh is readable");
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect("the release workflow is readable");

    let built: Vec<&str> = workflow
        .lines()
        .filter_map(|l| l.trim().strip_prefix("target: "))
        .map(str::trim)
        .collect();
    assert!(
        built.len() >= 3,
        "parsed {built:?} out of release.yml — the matrix format changed and this \
         guard is checking almost nothing"
    );

    let named: Vec<&str> = script
        .lines()
        .filter_map(|l| l.strip_prefix("TARGET=\""))
        .filter_map(|l| l.strip_suffix('"'))
        .collect();
    assert_eq!(
        named.len(),
        1,
        "found {named:?} TARGET assignments in scoop-manifest.sh; expected exactly \
         the one Windows target Scoop can serve"
    );

    for target in &named {
        assert!(
            built.contains(target),
            "the manifest points at a {target} archive, which release.yml does not \
             build — it builds {built:?}. `scoop install` would 404."
        );
    }

    // And the stem the script assumes is the stem the workflow writes.
    assert!(
        workflow.contains("STAGE=\"tasqx-${VERSION}-${{ matrix.target }}\""),
        "release.yml no longer names archives `tasqx-<version>-<target>`, which is \
         the shape scoop-manifest.sh builds its URLs from"
    );
}

/// Every target triple an installer script can emit, read out of the script
/// rather than re-listed here.
///
/// A triple is recognised as a maximal run of `[a-z0-9_-]` that is a *whole*
/// quoted string — a quote character immediately on both sides — and that splits
/// into three or more non-empty `-` components. Both halves of that rule are
/// load-bearing:
///
/// - Quoted-content-only, because the scripts *talk about* triples they do not
///   map. `install.ps1` explains in a comment that "there is no
///   aarch64-pc-windows-msvc in the release matrix", and a scan that matched
///   triples anywhere in the file would read that sentence as a mapping and
///   redden a clean tree.
/// - Whole-string, because a bare run scan also matches the `0-9a-f` inside a
///   `[0-9a-fA-F]{64}` character class.
///
/// The cost of the rule is that a quoted string with three or more hyphenated
/// lowercase parts and no other characters would be read as a target. Nothing in
/// either script is shaped that way today, and the failure mode is a loud red
/// build naming the string, not a silent miss.
fn targets_a_script_can_emit(script: &str) -> BTreeSet<&str> {
    let bytes = script.as_bytes();
    let in_run = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-';
    let is_quote = |c: u8| c == b'\'' || c == b'"';

    let mut found = BTreeSet::new();
    let mut i = 0;
    while i < bytes.len() {
        if !in_run(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && in_run(bytes[i]) {
            i += 1;
        }
        let quoted =
            start > 0 && is_quote(bytes[start - 1]) && i < bytes.len() && is_quote(bytes[i]);
        // Every byte of the run is ASCII, so these indices are char boundaries.
        let span = &script[start..i];
        if quoted && span.split('-').count() >= 3 && !span.split('-').any(str::is_empty) {
            found.insert(span);
        }
    }
    found
}

/// Every target an installer can hand to the download URL is one the release
/// workflow actually builds.
///
/// The installers are a third and fourth declaration site for the platform list,
/// after the release matrix and the Homebrew formula, and they are the two that
/// run on a stranger's machine with a pipe into `sh`. Adding a mapping here
/// costs one line and looks harmless; if the matrix has no matching job the
/// script resolves a real-looking archive name, requests it, and the user gets a
/// 404 from a URL that reads correctly. Nothing else in the tree would have
/// noticed — the scripts are shell and PowerShell that no Rust test parses.
///
/// One-directional on purpose, exactly like the brew guard above: it fails when
/// an installer names something the matrix does not build, which is the
/// direction that ships a broken install. A matrix target no installer maps yet
/// is the opposite case and is deliberate — the user gets the scripts' own "no
/// prebuilt binary for <platform>" message, which is a clean answer rather than
/// a broken one, and is not this test's business.
///
/// Read at runtime rather than through `include_str!`. The `include_str!` gates
/// live in `tasqx-core` and every file they embed is part of that crate's own
/// testing regime; pulling shell scripts in there would make the headless engine
/// fail to *compile* when an installer is renamed, and would turn a missing file
/// into a compile error instead of a readable message.
///
/// It also checks the other end of the same two files: the release job attaches
/// them to every tagged release, so a pinned URL exists beside the `main` one the
/// README fetches, and rename either end alone and this reddens. That half is a
/// read of the workflow's *text* — it never reaches the network, so it says
/// nothing about whether any published release really carries the assets. Only a
/// tag can answer that.
#[test]
fn the_installers_map_only_targets_the_release_workflow_builds() {
    let sh = fs::read_to_string(root().join("install.sh")).expect("install.sh is readable");
    let ps1 = fs::read_to_string(root().join("install.ps1")).expect("install.ps1 is readable");
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect("the release workflow is readable");

    let built: Vec<&str> = workflow
        .lines()
        .filter_map(|l| l.trim().strip_prefix("target: "))
        .map(str::trim)
        .collect();
    assert!(
        built.len() >= 3,
        "parsed {built:?} out of release.yml — the matrix format changed and this \
         guard is checking almost nothing"
    );

    for (name, script) in [("install.sh", &sh), ("install.ps1", &ps1)] {
        let mapped = targets_a_script_can_emit(script);
        println!("{name} can emit {mapped:?}; release.yml builds {built:?}");
        assert!(
            !mapped.is_empty(),
            "parsed no target triples out of {name} — the way it names targets \
             changed and this guard is now checking nothing"
        );

        for target in &mapped {
            assert!(
                built.contains(target),
                "{name} maps {target}, which release.yml does not build — it builds \
                 {built:?}. The installer would resolve a download URL that 404s."
            );
        }
    }

    // And every script the README bootstraps from is one the release job
    // attaches, so the tagged URL and the moving `main` one name the same file.
    // The names come out of the README's raw `.../main/<file>` URLs rather than
    // being re-listed here, and are matched as whole arguments of the publish
    // command — renaming the file on either side alone reddens.
    let readme = readme();
    let bootstrapped: BTreeSet<&str> = readme
        .match_indices("/main/")
        .filter_map(|(at, sep)| {
            let rest = &readme[at + sep.len()..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '_' | '-'))
                .unwrap_or(rest.len());
            (end > 0).then_some(&rest[..end])
        })
        .collect();
    assert_eq!(
        bootstrapped.len(),
        2,
        "found {bootstrapped:?} behind the README's raw `/main/` URLs; expected the \
         two bootstrap scripts, and a scan that finds anything else is reading \
         something other than the one-liners"
    );

    let publish = workflow
        .lines()
        .find(|l| l.trim_start().starts_with("gh release create"))
        .expect("release.yml still publishes with `gh release create`");
    let attached: BTreeSet<&str> = publish.split_whitespace().collect();
    for script in &bootstrapped {
        assert!(
            attached.contains(script),
            "the README bootstraps from {script}, which the release job does not \
             upload — it runs `{}`. Anyone pinning a tagged installer URL would get \
             a 404 while the `main` one kept working.",
            publish.trim()
        );
    }
}

/// The "Prebuilt targets:" line each installer prints when it refuses a
/// platform names exactly what the release workflow builds.
///
/// That line is the user's only answer to "is there a binary for my machine?",
/// so a stale one sends them off to build from source for a platform that has an
/// archive. It happened: D259 added `aarch64-unknown-linux-gnu` to the matrix
/// and to `install.sh`, while `install.ps1`'s copy of the list kept saying there
/// was no ARM Linux build (task #131). Two-directional, unlike the mapping guard
/// above, because a missing entry is the defect here, not a clean refusal.
#[test]
fn the_installers_refusal_lists_every_target_the_release_workflow_builds() {
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect("the release workflow is readable");
    let built: BTreeSet<String> = workflow
        .lines()
        .filter_map(|l| l.trim().strip_prefix("target: "))
        .map(|triple| {
            let triple = triple.trim();
            let arch = triple.split('-').next().unwrap_or_default();
            let os = if triple.contains("-linux-") {
                "linux"
            } else if triple.contains("-apple-darwin") {
                "macos"
            } else if triple.contains("-windows-") {
                "windows"
            } else {
                panic!("release.yml builds {triple}, an OS this guard cannot name")
            };
            format!("{arch}-{os}")
        })
        .collect();
    assert!(
        built.len() >= 3,
        "parsed {built:?} out of release.yml — the matrix format changed"
    );

    for name in ["install.sh", "install.ps1"] {
        let script = fs::read_to_string(root().join(name)).expect("installer is readable");
        let listed: BTreeSet<String> = script
            .lines()
            .find_map(|l| l.split_once("Prebuilt targets: "))
            .map(|(_, rest)| {
                rest.split(['.', '"', '\''])
                    .next()
                    .unwrap_or_default()
                    .split(", ")
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_else(|| panic!("{name} no longer prints a `Prebuilt targets:` line"));
        assert_eq!(
            listed, built,
            "{name}'s refusal names {listed:?} as the prebuilt targets, but \
             release.yml builds {built:?}"
        );
    }
}

/// The `brew` and `scoop` lines in the README's console blocks, trimmed.
fn package_manager_lines(doc: &str) -> BTreeSet<String> {
    let mut lines = BTreeSet::new();
    let mut in_console = false;
    for line in doc.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_console = !in_console && line == "```console";
            continue;
        }
        if in_console && (line.starts_with("brew ") || line.starts_with("scoop ")) {
            lines.insert(line.to_string());
        }
    }
    lines
}

/// The README quick guide installs through Homebrew and Scoop with the same
/// commands Getting Started gives, and both name the tap and bucket the release
/// job bumps.
///
/// # Why this is worth a guard
///
/// D290 took both channels out of the quick guide while they shipped v0.14.0
/// (task #99), and putting them back is a hand edit of a second copy of
/// commands the wiki already owns. A tap or bucket renamed in one place, or a
/// trust step added to one page and not the other, sends a reader to a
/// command that fails, and only an install would notice. So the README's
/// lines must each appear in Getting Started, the install commands must be
/// there at all, and the repositories they name must be the ones
/// `.github/workflows/release.yml` bumps.
#[test]
fn the_readme_package_manager_commands_match_the_wiki_and_the_bumped_repos() {
    let readme_lines = package_manager_lines(&readme());
    let wiki_lines = package_manager_lines(&wiki("Getting-Started.md"));
    for needed in [
        "brew install dimitritholen/tasqx/tasqx",
        "scoop bucket add tasqx https://github.com/dimitritholen/scoop-tasqx",
        "scoop install tasqx",
    ] {
        assert!(
            readme_lines.contains(needed),
            "the README quick guide has no `{needed}` in a console block; it shows \
             {readme_lines:?}. Homebrew and Scoop ship the latest release again \
             (task #99), so the guide lists them."
        );
    }
    let missing: Vec<&String> = readme_lines.difference(&wiki_lines).collect();
    assert!(
        missing.is_empty(),
        "the README gives {missing:?}, which Getting-Started.md does not; the two \
         pages disagree on how to install"
    );
    let release = fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect("release.yml is readable");
    for repo in ["homebrew-tasqx", "scoop-tasqx"] {
        assert!(
            release.contains(&format!("bump {repo} ")),
            "release.yml no longer bumps {repo}, which the README installs from"
        );
    }
}
