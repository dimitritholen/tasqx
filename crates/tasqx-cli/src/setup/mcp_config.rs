//! A tool's own MCP config file: where it is, and the `tasqx` entry in it.
//! Read only; the tool itself does the writing.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::agent_tools::{Config, Tool, CODEX, SERVE};
use super::Home;

/// The config file `tool` keeps its user-level MCP servers in when setup runs
/// it. Without `--home`, Claude Code and Gemini inherit an override of their
/// home and follow it; Codex does not, because `command` removes `CODEX_HOME`.
pub(super) fn config_path(tool: &Tool, home: &Home) -> PathBuf {
    config_in(tool, home, std::env::var_os(tool.home_var.0))
}

/// `config_path`, with `own` as the inherited value of the tool's variable.
pub(super) fn config_in(tool: &Tool, home: &Home, own: Option<OsString>) -> PathBuf {
    let (Config::Json(file) | Config::JsonWithComments(file) | Config::Toml(file)) = tool.config;
    let follows = !home.given && tool.home_var.0 != CODEX.home_var.0;
    let own = own.filter(|v| follows && !v.is_empty());
    let dir = own.map_or_else(|| home.dir.clone(), PathBuf::from);
    // Joined by component, so one path does not mix two separators.
    file.split('/').fold(dir, |at, part| at.join(part))
}

/// The `tasqx` entry among the tool's user-level MCP servers, whatever the
/// file format. A file that is there and cannot be read, or does not have the
/// shape the tool writes, is an `Err` that says why: it may hold an entry.
pub(super) fn mcp_entry(tool: &Tool, home: &Home) -> Result<Option<Value>, String> {
    let file = config_path(tool, home);
    let unreadable = |why: &str| format!("{} cannot be read: {}", file.display(), why.trim());
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        // A dangling link is the user's own, not an absent file.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && std::fs::symlink_metadata(&file).is_err() =>
        {
            return Ok(None)
        }
        Err(e) => return Err(unreadable(&e.to_string())),
    };
    let text = match tool.config {
        Config::Toml(_) => {
            let doc: toml_edit::DocumentMut = text
                .parse()
                .map_err(|e: toml_edit::TomlError| unreadable(e.message()))?;
            let Some(servers) = doc.get("mcp_servers") else {
                return Ok(None);
            };
            let servers = servers
                .as_table_like()
                .ok_or_else(|| unreadable("`mcp_servers` is not a table"))?;
            let Some(e) = servers.get("tasqx") else {
                return Ok(None);
            };
            return Ok(Some(e.clone().into_value().map_or(Value::Null, from_toml)));
        }
        Config::Json(_) => text,
        Config::JsonWithComments(_) => without_comments(&text),
    };
    let doc: Value = serde_json::from_str(&text).map_err(|e| unreadable(&e.to_string()))?;
    let doc = doc
        .as_object()
        .ok_or_else(|| unreadable("it is not a JSON object"))?;
    match doc.get("mcpServers") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(servers)) => Ok(servers.get("tasqx").cloned()),
        Some(_) => Err(unreadable("`mcpServers` is not an object")),
    }
}

/// A TOML value as JSON, every key of it, so two entries can be compared:
/// tasqx's one TOML parser (D229) carries no serde. What JSON has no type for
/// keeps its text.
fn from_toml(v: toml_edit::Value) -> Value {
    use toml_edit::Value as T;
    match v {
        T::String(s) => s.into_value().into(),
        T::Integer(n) => n.into_value().into(),
        T::Boolean(b) => b.into_value().into(),
        T::Array(a) => a.into_iter().map(from_toml).collect(),
        T::InlineTable(t) => {
            let pairs = t.into_iter().map(|(k, v)| (k.to_string(), from_toml(v)));
            Value::Object(pairs.collect())
        }
        T::Float(f) => json!({ "float": f.into_value().to_string() }),
        T::Datetime(d) => json!({ "datetime": d.into_value().to_string() }),
    }
}

/// `text` without its `//` and `/* */` comments, as Gemini reads its settings.
/// What stands inside a string is text, and a comment left open is left in,
/// for the parser to refuse.
pub(super) fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            continue;
        }
        if let Some(end) = rest.strip_prefix("/*").and_then(|r| r.find("*/")) {
            out.push(' ');
            rest = &rest[end + 4..];
            continue;
        }
        let len = if c == '"' {
            let mut escaped = false;
            let end = rest[1..].find(|c: char| {
                let closes = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                closes
            });
            end.map_or(rest.len(), |i| i + 2)
        } else {
            c.len_utf8()
        };
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// Whether a `tasqx` MCP entry is the one `mcp_add` writes: a `tasqx` command
/// (bare or by path) with the write-scope `mcp serve` arguments.
pub(super) fn is_ours(entry: &Value) -> bool {
    entry.get("args") == Some(&json!(SERVE))
        && entry
            .get("command")
            .and_then(Value::as_str)
            .and_then(|c| Path::new(c).file_stem())
            .is_some_and(|s| s == "tasqx")
}
