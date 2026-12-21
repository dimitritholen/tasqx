//! Where `config.toml` is.

use std::path::PathBuf;

/// The directory holding `config.toml`: `$TASQX_CONFIG_DIR` when set and
/// non-empty, else the platform config dir. An empty variable means "no config
/// dir at all", which is how tests isolate themselves.
pub fn config_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("TASQX_CONFIG_DIR") {
        if d.is_empty() {
            return None;
        }
        return Some(PathBuf::from(d));
    }
    Some(
        directories::ProjectDirs::from("dev", "tasqx", "tasqx")?
            .config_dir()
            .to_path_buf(),
    )
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.toml"))
}

/// The directory a read or write works under: the one named, or the user's
/// real config dir for `None`. Tests name one so they can exercise a real file
/// without mutating process-global `$TASQX_CONFIG_DIR`, which cargo's parallel
/// test threads make racy.
pub(super) fn dir_or_default(dir: Option<&std::path::Path>) -> Option<PathBuf> {
    dir.map(std::path::Path::to_path_buf).or_else(config_dir)
}
