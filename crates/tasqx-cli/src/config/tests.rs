mod read;
mod value_sets;
mod write;

use crate::config::registry::{find, SETTINGS};
use crate::config::resolve::{resolve, Source};

/// A summary is help a user reads, in `config edit`, `config list` and the
/// docs: a decision or task number tells them nothing (D323).
#[test]
fn no_setting_help_names_a_decision_or_a_task() {
    for s in SETTINGS {
        let numbered = s
            .summary
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .any(|w| {
                w.strip_prefix(['D', '#'])
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            });
        assert!(!numbered, "{}: {}", s.key, s.summary);
    }
}

/// D9's chain is flag > env > config.toml > default. Before this registry it
/// existed in exactly one place (`theme::resolve_name`) and every other
/// setting re-invented a shorter version at its own call site, so "why did
/// my flag not win" had a different answer per setting.
#[test]
fn resolve_follows_the_d9_chain_and_names_its_source() {
    let s = find("theme.name").expect("theme.name is a known setting");
    assert_eq!(
        resolve(s, Some("mono"), Some("gruvbox")),
        ("mono".into(), Source::Flag)
    );
    assert_eq!(
        resolve(s, None, Some("gruvbox")),
        ("gruvbox".into(), Source::File)
    );
    assert_eq!(resolve(s, None, None), ("slate".into(), Source::Default));
}

/// A whitespace-only value at any layer means "unset", not "the empty
/// string". `theme::resolve_name` already did this; the generic resolver
/// must keep it, or `TASQX_THEME=" "` starts selecting a theme named " ".
#[test]
fn a_blank_value_at_any_layer_is_treated_as_absent() {
    let s = find("theme.name").unwrap();
    assert_eq!(
        resolve(s, Some("   "), Some("gruvbox")),
        ("gruvbox".into(), Source::File)
    );
    assert_eq!(
        resolve(s, None, Some("")),
        ("slate".into(), Source::Default)
    );
}

/// An unknown key must be rejected rather than silently ignored. Today an
/// unknown key in config.toml is read by nothing and reported by nothing,
/// so a typo'd `[theme] nmae` looks like it worked.
#[test]
fn unknown_keys_are_not_settings() {
    assert!(find("theme.nmae").is_none());
    assert!(find("").is_none());
}

/// Every registry entry must be reachable by its own key, and keys must be
/// unique — a duplicate would shadow the earlier entry silently.
#[test]
fn every_setting_is_findable_and_keys_are_unique() {
    let mut keys: Vec<&str> = SETTINGS.iter().map(|s| s.key).collect();
    let before = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), before, "duplicate key in SETTINGS");
    for s in SETTINGS {
        assert!(find(s.key).is_some(), "{} is not findable", s.key);
    }
}

/// A private directory per test. These tests used to set `$TASQX_CONFIG_DIR`,
/// which is process-global and therefore racy under cargo's parallel test
/// threads: one test's writer could observe another's directory. Passing the
/// directory in removes the shared mutable state entirely.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tasqx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Defaults are user-visible behaviour, and the registry makes flipping one
/// a single-token edit. An opt-in boolean left unpinned can flip from
/// "false" to "true" with every test green while turning the behaviour on
/// for every install. Pinned by literal here rather than
/// by reading `Setting::default`, because a test that derives both sides
/// from the same constant moves with it and guards nothing.
#[test]
fn the_shipped_defaults_are_pinned_by_literal() {
    assert_eq!(find("theme.name").unwrap().default, "slate");
    assert_eq!(
        find("tokens.enabled").unwrap().default,
        "false",
        "transcript parsing is opt-in"
    );
    assert_eq!(find("default_project").unwrap().default, "");
    assert_eq!(
        find("daemon.idle_timeout").unwrap().default,
        "0",
        "a daemon started by hand must not walk out on its operator (D5)"
    );
}
