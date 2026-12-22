//! The typed readers (`config_*`) the daemon, the board and the task detail
//! consult.

use std::time::Duration;

use jiff::SignedDuration;
use tasqx_core::markdown::TimeFormat;
use tasqx_core::{ApiError, Engine};

use crate::config;

/// Whether a `Kind::Bool` opt-in setting — `tokens.enabled` (#17),
/// `otlp.enabled` (#18) — is on.
///
/// Both are opt-in, so every failure mode — no config dir, no file,
/// malformed TOML, wrong type — lands on off, and a fresh install neither
/// parses AI tool transcripts nor opens a local telemetry port until the user
/// asks.
pub(crate) fn config_is_enabled(key: &str) -> bool {
    let s = config::find(key).unwrap_or_else(|| panic!("{key} is a registered setting"));
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v == "true"
}

/// [`config_is_enabled`], read from the file every time and not through
/// [`config::ConfigFile::user`]: a daemon asks for as long as it runs, and the
/// setting is written by another process (D366).
pub(crate) fn config_is_enabled_now(key: &str) -> bool {
    let s = config::find(key).unwrap_or_else(|| panic!("{key} is a registered setting"));
    let written = config::config_dir().and_then(|dir| config::toml_value(Some(&dir), s));
    config::resolve(s, None, written.as_deref()).0 == "true"
}

/// Read `[detail] time_format` from `config.toml`.
///
/// Falls back to `Both` on every failure — no config dir, no file, malformed
/// TOML, or a value the registry would have refused had it come through
/// `config set` — matching how [`config_is_enabled`] treats its own failure
/// modes. A hand-edited `config.toml` is the one path that reaches the writer's
/// validation, so this side must not trust what it reads.
pub(crate) fn config_detail_time_format() -> TimeFormat {
    config_detail_time_format_in(&config::ConfigFile::user())
}

/// [`config_detail_time_format`] out of a file already in hand.
pub(crate) fn config_detail_time_format_in(file: &config::ConfigFile) -> TimeFormat {
    let s = config::find("detail.time_format").expect("detail.time_format is a registered setting");
    let (v, _) = config::resolve(s, None, file.value(s).as_deref());
    match v.as_str() {
        "iso" => TimeFormat::Iso,
        "relative" => TimeFormat::Relative,
        _ => TimeFormat::Both,
    }
}

/// Read `[tasks] stalled_after` (D359): how long an active task may be silent
/// before it is pointed out, `None` for never. A hand-written value that is no
/// duration falls back to the default, as [`config_detail_time_format`] does.
///
/// Read from the file every time and not through [`config::ConfigFile::user`]:
/// a daemon or MCP server asks for as long as it runs, and the setting is
/// written by another process.
fn config_stalled_after() -> Option<SignedDuration> {
    let s =
        config::find("tasks.stalled_after").expect("tasks.stalled_after is a registered setting");
    let written = config::config_dir().and_then(|dir| config::toml_value(Some(&dir), s));
    let (v, _) = config::resolve(s, None, written.as_deref());
    config::parse_span(&v).unwrap_or(Some(tasqx_core::engine::task::DEFAULT_STALLED_AFTER))
}

/// Open the store at `path` with the settings its reads follow.
pub(crate) fn open_configured(path: &str) -> Result<Engine, ApiError> {
    Ok(Engine::open(path)?.with_stalled_after(config_stalled_after))
}

/// Read `[mcp] add_status` from `config.toml` (D238): the status a
/// `tasqx_add_task` that names none is filed under. Falls back to `pending` on
/// any failure, as [`config_detail_time_format`] does.
pub(crate) fn config_mcp_add_status() -> String {
    let s = config::find("mcp.add_status").expect("mcp.add_status is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    if v == tasqx_core::types::Status::Triage.as_str() {
        v
    } else {
        "pending".to_string()
    }
}

/// Read `[otlp] port` from `config.toml` (#18), falling back to the registered
/// default (4318). The registry already validated the range, so a parse failure
/// here can only be the default, which is a valid `u16`.
pub(crate) fn config_otlp_port() -> u16 {
    let s = config::find("otlp.port").expect("otlp.port is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v.parse::<u16>().unwrap_or_else(|_| {
        s.default
            .parse()
            .expect("the registered default is a valid port")
    })
}

/// `[board] port`, with `--port` over it: the port `tasqx board` binds, `0`
/// meaning a free one.
pub(crate) fn config_board_port(flag: Option<u16>) -> u16 {
    let s = config::find("board.port").expect("board.port is a registered setting");
    let flag = flag.map(|p| p.to_string());
    let (v, _) = config::resolve(s, flag.as_deref(), config::toml_value(None, s).as_deref());
    v.parse::<u16>().unwrap_or(0)
}

/// Read `[daemon] idle_timeout` from `config.toml` (D5): how long the daemon
/// may sit with no clients and no work before it exits by itself.
///
/// Off unless the user asked for it, and every failure mode lands on off — the
/// same direction [`config_is_enabled`] falls
/// in, for a sharper reason: the surprise here is not a missing toast but a
/// background process that vanishes mid-session, and nothing in a daemon's
/// output would explain it after the fact.
pub(crate) fn config_daemon_idle_timeout() -> Option<Duration> {
    let s =
        config::find("daemon.idle_timeout").expect("daemon.idle_timeout is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    idle_timeout_from_minutes(&v)
}

/// The registry's minutes string as the daemon's `Option<Duration>`.
///
/// Split out of [`config_daemon_idle_timeout`] because it is the whole of the
/// decision and the only part testable without a config directory: `0` and
/// anything unparseable are both "never exit". Unparseable is reachable — the
/// writer's range check only covers `config set`, and a hand-edited
/// `idle_timeout = "soon"` reaches here as the default string either way.
pub(crate) fn idle_timeout_from_minutes(value: &str) -> Option<Duration> {
    let minutes = value.trim().parse::<u64>().ok()?;
    (minutes > 0).then(|| Duration::from_secs(minutes * 60))
}
