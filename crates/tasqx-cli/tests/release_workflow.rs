//! Guards for the tap-and-bucket bump in `.github/workflows/release.yml`
//! (DESIGN.md D295).
//!
//! v0.16.0 published while `PACKAGE_REPOS_TOKEN` had expired. The bump job runs
//! after the publish, died on "401 Bad credentials", and Homebrew and Scoop
//! stayed two releases behind. So a job checks the token with
//! `scripts/package-token-check.sh` before anything is published, `release`
//! waits on it, and the render reads the public release with the workflow's
//! own token, so a bad PAT is reported by the check that names it and not by a
//! render that looks broken.
//!
//! Parsing is line-based like the other workflow guards (`desktop_workflow.rs`):
//! no YAML model, and every scan pins a floor so an empty one cannot pass.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn workflow() -> String {
    fs::read_to_string(root().join(".github/workflows/release.yml"))
        .expect(".github/workflows/release.yml is readable")
}

fn script() -> String {
    fs::read_to_string(root().join("scripts/package-token-check.sh"))
        .expect("scripts/package-token-check.sh is readable")
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines of the block opened by the line equal to `header`, up to the
/// next non-comment line at that indent or less.
fn block<'a>(text: &'a str, header: &str) -> Vec<&'a str> {
    let mut lines = text.lines();
    lines
        .by_ref()
        .find(|l| *l == header)
        .unwrap_or_else(|| panic!("release.yml has no line {header:?}; fix this guard"));
    let depth = indent(header);
    lines
        .take_while(|l| l.trim().is_empty() || l.trim().starts_with('#') || indent(l) > depth)
        .collect()
}

/// The value of the first `key:` line in a block, comments ignored.
fn value<'a>(lines: &[&'a str], key: &str) -> Option<&'a str> {
    lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

#[test]
fn the_publish_job_waits_for_the_package_token_check() {
    let text = workflow();
    let release = block(&text, "  release:");
    let needs = value(&release, "needs").expect("the release job has a needs: line");
    assert!(
        needs.contains("package-token"),
        "`release` needs {needs}: it must also need `package-token`, or a release \
         goes out that the tap and bucket cannot follow (D295)"
    );
    assert!(
        needs.contains("build"),
        "`release` needs {needs}: it must still need `build`"
    );
}

#[test]
fn the_package_token_job_runs_the_check_with_the_package_secret() {
    let text = workflow();
    let job = block(&text, "  package-token:");
    assert!(
        value(&job, "if").is_none(),
        "`package-token` must run on dispatch rehearsals too, so it takes no if:"
    );
    assert!(
        value(&job, "needs").is_none(),
        "`package-token` must start at once, beside version-guard, so it takes no needs:"
    );
    let body = job.join("\n");
    for want in [
        "GH_TOKEN: ${{ secrets.PACKAGE_REPOS_TOKEN }}",
        "bash scripts/package-token-check.sh",
    ] {
        assert!(body.contains(want), "`package-token` lacks {want:?}");
    }
}

/// The render and the newest-release lookup read public release data; with
/// the PAT they would fail first and blame a render step for a token problem.
#[test]
fn the_render_reads_the_release_with_the_workflow_token() {
    let text = workflow();
    let job = block(&text, "  package-managers:");
    let run: Vec<&str> = job
        .iter()
        .map(|l| l.trim())
        .filter(|l| {
            l.contains("scripts/brew-formula.sh")
                || l.contains("scripts/scoop-manifest.sh")
                || l.contains("gh release view")
        })
        .collect();
    assert_eq!(
        run.len(),
        3,
        "expected the two renders and the release lookup in package-managers, found {run:?}"
    );
    for line in run {
        assert!(
            line.contains("GH_TOKEN=\"${RELEASE_TOKEN}\""),
            "{line:?} must run with GH_TOKEN=\"${{RELEASE_TOKEN}}\", the workflow token"
        );
    }
    let body = job.join("\n");
    assert!(
        body.contains("RELEASE_TOKEN: ${{ github.token }}"),
        "package-managers must set RELEASE_TOKEN from github.token"
    );
}

/// Every repository the bump pushes to is one the check reads, so a new
/// package repo cannot be added to the bump without the check covering it.
#[test]
fn the_check_covers_every_repo_the_bump_pushes() {
    let text = workflow();
    let job = block(&text, "  package-managers:");
    let mut bumped: Vec<&str> = job
        .iter()
        .filter_map(|l| l.trim().strip_prefix("bump "))
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    bumped.sort_unstable();
    assert_eq!(
        bumped,
        ["homebrew-tasqx", "scoop-tasqx"],
        "the bump's repos changed; update REPOS in scripts/package-token-check.sh and this floor"
    );

    let script = script();
    let repos = script
        .lines()
        .find_map(|l| l.strip_prefix("REPOS=("))
        .and_then(|l| l.strip_suffix(')'))
        .expect("scripts/package-token-check.sh has a REPOS=(...) line");
    let mut checked: Vec<&str> = repos.split_whitespace().collect();
    checked.sort_unstable();
    assert_eq!(
        checked, bumped,
        "the token check must read every bumped repo"
    );
}

/// The script itself, against a stand-in `gh` on `PATH`.
#[cfg(unix)]
mod script {
    use super::root;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tasqx-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    /// Write an executable from a child `sh`, so this multi-threaded test
    /// binary never holds a write fd on it (ETXTBSY; see `setup/support.rs`).
    fn write_script(path: &Path, text: &str) {
        let ok = Command::new("sh")
            .args([
                "-c",
                "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
                "sh",
            ])
            .arg(path)
            .arg(text)
            .status()
            .unwrap()
            .success();
        assert!(ok, "cannot write {}", path.display());
    }

    /// A `gh` that logs its arguments and answers as `STUB_GH` says: `401`
    /// fails the way an expired token does, `ok:<stamp>` succeeds with that
    /// expiry header, and `ok:` succeeds with none.
    const STUB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$STUB_LOG"
case "$STUB_GH" in
401)
    echo "HTTP 401: Bad credentials (https://api.github.com/$3)" >&2
    exit 1 ;;
ok:)
    printf 'HTTP/2.0 200 OK\r\nContent-Type: application/json\r\n\r\n{"full_name":"x"}\n' ;;
ok:*)
    printf 'HTTP/2.0 200 OK\r\nGithub-Authentication-Token-Expiration: %s\r\n\r\n{"full_name":"x"}\n' "${STUB_GH#ok:}" ;;
esac
"#;

    /// 2026-11-21 00:00:00 UTC, the day v0.16.0 shipped.
    const NOW: &str = "1795219200";

    fn run(tag: &str, token: Option<&str>, stub: &str) -> (i32, String, String) {
        let dir = scratch(tag);
        write_script(&dir.join("gh"), STUB);
        let log = dir.join("gh.log");
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let mut c = Command::new("bash");
        c.arg(root().join("scripts/package-token-check.sh"))
            .env("PATH", path)
            .env("STUB_GH", stub)
            .env("STUB_LOG", &log)
            .env("PACKAGE_TOKEN_NOW", NOW)
            .env_remove("PACKAGE_TOKEN_WARN_DAYS");
        match token {
            Some(t) => c.env("GH_TOKEN", t),
            None => c.env_remove("GH_TOKEN"),
        };
        let out: Output = c.output().expect("run bash");
        let calls = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            calls,
        )
    }

    #[test]
    fn an_unset_token_fails_naming_the_secret_and_calls_nothing() {
        let (code, out, calls) = run("ptc-unset", None, "ok:");
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("::error::") && out.contains("PACKAGE_REPOS_TOKEN"));
        assert!(calls.is_empty(), "gh was called: {calls}");
    }

    /// The v0.16.0 failure: the token is set but GitHub rejects it.
    #[test]
    fn a_rejected_token_fails_naming_the_secret_and_the_repo() {
        let (code, out, _) = run("ptc-401", Some("expired"), "401");
        assert_eq!(code, 1, "{out}");
        for want in [
            "::error::",
            "PACKAGE_REPOS_TOKEN",
            "dimitritholen/homebrew-tasqx",
            "Bad credentials",
            "gh secret set PACKAGE_REPOS_TOKEN",
        ] {
            assert!(out.contains(want), "no {want:?} in {out}");
        }
    }

    #[test]
    fn a_good_token_reads_both_repos_and_passes() {
        let (code, out, calls) = run("ptc-ok", Some("good"), "ok:2027-06-01 00:00:00 UTC");
        assert_eq!(code, 0, "{out}");
        for repo in ["homebrew-tasqx", "scoop-tasqx"] {
            assert!(
                calls.contains(&format!("api --include repos/dimitritholen/{repo}")),
                "{repo} not read: {calls}"
            );
        }
        assert!(!out.contains("::warning::"), "{out}");
        assert!(out.contains("token expires 2027-06-01"), "{out}");
    }

    #[test]
    fn a_token_near_its_expiry_warns_but_passes() {
        let (code, out, _) = run("ptc-soon", Some("good"), "ok:2026-12-01 00:00:00 UTC");
        assert_eq!(code, 0, "{out}");
        assert!(
            out.contains("::warning::") && out.contains("in 10 days"),
            "{out}"
        );
    }

    #[test]
    fn a_token_without_an_expiry_passes() {
        let (code, out, _) = run("ptc-none", Some("good"), "ok:");
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("token reports no expiry"), "{out}");
    }
}
