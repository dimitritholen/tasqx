//! Source guards over `tasqx-core`'s production code, read as text with the
//! literal- and comment-aware reader in `tests/support/rust_source.rs`.
//!
//! - No production code calls `eprintln!`: diagnostics go through
//!   `tasqx_core::log`, so a host can collect them (task #56).
//! - The daemon (`src/daemon.rs` and every file under `src/daemon/`) and its
//!   OTLP receiver (`src/otlp.rs` and `src/otlp/`, likewise) spawn no bare
//!   `thread::spawn`: each of their threads goes through `log::spawn`, which
//!   carries the daemon's sink into the thread for `log::line` (task #88).

use tasqx_scratch as _;

use std::path::Path;

#[path = "support/rust_source.rs"]
mod rust_source;
use rust_source::{production_matches, production_text, rust_files};

fn src() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn offenders(files: &[std::path::PathBuf], needle: &str) -> Vec<String> {
    let src = src();
    let mut out = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
        for (n, line) in production_matches(&text, needle) {
            let name = file.strip_prefix(&src).unwrap_or(file);
            out.push(format!("{}:{n}: {line}", name.display()));
        }
    }
    out
}

#[test]
fn no_production_code_in_tasqx_core_calls_eprintln() {
    let files: Vec<_> = rust_files(&src())
        .into_iter()
        .filter(|p| !is_test_source(p))
        .collect();
    assert!(files.len() > 15, "only {} sources found", files.len());
    let found = offenders(&files, "eprintln!");
    assert!(
        found.is_empty(),
        "production code in tasqx-core must log through crate::log instead of eprintln!:\n{}",
        found.join("\n")
    );
}

/// D332: the engine answers the API and knows no transport, so nothing in it
/// names the MCP server, comments included. `mcp.rs` calls the engine.
#[test]
fn the_engine_never_names_the_mcp_module() {
    let src = src();
    let files: Vec<_> = rust_files(&src)
        .into_iter()
        .filter(|p| p.starts_with(src.join("engine")) || *p == src.join("engine.rs"))
        .collect();
    assert!(files.len() > 15, "only {} sources found", files.len());
    let mut found = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read an engine source");
        for (n, line) in text.lines().enumerate() {
            if ["crate::mcp", "super::mcp", "McpServer"]
                .iter()
                .any(|needle| line.contains(needle))
            {
                found.push(format!("{}:{}: {line}", file.display(), n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "the engine reached up into the MCP server:\n{}",
        found.join("\n")
    );
}

/// A `tests.rs`, a `<topic>_tests.rs`, or a file in a folder `tests`: loaded
/// only under `cfg(test)`, which the file itself does not say.
fn is_test_source(path: &Path) -> bool {
    path.ancestors().any(|p| {
        p.file_name().is_some_and(|n| {
            n == "tests" || n == "tests.rs" || n.to_string_lossy().ends_with("_tests.rs")
        })
    })
}

#[test]
fn every_daemon_and_otlp_thread_carries_the_daemon_sink() {
    let mut files = Vec::new();
    for module in ["daemon", "otlp"] {
        let found = rust_files(&src().join(module));
        let production = found.into_iter().filter(|p| !is_test_source(p));
        let before = files.len();
        files.extend(production);
        assert!(files.len() > before, "no sources found under src/{module}");
        files.push(src().join(format!("{module}.rs")));
    }
    let found = spawn_offenders(&files);
    assert!(
        found.is_empty(),
        "a daemon thread spawned bare has no sink in scope for log::line; \
         use crate::log::spawn:\n{}",
        found.join("\n")
    );
}

/// Codex review of #367: the scan stopped at the first `#[cfg(test)]`, even
/// when it gated one constant, so `embed.rs`'s early test constants hid every
/// production fn below them. Only the gated item is skipped, and a brace in a
/// comment or literal inside it does not move where it ends.
#[test]
fn the_scan_skips_only_the_item_cfg_test_gates() {
    let text = r#"
const LIVE: u8 = 1;
#[cfg(test)]
const FIXTURE: &str = "eprintln!(not real)";
#[cfg(test)]
#[allow(dead_code)]
fn helper() {
    if true {
        eprintln!("test-only helper");
    }
}
fn production() {
    eprintln!("after the gated items");
}
#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        eprintln!("in the test module");
    }
}
fn after_tests() { eprintln!("past the test module"); }
#[cfg(test)]
fn commented() {
    /* a stray { in a block comment */
    let _ = '{';
    let _ = "}{";
}
fn after_comment() { eprintln!("past the commented fn"); }
// eprintln!("in a comment");
#[cfg(feature = "test-support")]
fn support() { eprintln!("test-support only"); }
fn last() { eprintln!("past the test-support fn"); }
"#;
    let lines: Vec<usize> = production_matches(text, "eprintln!")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(lines, [13, 22, 29, 33]);
}

/// Codex review of task #88: the spawn guard matched only `thread::spawn(`,
/// so a turbofish call or an imported `spawn` slipped past it.
#[test]
fn the_spawn_guard_sees_turbofish_and_imported_spawns() {
    let text = r#"
use std::thread;
fn a() { thread::spawn(|| ()); }
fn b() { thread::spawn::<_, ()>(|| ()); }
use std::thread::spawn;
use std::thread::{
    self,
    spawn as go,
};
fn c() { crate::log::spawn(|| ()); }
"#;
    let lines: Vec<usize> = bare_spawns(text).into_iter().map(|(n, _)| n).collect();
    assert_eq!(lines, [3, 4, 5, 6]);
}

/// The production lines of `text` that spawn a thread bare: any path to
/// `thread::spawn`, turbofish or not, and any `use` of `std::thread` that
/// imports `spawn`, which a later bare `spawn(` call would go through.
fn bare_spawns(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let code = production_text(text);
    let mut found: Vec<usize> = production_matches(text, "thread::spawn")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let mut rest = code.as_str();
    let mut offset = 0;
    while let Some(at) = rest.find("use ") {
        let start = offset + at;
        let end = code[start..].find(';').map_or(code.len(), |e| start + e);
        let statement = &code[start..end];
        let words: Vec<&str> = statement
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .collect();
        let word_before_ok = start == 0
            || !code[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if word_before_ok && statement.contains("thread") && words.contains(&"spawn") {
            found.push(code[..start].matches('\n').count() + 1);
        }
        offset = start + 4;
        rest = &code[offset..];
    }
    found.sort_unstable();
    found.dedup();
    found
        .into_iter()
        .map(|n| (n, lines[n - 1].trim().to_string()))
        .collect()
}

fn spawn_offenders(files: &[std::path::PathBuf]) -> Vec<String> {
    let src = src();
    let mut out = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
        for (n, line) in bare_spawns(&text) {
            let name = file.strip_prefix(&src).unwrap_or(file);
            out.push(format!("{}:{n}: {line}", name.display()));
        }
    }
    out
}

/// Task #95: the shared mutation fixture turns both guards red on its real
/// offenders only, past the comment, raw-string and nested test-only decoys.
#[test]
fn both_guards_flag_only_the_real_offenders_in_the_shared_fixture() {
    let text = rust_source::GUARD_FIXTURE;
    let line_of = |needle: &str| {
        text.lines()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("the fixture holds {needle}"))
            + 1
    };
    let eprintlns: Vec<usize> = production_matches(text, "eprintln!")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(eprintlns, [line_of("eprintln!(\"real\")")]);
    let spawns: Vec<usize> = bare_spawns(text).into_iter().map(|(n, _)| n).collect();
    assert_eq!(spawns, [line_of("std::thread::spawn")]);
}
