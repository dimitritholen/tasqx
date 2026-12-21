//! The one D9 precedence resolver: flag, environment, file, default.

use crate::config::setting::Setting;

/// Which layer supplied the value a user is looking at. Reported by
/// `config list` because the question behind a surprising setting is always
/// "which layer won", and a bare value cannot answer it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Default,
    File,
    Env,
    Flag,
}

impl Source {
    pub fn label(self, s: &Setting) -> String {
        match self {
            Source::Default => "default".to_string(),
            Source::File => "config.toml".to_string(),
            Source::Env => s
                .env
                .map(|e| format!("${e}"))
                .unwrap_or_else(|| "env".into()),
            Source::Flag => s
                .flag
                .map(|f| f.to_string())
                .unwrap_or_else(|| "flag".into()),
        }
    }
}

/// A value is present only if it is non-empty after trimming. Lifted verbatim
/// from `theme::resolve_name`: without it `TASQX_THEME=" "` selects a theme
/// named " " and falls through to the "unknown theme" path instead of the
/// default.
fn pick(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// Resolve one setting across the D9 chain, reporting which layer won.
///
/// `flag` is the CLI value; `file` is the value read from `config.toml`. The
/// env layer is read here rather than passed in, so a caller cannot forget it.
pub fn resolve(s: &Setting, flag: Option<&str>, file: Option<&str>) -> (String, Source) {
    resolve_with(s, flag, file, |name| std::env::var(name).ok())
}

/// [`resolve`] over an explicit environment lookup, so the env layer is
/// testable without mutating process-global env under cargo's parallel threads.
pub fn resolve_with(
    s: &Setting,
    flag: Option<&str>,
    file: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
) -> (String, Source) {
    if let Some(v) = pick(flag) {
        return (v.to_string(), Source::Flag);
    }
    if let Some(name) = s.env {
        if let Some(raw) = env(name) {
            if let Some(v) = pick(Some(&raw)) {
                return (v.to_string(), Source::Env);
            }
        }
    }
    if let Some(v) = pick(file) {
        return (v.to_string(), Source::File);
    }
    (s.default.to_string(), Source::Default)
}
