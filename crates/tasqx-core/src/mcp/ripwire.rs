//! Whether the `ripwire` binary is installed, for `tasqx setup`.

/// Whether `ripwire` — the code-mapping binary tasqx never calls, downloads
/// or spawns itself (D178) — is on this process's `PATH`. A directory scan
/// and nothing else: no spawn, no network, so `tasqx setup` can answer the
/// question without running anything.
pub fn ripwire_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let name = if cfg!(windows) {
        "ripwire.exe"
    } else {
        "ripwire"
    };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}
