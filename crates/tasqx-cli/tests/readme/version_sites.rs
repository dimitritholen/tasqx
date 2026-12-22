//! Every file that states the version of this build states the same one.
//!
//! `scripts/bump-version.sh --apply` writes these files. One it misses ships
//! with the version of the release before: on a CRLF checkout it once left the
//! desktop's Cargo.lock behind while it reported every site written, and the
//! reply in the connector guide was changed by hand.

use super::support::root;
use std::fs;

const DESKTOP: &str = "apps/tasqx-desktop";

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path))
        .unwrap_or_else(|e| panic!("{path} is readable: {e}"))
        .replace("\r\n", "\n")
}

/// The quoted value after each `marker` in `text`.
fn values_after<'a>(text: &'a str, marker: &str) -> Vec<&'a str> {
    text.split(marker)
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

#[test]
fn every_version_site_names_the_workspace_version() {
    let lock = format!("{DESKTOP}/package-lock.json");
    let sites = [
        (format!("{DESKTOP}/package.json"), "\n  \"version\": \""),
        (lock.clone(), "\n  \"version\": \""),
        (
            lock,
            "\n    \"\": {\n      \"name\": \"tasqx-desktop\",\n      \"version\": \"",
        ),
        (
            format!("{DESKTOP}/src-tauri/tauri.conf.json"),
            "\n  \"version\": \"",
        ),
        (format!("{DESKTOP}/src-tauri/Cargo.toml"), "\nversion = \""),
        (
            format!("{DESKTOP}/src-tauri/Cargo.lock"),
            "\nname = \"tasqx-desktop\"\nversion = \"",
        ),
        (
            "docs/guides/writing-a-connector.md".to_string(),
            "\n  \"version\": \"",
        ),
    ];
    let expected = env!("CARGO_PKG_VERSION");
    let wrong: Vec<String> = sites
        .iter()
        .filter_map(|(path, marker)| {
            let found = values_after(&read(path), marker).join(", ");
            (found != expected).then(|| format!("{path}: {marker:?} gives `{found}`"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "the workspace says {expected}, and scripts/bump-version.sh --apply writes it to \
         every site, once each:\n{}",
        wrong.join("\n")
    );
}
