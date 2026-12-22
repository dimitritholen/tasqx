//! Guards for the scripts that render text through an unquoted heredoc: the
//! Homebrew formula, the Scoop manifest and the release notes.
//!
//! A backtick in such a heredoc runs what it encloses. The formula's comment
//! about the connectors had three commands in backticks, so every render ran
//! `tasqx sync`, `brew install tasqx` and `tasqx sync setup`, on the runner that
//! holds `PACKAGE_REPOS_TOKEN` and against a maintainer's real store, and the
//! comment came out with holes. The exit code was 0.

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
    use std::process::Command;

    /// Answers `gh release download` with a checksum for every archive.
    const GH: &str = r#"while [ "$1" != --dir ]; do shift; done
for t in aarch64-apple-darwin.tar.gz x86_64-apple-darwin.tar.gz \
    x86_64-unknown-linux-gnu.tar.gz x86_64-pc-windows-msvc.zip; do
    echo "sum-$t  tasqx-v1.2.3-$t" > "$2/tasqx-v1.2.3-$t.sha256"
done"#;
    const RECORD: &str = "echo \"${0##*/} $*\" >> \"$CALLS\"";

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

    /// What `script` prints for v1.2.3, once it is shown to have run neither
    /// `tasqx` nor `brew` and to have said nothing on stderr. `PATH` ends at
    /// the system directories, so a regression cannot reach an installed one.
    fn render(script: &str) -> String {
        let dir = std::env::temp_dir().join(format!("tasqx-{script}-{}", std::process::id()));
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
            .output()
            .expect("run bash");
        let calls = fs::read_to_string(dir.join("calls")).unwrap_or_default();
        fs::remove_dir_all(&dir).unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            (calls.as_str(), &*stderr),
            ("", ""),
            "{script} ran its text"
        );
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
        assert!(formula.contains(r#"sha256 "sum-aarch64-apple-darwin.tar.gz""#));
        assert!(formula.ends_with("\nend\n"), "{formula}");
    }

    #[test]
    fn the_manifest_render_runs_nothing() {
        let manifest = render("scoop-manifest.sh");
        assert!(manifest.contains(r#""hash": "sum-x86_64-pc-windows-msvc.zip""#));
        assert!(manifest.contains("tasqx-v$version-x86_64-pc-windows-msvc.zip"));
    }
}
