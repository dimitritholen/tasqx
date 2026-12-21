//! Which address the app looks for the daemon on.

/// Resolve the socket address from an explicit `$TASQX_SOCK` value: a
/// non-empty one wins, anything else falls through to the platform default.
/// Split out from the env read so the rule is testable.
pub(crate) fn socket_from_env(env: Option<&str>) -> String {
    match env {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => platform_default_socket(),
    }
}

/// The stable default address, mirroring `default_socket` in
/// crates/tasqx-cli/src/backend.rs — the two must not drift, or the desktop
/// looks for a daemon where the CLI never starts one.
fn platform_default_socket() -> String {
    #[cfg(windows)]
    {
        "tasqx-default".to_string()
    }
    #[cfg(unix)]
    {
        if let Some(dirs) = directories::ProjectDirs::from("dev", "tasqx", "tasqx") {
            if let Some(rt) = dirs.runtime_dir() {
                return rt.join("tasqx.sock").to_string_lossy().into_owned();
            }
            return dirs
                .data_dir()
                .join("tasqx.sock")
                .to_string_lossy()
                .into_owned();
        }
        "/tmp/tasqx.sock".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_socket_wins_only_when_non_empty() {
        assert_eq!(
            socket_from_env(Some("/tmp/custom.sock")),
            "/tmp/custom.sock"
        );
        let default = platform_default_socket();
        assert_eq!(socket_from_env(Some("")), default);
        assert_eq!(socket_from_env(None), default);
        assert!(!default.is_empty());
    }
}
