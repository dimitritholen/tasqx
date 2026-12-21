//! Every environment variable the program reads is documented, or named here
//! with the reason it is not.

use std::collections::BTreeSet;
use std::path::Path;

use crate::docs::tests::doc;

/// `TASQX_*` variables that are no setting.
const NO_SETTING: &[&str] = &[
    // They choose a whole store or transport.
    "TASQX_DB",
    "TASQX_SOCK",
    "TASQX_CONFIG_DIR",
    "TASQX_FORCE_COLOR",
    // Baked in by `build.rs` through `env!`: nobody can set it.
    "TASQX_BUILD_ID",
    // Written by the line a shell sources, and read before a config file could
    // be. The second turns off opening the store on a keystroke, which reading
    // `config.toml` to find it out would do.
    "TASQX_COMPLETE",
    "TASQX_NO_COMPLETE_LOOKUP",
    // For tests: a budget that would race the machine, and two markers that
    // tell a child process which side of the fork it is on.
    "TASQX_COMPLETE_BUDGET_MS",
    "TASQX_PANIC_PROBE_CHILD",
    "TASQX_CONFIG_CHILD",
    // The clock of a captured screen. In a config file it would make `list`
    // insist it is still September while tasks go overdue.
    "TASQX_NOW",
];

/// Other variables that are read and are no switch for the reader: what the
/// terminal says it is, where the reader's own files are, and the protocol of
/// the shell's completion script.
const NO_SWITCH: &[&str] = &[
    "TERM",
    "COLORTERM",
    "WT_SESSION",
    "SHELL",
    "XDG_CONFIG_HOME",
    "_CLAP_COMPLETE_INDEX",
];

/// They read variables no page lists yet. The rest of `src/` is walked.
const NOT_SCANNED: &[&str] = &[
    "command",
    "config_cmd",
    "docs",
    "selftest",
    "setup",
    "sync",
    "work",
];

/// The text of every `.rs` file under `dir`, but tests and [`NOT_SCANNED`].
fn scan_sources(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read the source folder") {
        let path = entry.expect("read a folder entry").path();
        let stem = path.file_stem().unwrap_or_default();
        let skipped = stem == "tests" || NOT_SCANNED.iter().any(|s| stem == *s);
        if path.is_dir() && !skipped {
            out.extend(scan_sources(&path));
        } else if !skipped && path.extension().is_some_and(|e| e == "rs") {
            out.push(std::fs::read_to_string(&path).expect("read a source file"));
        }
    }
    out
}

/// A mention in a comment counts too: it is a variable, or explains one.
#[test]
fn every_tasqx_variable_is_a_setting_or_a_named_exception() {
    let name = |rest: &str| {
        let end = rest.find(|c: char| !(c.is_ascii_uppercase() || c == '_'));
        rest[..end.unwrap_or(rest.len())].to_string()
    };
    let sources = scan_sources(Path::new("src"));
    let found: BTreeSet<String> = sources
        .iter()
        .flat_map(|src| src.split("TASQX_").skip(1))
        .map(name)
        .filter(|name| !name.is_empty())
        .map(|name| format!("TASQX_{name}"))
        .collect();
    let settings: Vec<&str> = crate::config::SETTINGS
        .iter()
        .filter_map(|s| s.env)
        .collect();
    let known = |v: &String| settings.contains(&v.as_str()) || NO_SETTING.contains(&v.as_str());
    let orphans: Vec<&String> = found.iter().filter(|v| !known(v)).collect();
    assert!(orphans.is_empty(), "{orphans:?}");
    assert!(found.len() > 5, "only {found:?}");
}

/// `NO_COLOR` changes what the program does as much as any `TASQX_*` does, and
/// the guide left it out until a reader noticed.
#[test]
fn every_other_variable_the_program_reads_is_in_the_guide() {
    let sources = scan_sources(Path::new("src"));
    let read: BTreeSet<&str> = sources
        .iter()
        .flat_map(|src| ["env::var(\"", "env::var_os(\""].map(|call| src.split(call).skip(1)))
        .flatten()
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert!(
        read.contains("NO_COLOR") && read.contains("CLICOLOR_FORCE"),
        "{read:?}"
    );
    let missing: Vec<&&str> = read
        .iter()
        .filter(|v| !v.starts_with("TASQX_") && !NO_SWITCH.contains(v))
        .filter(|v| !doc().contains(&format!("<code>{v}</code>")))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}
