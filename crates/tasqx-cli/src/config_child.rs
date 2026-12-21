//! Re-runs a unit test in a process of its own, so that it can use the user's
//! `config.toml` without touching the real one (#94).

use crate::config;

/// The variable that tells a re-run test it is the child, naming the scratch
/// root its parent made (#94).
#[cfg(test)]
pub(crate) const CONFIG_CHILD: &str = "TASQX_CONFIG_CHILD";

/// The file a child of [`in_config_child`] creates once its test has passed.
#[cfg(test)]
const CONFIG_CHILD_PASSED: &str = ".child-passed";

/// The name every scratch root of [`in_config_child`] starts with.
#[cfg(test)]
pub(crate) const CONFIG_CHILD_ROOT: &str = "tasqx-config-child-";

/// Re-run the unit test `name`, declared in `module` (pass `module_path!()`),
/// as a child of this test binary with a `config.toml` directory of its own
/// and no setting's environment variable (#94).
///
/// The user's `config.toml` is one parse shared by the whole process (D274),
/// and libtest runs every test in one process, so a test of the readers that
/// default to that file must have a process of its own.
///
/// In the parent this makes a fresh scratch root under the temp directory,
/// runs the child with `$TASQX_CONFIG_DIR` naming an unused `config`
/// directory inside it, asserts the child passed and reached
/// [`config_child_passed`], removes the root, and returns `None`. In the child
/// it returns that directory, which it has just created itself.
///
/// A child never takes a directory it did not create: a marker that names no
/// scratch root, or a `$TASQX_CONFIG_DIR` that is not that root's unused
/// `config`, panics before anything is read or written. A marker inherited
/// from a shell or a CI job therefore fails the test and touches nothing.
#[cfg(test)]
pub(crate) fn in_config_child(module: &str, name: &str) -> Option<std::path::PathBuf> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if let Some(marker) = std::env::var_os(CONFIG_CHILD) {
        return Some(config_child_dir(std::path::Path::new(&marker)));
    }
    static N: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "{CONFIG_CHILD_ROOT}{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir(&root).expect("make the child's scratch root");
    // libtest names a test by its path without the crate root.
    let module = module.split_once("::").map_or(module, |(_, rest)| rest);
    let filter = format!("{module}::{name}");
    let mut child =
        std::process::Command::new(std::env::current_exe().expect("locate this test binary"));
    child
        .args([filter.as_str(), "--exact", "--nocapture"])
        .env(CONFIG_CHILD, &root)
        .env("TASQX_CONFIG_DIR", root.join("config"));
    for var in config::SETTINGS.iter().filter_map(|s| s.env) {
        child.env_remove(var);
    }
    let out = child.output().expect("re-run this test as a child process");
    let passed = root.join("config").join(CONFIG_CHILD_PASSED).is_file();
    let _ = std::fs::remove_dir_all(&root);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "the child failed; stdout {stdout}\nstderr {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("1 passed") && passed,
        "the child never reached the end of {filter:?}, so this proves nothing:\n{stdout}"
    );
    None
}

/// The child's side of [`in_config_child`]: `marker` must be a scratch root
/// directly under the temp directory, and the config directory production
/// resolves ([`config::config_dir`]) its `config`, which must not exist yet.
/// Creates it and returns it.
#[cfg(test)]
fn config_child_dir(marker: &std::path::Path) -> std::path::PathBuf {
    let refuse = |why: &str| -> ! {
        panic!(
            "refusing to run: {CONFIG_CHILD} is set to {} but {why}; a config test \
             only ever runs in the scratch directory its own parent made",
            marker.display()
        )
    };
    let named_root = marker.parent() == Some(std::env::temp_dir().as_path())
        && marker
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(CONFIG_CHILD_ROOT));
    if !named_root || !marker.is_dir() {
        refuse("it names no scratch root");
    }
    let dir = marker.join("config");
    // What production reads, not the variable's bytes: a `TASQX_CONFIG_DIR`
    // production cannot read (not Unicode, or empty) resolves elsewhere and is
    // refused here.
    if config::config_dir().as_deref() != Some(dir.as_path()) {
        refuse("the config directory it resolves is not that root's config");
    }
    if std::fs::create_dir(&dir).is_err() {
        refuse("its config directory already exists");
    }
    dir
}

/// The last line of a test that [`in_config_child`] runs: the parent fails
/// unless the child got here. The file is new, inside the directory the child
/// itself created, so it can never overwrite one that was already there.
#[cfg(test)]
pub(crate) fn config_child_passed(dir: &std::path::Path) {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(CONFIG_CHILD_PASSED))
        .expect("tell the parent the child passed");
}
