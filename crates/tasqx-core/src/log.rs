//! Engine diagnostic logging.
//!
//! One [`Logger`] seam for `tasqx-core`: [`StderrLogger`] writes formatted
//! `tasqx <component>: <message>` lines to stderr, [`crate::daemon::DaemonOptions::logger`]
//! lets callers and tests inject a custom sink, and the crate-private `line`
//! writes through the default stderr sink for standalone helpers.

use std::io::Write;

/// A diagnostic log sink. `Send + Sync` so the daemon can share one behind an
/// `Arc` across its background threads.
pub trait Logger: Send + Sync {
    /// Record one diagnostic `message` attributed to `component`.
    fn log(&self, component: &str, message: &str);
}

/// The default sink: writes `tasqx <component>: <message>` to stderr.
pub struct StderrLogger;

impl Logger for StderrLogger {
    fn log(&self, component: &str, message: &str) {
        write_line(&mut std::io::stderr().lock(), component, message);
    }
}

/// Format one log line as `tasqx <component>: <message>`.
pub(crate) fn format_line(component: &str, message: &str) -> String {
    format!("tasqx {component}: {message}")
}

/// Write one formatted log line and a trailing newline to `out`.
pub(crate) fn write_line(out: &mut impl Write, component: &str, message: &str) {
    let _ = writeln!(out, "{}", format_line(component, message));
}

/// Write one diagnostic line to the default stderr sink.
pub(crate) fn line(component: &str, message: &str) {
    StderrLogger.log(component, message);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    #[test]
    fn format_line_prefixes_component_and_message() {
        assert_eq!(
            format_line("daemon", "listening on sock"),
            "tasqx daemon: listening on sock"
        );
        assert_eq!(
            format_line("mcp", "memory refresh failed: io"),
            "tasqx mcp: memory refresh failed: io"
        );
    }

    #[test]
    fn write_line_emits_formatted_line_with_newline() {
        let mut out = Vec::new();
        write_line(&mut out, "tokens", "codex token-count drift");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "tasqx tokens: codex token-count drift\n"
        );
    }

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension() == Some(OsStr::new("rs"))
                && path.file_name() != Some(OsStr::new("tests.rs"))
            {
                out.push(path);
            }
        }
    }

    #[test]
    fn no_production_code_in_tasqx_core_calls_eprintln() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&src, &mut files);
        assert!(
            files.len() > 15,
            "only {} sources found under {}",
            files.len(),
            src.display()
        );

        let mut offenders = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file)
                .unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
            for (n, line) in text.lines().enumerate() {
                if line == "#[cfg(test)]" {
                    break;
                }
                if line.trim_start().starts_with("//") {
                    continue;
                }
                if line.contains("eprintln!") {
                    let name = file.strip_prefix(&src).unwrap_or(file);
                    offenders.push(format!("{}:{}: {}", name.display(), n + 1, line.trim()));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "production code in tasqx-core must log through crate::log instead of eprintln!:\n{}",
            offenders.join("\n")
        );
    }
}
