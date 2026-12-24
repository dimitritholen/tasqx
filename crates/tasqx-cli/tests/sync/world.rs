//! The world `tasqx sync`'s tests run in: a `bin` directory holding the real
//! `tasqx-remote-dir`, a shared remote folder, and the machines, each its own
//! directory with its store and its `config.toml`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::common::{self, scratch};

pub(crate) const CONNECTOR: &str = "tasqx-remote-dir";

/// Every machine of a world shares this sync passphrase unless a test gives
/// one another (D202).
pub(crate) const PASSPHRASE: &str = "correct horse battery staple";

/// The connector binary cargo built beside `tasqx`.
pub(crate) fn connector_binary() -> PathBuf {
    let tasqx = Path::new(common::tasqx_exe());
    let name = format!("{CONNECTOR}{}", std::env::consts::EXE_SUFFIX);
    // An integration test's CARGO_BIN_EXE_* points into target/<profile>/.
    let found = tasqx.with_file_name(&name);
    assert!(
        found.is_file(),
        "{} is missing: run the suite with `cargo test --workspace` (or \
         `cargo build -p {CONNECTOR}` first), so the connector is built beside tasqx",
        found.display()
    );
    found
}

/// Put the built binary `from` at `to`. A link, not a copy: a copy is a write
/// fd that a sibling test's forked child can inherit, and running the copy
/// meanwhile fails with ETXTBSY.
pub(crate) fn link_exe(from: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(from, to).expect("link the connector");
    #[cfg(not(unix))]
    std::fs::copy(from, to).expect("copy the connector");
}

/// A version from before each store had settings of its own (D374).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Older {
    /// It does not keep where a store syncs (D366).
    V0_18,
    V0_19,
}

/// Make what `store` keeps to sync through `connector` what `older` would have
/// left: settings in the folder that the stores beside it share, over those of
/// whichever store was set up before.
pub(crate) fn as_set_up_by(older: Older, store: &Path, connector: &str) {
    let beside = |ending: &str| {
        let name = store.file_name().unwrap().to_string_lossy();
        store.with_file_name(format!("{name}{ending}"))
    };
    let own = beside(".sync.remotes");
    let shared = store.with_file_name("remotes");
    std::fs::create_dir_all(&shared).unwrap();
    let _ = std::fs::remove_dir_all(shared.join(connector));
    std::fs::rename(own.join(connector), shared.join(connector)).unwrap();
    let config = shared.join(connector).join("config.json");
    // Written anew, as a setup does: before the state.
    std::fs::write(&config, std::fs::read(&config).unwrap()).unwrap();
    let id = format!("{connector}.setup");
    if older == Older::V0_19 {
        std::fs::copy(own.join(&id), shared.join(&id)).unwrap();
    }
    std::fs::remove_dir_all(own).unwrap();

    let path = beside(".sync.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let fields = state.as_object_mut().unwrap();
    let name = fields.remove("own_connector").expect("a new setup");
    fields.insert("connector".into(), name);
    fields.remove("setup").expect("the id of the setup");
    if older == Older::V0_18 {
        fields.remove("event");
        fields.remove("settings");
    }
    std::fs::write(path, state.to_string()).unwrap();
}

/// One test's world: a `bin` dir holding the connector, a remote folder, and
/// the machines.
pub(crate) struct World {
    pub(crate) root: PathBuf,
    pub(crate) path_var: std::ffi::OsString,
}

impl World {
    pub(crate) fn new(tag: &str) -> World {
        let root = scratch(tag);
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).expect("create bin dir");
        let exe = format!("{CONNECTOR}{}", std::env::consts::EXE_SUFFIX);
        link_exe(&connector_binary(), &bin.join(exe));
        std::fs::create_dir_all(root.join("remote")).expect("create the remote folder");
        let mut dirs = vec![bin];
        dirs.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let path_var = std::env::join_paths(dirs).expect("join PATH");
        World { root, path_var }
    }

    /// Another workspace connector binary, installed under its own name.
    pub(crate) fn install_binary(&self, crate_name: &str) {
        let exe = format!("{crate_name}{}", std::env::consts::EXE_SUFFIX);
        let built = Path::new(common::tasqx_exe()).with_file_name(&exe);
        assert!(
            built.is_file(),
            "{} is missing: build the workspace",
            built.display()
        );
        link_exe(&built, &self.root.join("bin").join(exe));
    }

    /// The same connector again under another name, as a second connector.
    pub(crate) fn install_as(&self, name: &str) {
        let exe = format!("tasqx-remote-{name}{}", std::env::consts::EXE_SUFFIX);
        link_exe(&connector_binary(), &self.root.join("bin").join(exe));
    }

    pub(crate) fn remote(&self) -> PathBuf {
        self.root.join("remote")
    }

    pub(crate) fn machine(&self, name: &str) -> Machine<'_> {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).expect("create machine dir");
        let config_dir = dir.join("cfg");
        Machine {
            world: self,
            dir,
            config_dir,
            passphrase: PASSPHRASE,
        }
    }
}

/// When a repeating task is due. Not `due:today`: its next occurrence depends on
/// the day it is finished, so two machines that do that around midnight have two
/// different ones.
pub(crate) const DUE: &str = "due:2099-01-01";

pub(crate) struct Machine<'w> {
    pub(crate) world: &'w World,
    pub(crate) dir: PathBuf,
    pub(crate) config_dir: PathBuf,
    pub(crate) passphrase: &'static str,
}

impl Machine<'_> {
    pub(crate) fn cmd(&self, args: &[&str]) -> Command {
        let mut c = common::bin(&self.config_dir, &self.dir.join("tasks.db"));
        c.env("PATH", &self.world.path_var)
            .env_remove("TASQX_SOCK")
            .env_remove("TASQX_NOW")
            .env("TASQX_SYNC_PASSPHRASE", self.passphrase)
            .env("NO_COLOR", "1")
            .args(args);
        c
    }

    pub(crate) fn run(&self, args: &[&str]) -> (i32, String, String) {
        let out: Output = self.cmd(args).output().expect("run tasqx");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// Run and insist on exit 0, returning stdout.
    pub(crate) fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.run(args);
        assert_eq!(code, 0, "tasqx {args:?} failed:\n{out}\n{err}");
        out
    }

    pub(crate) fn json(&self, args: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        serde_json::from_str(&self.ok(&all)).expect("--json prints JSON")
    }

    pub(crate) fn set_up(&self) {
        let path = format!("path={}", self.world.remote().display());
        self.ok(&["sync", "setup", "dir", "--set", &path]);
    }

    pub(crate) fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// A config.toml with a setting in it, so "untouched" is a real claim.
    pub(crate) fn seed_config(&self) -> String {
        let text = "[theme]\nname = \"mono\"\n".to_string();
        std::fs::create_dir_all(&self.config_dir).unwrap();
        std::fs::write(self.config_file(), &text).unwrap();
        text
    }

    /// `sync --status` at the moment it speaks of, so that this is `today` on
    /// both sides of midnight.
    pub(crate) fn status_then(&self) -> String {
        let state = std::fs::read(self.state_file()).expect("a state file");
        let state: Value = serde_json::from_slice(&state).expect("JSON");
        let at = state["renumbered_at"].as_str();
        let at = at.or(state["synced_at"].as_str()).expect("a sync");
        let mut status = self.cmd(&["sync", "--status"]);
        let out = status.env("TASQX_NOW", at).output().expect("run tasqx");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("text")
    }

    /// The same without its last line, which is about automatic sync.
    pub(crate) fn status_lines(&self) -> Vec<String> {
        let text = self.status_then();
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let last = lines.pop().expect("a status");
        assert!(last.starts_with("automatic   off"), "{text}");
        lines
    }

    /// The folder where `connector` keeps the settings of this store.
    pub(crate) fn settings_of(&self, connector: &str) -> PathBuf {
        self.dir.join("tasks.db.sync.remotes").join(connector)
    }

    pub(crate) fn state_file(&self) -> PathBuf {
        self.dir.join("tasks.db.sync.json")
    }

    pub(crate) fn key_file(&self) -> PathBuf {
        self.dir.join("tasks.db.sync.key")
    }

    pub(crate) fn export(&self) -> Value {
        self.json(&["export"])
    }
}
