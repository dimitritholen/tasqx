//! Guards for the scripts that render text through an unquoted heredoc: the
//! Homebrew formula, the Scoop manifest and the release notes.
//!
//! A backtick in such a heredoc runs what it encloses. The formula's comment
//! about the connectors had three commands in backticks, so every render ran
//! `tasqx sync`, `brew install tasqx` and `tasqx sync setup`, on the runner that
//! holds `PACKAGE_REPOS_TOKEN` and against a maintainer's real store, and the
//! comment came out with holes. The exit code was 0.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The end word of the unquoted heredoc `line` opens, if it opens one. `<<<`
/// is a here-string, and a quoted word turns expansion off.
fn unquoted_heredoc(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("<<")?;
    if before.trim_start().starts_with('#') || after.starts_with('<') {
        return None;
    }
    let word = after.strip_prefix('-').unwrap_or(after).trim_start();
    let end = word
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(word.len());
    (end > 0).then(|| &word[..end])
}

/// Whether a backtick in `line` is live: an even number of backslashes before
/// it, none included, leaves it unescaped.
fn has_live_backtick(line: &str) -> bool {
    line.match_indices('`').any(|(at, _)| {
        let slashes = line[..at].chars().rev().take_while(|c| *c == '\\').count();
        slashes % 2 == 0
    })
}

/// How many unquoted heredocs `script` has, and the lines in them, numbered
/// from 1, with a live backtick.
fn scan(script: &str) -> (usize, Vec<String>) {
    let mut lines = script.lines().enumerate();
    let (mut heredocs, mut live) = (0, Vec::new());
    while let Some((_, line)) = lines.next() {
        let Some(end) = unquoted_heredoc(line) else {
            continue;
        };
        heredocs += 1;
        live.extend(
            lines
                .by_ref()
                .take_while(|(_, l)| l.trim_start_matches('\t') != end)
                .filter(|(_, l)| has_live_backtick(l))
                .map(|(n, l)| format!("{}: {}", n + 1, l.trim())),
        );
    }
    (heredocs, live)
}

#[test]
fn no_script_has_a_live_backtick_in_an_unquoted_heredoc() {
    let mut scripts: Vec<PathBuf> = fs::read_dir(root().join("scripts"))
        .expect("scripts/ is readable")
        .map(|e| e.expect("a scripts/ entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "sh"))
        .collect();
    scripts.push(root().join("install.sh"));
    let (mut heredocs, mut live) = (0, Vec::new());
    for path in &scripts {
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (found, lines) = scan(&text);
        heredocs += found;
        let name = path.file_name().unwrap().to_string_lossy();
        live.extend(lines.iter().map(|l| format!("{name}:{l}")));
    }
    assert!(heredocs >= 4, "found {heredocs} heredocs; fix this guard");
    assert!(
        live.is_empty(),
        "these backticks run as commands; write \\` instead:\n{}",
        live.join("\n")
    );
}

#[test]
fn the_scan_tells_a_live_backtick_from_an_escaped_or_quoted_one() {
    let live = |text: &str| scan(text).1;
    assert_eq!(live("cat <<EOF\na `b`\nEOF\n"), ["2: a `b`"]);
    assert_eq!(live("cat <<-EOF >f\n\\\\`b\n\tEOF\n`c`\n"), ["2: \\\\`b"]);
    assert_eq!(scan("cat <<EOF\n\\`b\\`\nEOF\n"), (1, vec![]));
    assert_eq!(scan("cat <<'EOF'\n`b`\nEOF\n"), (0, vec![]));
    assert_eq!(scan("read x <<<\"$y\"\n`b`\n# cat <<EOF\n"), (0, vec![]));
}

/// The two renders, run with stand-ins for `gh` and for what they once ran.
#[cfg(unix)]
mod render {
    use super::root;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output};

    /// Answers `gh release download` with a checksum for every archive, as
    /// `release.yml` writes them: the one made on Windows ends in CRLF. The
    /// file of target `$BROKEN` holds `$HOLDS` instead, or is not there when
    /// that says `missing`.
    const GH: &str = r#"while [ "$1" != --dir ]; do shift; done
n=0
for t in aarch64-apple-darwin.tar.gz x86_64-apple-darwin.tar.gz \
    x86_64-unknown-linux-gnu.tar.gz x86_64-pc-windows-msvc.zip; do
    n=$((n + 1)) f="tasqx-v1.2.3-$t" end='\n'
    case "$t" in *.zip) end='\r\n' ;; esac
    if [ "$t" != "$BROKEN" ]; then
        printf "%064d  %s$end" "$n" "$f" > "$2/$f.sha256"
    elif [ "$HOLDS" != missing ]; then
        printf '%s' "$HOLDS" > "$2/$f.sha256"
    fi
done"#;
    const RECORD: &str = "echo \"${0##*/} $*\" >> \"$CALLS\"";

    /// Each script with the targets it reads a checksum for.
    const TARGETS: [(&str, &str); 4] = [
        ("brew-formula.sh", "aarch64-apple-darwin.tar.gz"),
        ("brew-formula.sh", "x86_64-apple-darwin.tar.gz"),
        ("brew-formula.sh", "x86_64-unknown-linux-gnu.tar.gz"),
        ("scoop-manifest.sh", "x86_64-pc-windows-msvc.zip"),
    ];

    /// Installed by a child, so this process never holds a write fd on an
    /// executable another test's fork could inherit (ETXTBSY).
    fn tool(bin: &Path, name: &str, body: &str) {
        fs::write(bin.join("source"), format!("#!/bin/sh\n{body}\n")).unwrap();
        let ok = Command::new("install")
            .args(["-m", "755", "source", name])
            .current_dir(bin)
            .status()
            .unwrap();
        assert!(ok.success());
    }

    /// Runs `script` for v1.2.3 with the checksum of `broken` holding `holds`,
    /// and shows it ran neither `tasqx` nor `brew`. `PATH` ends at the system
    /// directories, so a regression cannot reach an installed one.
    fn run(script: &str, broken: &str, holds: &str) -> Output {
        let id = std::thread::current().id();
        let dir = std::env::temp_dir().join(format!("tasqx-pr-{}-{id:?}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        tool(&dir, "gh", GH);
        tool(&dir, "tasqx", RECORD);
        tool(&dir, "brew", RECORD);
        let out = Command::new("bash")
            .arg(root().join("scripts").join(script))
            .arg("v1.2.3")
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("CALLS", dir.join("calls"))
            .env("BROKEN", broken)
            .env("HOLDS", holds)
            .output()
            .expect("run bash");
        let calls = fs::read_to_string(dir.join("calls")).unwrap_or_default();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(calls, "", "{script} ran its text");
        out
    }

    /// What `script` prints for a whole release, with nothing on stderr.
    fn render(script: &str) -> String {
        let out = run(script, "", "");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{script}");
        assert!(out.status.success(), "{script}: {}", out.status);
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn the_formula_render_runs_nothing_and_keeps_its_comment() {
        let formula = render("brew-formula.sh");
        let comment = r#"
    # Connectors for `tasqx sync`: it shells out to `tasqx-remote-<name>` on
    # PATH, so leaving them out of `bin` would make `brew install tasqx` a
    # `tasqx sync setup` that can never find a remote.
    bin.install "tasqx-remote-dir"
"#;
        assert!(formula.contains(comment), "{formula}");
        for (n, (_, target)) in TARGETS[..3].iter().enumerate() {
            let pair = format!("{target}\"\n      sha256 \"{:064}\"\n", n + 1);
            assert!(formula.contains(&pair), "no {pair} in {formula}");
        }
        assert!(formula.ends_with("\nend\n"), "{formula}");
    }

    #[test]
    fn the_manifest_render_runs_nothing() {
        let manifest = render("scoop-manifest.sh");
        assert!(manifest.contains(&format!("\"hash\": \"{:064}\"\n", 4)));
        assert!(manifest.contains("tasqx-v$version-x86_64-pc-windows-msvc.zip"));
    }

    /// Every way the checksum file of `target` can be wrong has to stop
    /// `script`, name the file and print no part of a render.
    fn refuses_a_bad_checksum(script: &str, target: &str) {
        let file = format!("tasqx-v1.2.3-{target}");
        let sum = "0".repeat(64);
        for holds in [
            "missing",
            "",
            "\n",
            "Not Found\n",
            &format!("  {file}\n"),
            &format!("{sum}\n"),
            &format!("{}  {file}\n", &sum[1..]),
            &format!("0{sum}  {file}\n"),
            &format!("{}  {file}\n", "g".repeat(64)),
            &format!("{sum}  tasqx-v1.2.2-{target}\n"),
            &format!("{sum}  {file}\n{sum}  {file}\n"),
        ] {
            let out = run(script, target, holds);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let seen = format!("{script} with {target} holding {holds:?}: {stderr}");
            assert!(!out.status.success(), "exit 0 from {seen}");
            assert!(out.stdout.is_empty(), "a partial render from {seen}");
            let name = format!("{file}.sha256");
            assert!(stderr.contains(&name), "unnamed: {seen}");
        }
    }

    /// A formula with `sha256 ""` in it once left with exit code 0, and
    /// `release.yml` opens a pull request with whatever a render that
    /// succeeded printed.
    #[test]
    fn a_bad_checksum_for_any_target_stops_the_formula() {
        for (script, target) in &TARGETS[..3] {
            refuses_a_bad_checksum(script, target);
        }
    }

    #[test]
    fn a_bad_checksum_stops_the_manifest() {
        let (script, target) = TARGETS[3];
        refuses_a_bad_checksum(script, target);
    }
}
