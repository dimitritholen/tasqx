//! An agent that npm installed as a `.cmd` shim, which only runs through
//! `cmd.exe`: `work` holds it to the rules setup holds it to (D326).

use crate::common;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A scratch store with one task, and the directory `work` is started in.
struct Scratch {
    dir: PathBuf,
    db: PathBuf,
    here: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let (dir, db) = common::scratch_store(&format!("work-shim-{tag}"));
        let here = dir.join("project");
        std::fs::create_dir_all(&here).unwrap();
        let s = Scratch { dir, db, here };
        let added = s.tasqx("").args(["add", "Fix it"]).output().unwrap();
        assert!(added.status.success(), "{added:?}");
        s
    }

    /// The binary on this store, `--no-daemon`, started in the project with
    /// `path` as its `PATH`.
    fn tasqx(&self, path: &str) -> Command {
        let mut c = common::bin(&self.dir, &self.db);
        c.current_dir(&self.here)
            .env("PATH", path)
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .env_remove("TASQX_NOW")
            // Said by `work`, not inherited: some agent hosts export it.
            .env_remove("NoDefaultCurrentDirectoryInExePath")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME");
        c
    }

    fn work(&self, path: &str) -> Output {
        self.tasqx(path).args(["work", "1"]).output().unwrap()
    }

    fn claimed(&self) -> bool {
        let out = self
            .tasqx("")
            .args(["--json", "show", "1"])
            .output()
            .unwrap();
        let task: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        !task["claimed_by"].is_null() || task["status"] != "pending"
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A shim that writes `mark` when it runs.
fn shim(at: &Path, name: &str, mark: &Path) {
    std::fs::create_dir_all(at).unwrap();
    let body = format!("@echo ran> \"{}\"\r\n", mark.display());
    std::fs::write(at.join(name), body).unwrap();
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// An empty `PATH` entry names nothing (D316, D326): a project's own
/// `claude.cmd` is not on `PATH` because of a stray separator.
#[test]
fn an_empty_path_entry_offers_no_shim_from_the_current_directory() {
    let s = Scratch::new("emptyentry");
    shim(&s.here, "claude.cmd", &s.dir.join("ran.txt"));
    let other = s.dir.join("nopath");
    let other = other.display();
    for path in [
        format!("{other};"),
        format!(";{other}"),
        format!("{other};;{other}"),
    ] {
        let out = s.work(&path);
        assert!(!out.status.success(), "{path}: {out:?}");
        assert!(stderr(&out).contains("neither"), "{path}: {out:?}");
        assert!(
            !s.dir.join("ran.txt").exists(),
            "{path}: the project's shim ran"
        );
        assert!(!s.claimed(), "{path}: the task was claimed");
    }
}

/// `cmd.exe` expands `%NAME%` in the batch file's own path, so what it runs
/// could be another file than the one `work` found: refused before the task
/// is claimed or anything runs.
#[test]
fn a_shim_whose_path_cmd_would_expand_is_refused() {
    let s = Scratch::new("percent");
    for (at, ran) in [("npm %TASQX_T% x", "found"), ("npm other x", "other")] {
        shim(&s.dir.join(at), "claude.cmd", &s.dir.join(ran));
    }
    let path = s.dir.join("npm %TASQX_T% x");
    let out = s
        .tasqx(path.to_str().unwrap())
        .env("TASQX_T", "other")
        .args(["work", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    let err = stderr(&out);
    assert!(
        err.contains("percent signs") && err.contains("%TASQX_T%"),
        "{err}"
    );
    assert!(
        !s.dir.join("found").exists() && !s.dir.join("other").exists(),
        "{err}"
    );
    assert!(!s.claimed(), "the task was claimed");
}

/// What is refused does not depend on how the directory is named on `PATH`:
/// a relative entry that leads to a folder `cmd.exe` may expand is refused
/// as the same folder is when named in full.
#[test]
fn a_shim_reached_through_a_relative_path_entry_is_checked_where_it_is() {
    let s = Scratch::new("relative");
    let at = s.dir.join("npm %TASQX_T% x");
    shim(&at, "claude.cmd", &s.dir.join("found"));
    shim(
        &s.dir.join("npm other x"),
        "claude.cmd",
        &s.dir.join("other"),
    );
    let out = s
        .tasqx(".")
        .current_dir(&at)
        .env("TASQX_T", "other")
        .args(["work", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(stderr(&out).contains("percent signs"), "{out:?}");
    assert!(!s.dir.join("found").exists() && !s.dir.join("other").exists());
    assert!(!s.claimed(), "the task was claimed");
}

/// `work` decides how the agent is found, not what the agent finds: it gets
/// the `PATH` `work` was given, empty entry included, and no
/// `NoDefaultCurrentDirectoryInExePath` of tasqx's (D343).
#[test]
fn the_agent_gets_the_environment_work_was_given() {
    let s = Scratch::new("env");
    let npm = s.dir.join("npm");
    std::fs::create_dir_all(&npm).unwrap();
    let path = s.dir.join("path.txt");
    let nodefault = s.dir.join("nodefault.txt");
    let body = format!(
        "@echo %PATH%> \"{}\"\r\n@if defined NoDefaultCurrentDirectoryInExePath echo set> \"{}\"\r\n",
        path.display(),
        nodefault.display()
    );
    std::fs::write(npm.join("claude.cmd"), body).unwrap();
    let given = format!("{};", npm.display());
    let out = s.work(&given);
    assert!(out.status.success(), "{out:?}");
    let seen = std::fs::read_to_string(&path).unwrap();
    assert_eq!(seen.trim_end(), given, "{out:?}");
    assert!(!nodefault.exists(), "{out:?}");
}
