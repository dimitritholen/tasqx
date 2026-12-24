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
/// could be another file than the one `work` found, and since Rust 1.101 the
/// standard library starts none with a percent sign or a caret in its path
/// (D326). Refused before the task is claimed or anything runs, however the
/// folder is named on `PATH`: a relative entry gets the same answer.
#[test]
fn a_shim_whose_path_cmd_may_misread_is_refused() {
    for folder in ["npm 100% x", "npm a^b x", "npm %TASQX_T% x"] {
        let s = Scratch::new("misread");
        let at = s.dir.join(folder);
        shim(&at, "claude.cmd", &s.dir.join("found"));
        // Where `%TASQX_T%` leads: a file `work` never looked at.
        let other = s.dir.join("npm other x");
        shim(&other, "claude.cmd", &s.dir.join("other"));
        for path in [at.to_str().unwrap(), "."] {
            let mut c = s.tasqx(path);
            c.current_dir(&at).env("TASQX_T", "other");
            let out = c.args(["work", "1"]).output().unwrap();
            assert!(!out.status.success(), "{out:?}");
            let err = stderr(&out);
            assert!(
                err.contains(folder) && err.contains("install claude in another folder"),
                "{err}"
            );
            assert!(!s.dir.join("found").exists(), "{folder}: the shim ran");
            assert!(!s.dir.join("other").exists(), "{folder}: another ran");
            assert!(!s.claimed(), "{folder}: the task was claimed");
        }
    }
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
