//! `tasqx setup` (DESIGN.md D159, amended by D158's successor for #696): the
//! Claude Code, Codex CLI and Gemini CLI integrations, installed from what
//! this binary carries.
//!
//! Two items per tool, three for Claude Code (D310). `mcp` is the user-level MCP registration, read out of
//! the tool's own config file and written only through that tool's
//! `mcp add` — each tool rewrites its config while it runs, so a second writer
//! would race it. The skills are the repository's own `SKILL.md` files,
//! compiled in, so the skills a user installs are the ones that match the
//! tasqx they run. A tool is listed only when its binary (`claude`, `codex`,
//! `gemini`) is on `PATH`.
//!
//! A skill's state is a byte comparison and nothing more: absent, equal, or
//! different. A different file is either an older bundled copy or the user's
//! own edit, and without a record of what was installed those two cannot be
//! told apart, so both are kept unless `--force` (or a tick on the screen)
//! says to replace them.
// ponytail: no install manifest, so an outdated copy reads as `differs`; a
// hash of each shipped version would tell "old" from "edited" if that matters.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::render;
use crate::theme::Ctx;
use crate::tui;

/// The server every tool is told to run, after its own `tasqx` command.
const SERVE: [&str; 4] = ["mcp", "serve", "--scope", "write"];

/// Where a tool keeps its user-level MCP servers.
#[derive(Clone, Copy)]
pub enum Config {
    /// `mcpServers` in a JSON file.
    Json(&'static str),
    /// The same in a file whose comments the tool strips (Gemini 0.63.0,
    /// `packages/cli/src/config/settings.ts`).
    JsonWithComments(&'static str),
    /// `mcp_servers` in a TOML file.
    Toml(&'static str),
}

/// One agent tool setup can wire tasqx into.
///
/// Argv and paths below were checked against the real CLIs on 2026-10-08, not
/// from memory (see DESIGN.md, the D158 amendment):
/// - claude: `claude mcp add --help`; config `~/.claude.json`, skills `~/.claude/skills`.
/// - codex 0.154.0: `codex mcp add --help` reads `add [OPTIONS] <NAME> (--url <URL> | -- <COMMAND>...)`
///   and has no scope flag (user-level only); `HOME=<tmp> codex mcp add tasqx -- tasqx mcp
///   serve --scope write` wrote `[mcp_servers.tasqx]` with `command`/`args` to
///   `$HOME/.codex/config.toml`; skills in `$CODEX_HOME/skills` (`~/.codex/skills`), per
///   the skill-creator text inside the binary.
/// - gemini 0.63.0 (`npx -y @google/gemini-cli@latest mcp add --help`): `-s, --scope user|project`
///   with default `project`; `HOME=<tmp> gemini mcp add --scope user tasqx tasqx -- mcp serve
///   --scope write` wrote `mcpServers.tasqx` to `$HOME/.gemini/settings.json`. Without the
///   `--` its parser swallows `--scope write` as its own flag and adds nothing. Skills:
///   `~/.gemini/skills/<name>/SKILL.md` (its `docs/cli/skills.md`).
pub struct Tool {
    /// The prefix on `--only` names (`codex:mcp`); Claude's are bare.
    pub id: &'static str,
    pub label: &'static str,
    /// The command looked up on `PATH` and run to register.
    pub bin: &'static str,
    /// The tool's directory under the home; its skills go in `<dir>/skills`.
    pub dir: &'static str,
    pub config: Config,
    /// The variable that moves the tool's home past `HOME`, and the directory
    /// under setup's home it names when `--home` is given (D316).
    pub home_var: (&'static str, &'static str),
    pub mcp_add: &'static [&'static str],
    pub mcp_remove: &'static [&'static str],
}

const CLAUDE: Tool = Tool {
    id: "claude",
    label: "Claude Code",
    bin: "claude",
    dir: ".claude",
    config: Config::Json(".claude.json"),
    home_var: ("CLAUDE_CONFIG_DIR", ""),
    mcp_add: &[
        "mcp", "add", "--scope", "user", "tasqx", "--", "tasqx", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "--scope", "user", "tasqx"],
};

const CODEX: Tool = Tool {
    id: "codex",
    label: "Codex",
    bin: "codex",
    dir: ".codex",
    config: Config::Toml(".codex/config.toml"),
    home_var: ("CODEX_HOME", ".codex"),
    mcp_add: &[
        "mcp", "add", "tasqx", "--", "tasqx", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "tasqx"],
};

const GEMINI: Tool = Tool {
    id: "gemini",
    label: "Gemini",
    bin: "gemini",
    dir: ".gemini",
    config: Config::JsonWithComments(".gemini/settings.json"),
    home_var: ("GEMINI_CLI_HOME", ""),
    mcp_add: &[
        "mcp", "add", "--scope", "user", "tasqx", "tasqx", "--", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "--scope", "user", "tasqx"],
};

impl Tool {
    /// A tool is offered only when its binary is found on PATH (D224).
    fn offered(&self) -> bool {
        on_path(self.bin)
    }
}

/// The file `bin` names on `PATH`. On Windows an `.exe` anywhere on it, or else
/// the `.cmd` shim npm, pnpm and Volta install (D326); an `.exe` keeps winning,
/// so a machine that has both runs the client it always ran. The first one that
/// can be executed, as the system's own lookup picks it, or else the first
/// there is, whose launch says what is wrong. An empty entry names nothing: a
/// stray separator in `PATH` must not offer a file from the directory setup was
/// started in (D316, D326).
fn find(bin: &str) -> Option<PathBuf> {
    find_in(bin, &std::env::var_os("PATH")?)
}

fn find_in(bin: &str, path: &OsStr) -> Option<PathBuf> {
    let names = if cfg!(windows) {
        vec![format!("{bin}.exe"), format!("{bin}.cmd")]
    } else {
        vec![bin.to_string()]
    };
    let files = || {
        names.iter().flat_map(|name| {
            entries(path)
                .map(move |d| d.join(name))
                .filter(|f| f.is_file())
        })
    };
    files().find(|f| executable(f)).or_else(|| files().next())
}

/// The directories `path` names, leaving out its empty entries.
fn entries(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|d| !d.as_os_str().is_empty())
}

/// Whether `f` is a batch file, which only runs through `cmd.exe`.
fn is_shim(f: &Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
}

#[cfg(unix)]
fn executable(f: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(f).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn executable(_: &Path) -> bool {
    true
}

fn on_path(bin: &str) -> bool {
    find(bin).is_some()
}

/// What `run` prints when none of the supported tools is on `PATH` (D224).
const NO_TOOL_HINT: &str = "no supported agent tool found on PATH: install Claude Code \
    (npm install -g @anthropic-ai/claude-code), Codex (npm install -g @openai/codex) or \
    Gemini CLI (npm install -g @google/gemini-cli), then run `tasqx setup` again.";

/// The nudge `run` prints when `ripwire` is not on `PATH`, and the same words
/// `tasqx setup --help` shows for the same case (D178, `cmddoc.rs`), so the
/// two cannot drift apart. Names the upstream repository — ripwire ships no
/// Homebrew formula and no Scoop manifest tasqx could depend on — but never a
/// package name tasqx would have to keep current, and runs no download.
pub(crate) const RIPWIRE_INSTALL_HINT: &str =
    "ripwire not found on PATH: install it from https://github.com/redhat-et/ripwire and put \
     it on PATH.";

/// One thing setup can install.
pub struct Item {
    /// What `--only` takes: bare for Claude Code, `codex:mcp` for the rest.
    pub name: &'static str,
    /// `mcp`, `tasqx-workflow` or `retro`: the skill's directory name.
    pub base: &'static str,
    pub tool: &'static Tool,
    /// A few words on what it is.
    pub what: &'static str,
    /// The bundled `SKILL.md`, or `None` for the MCP registration.
    pub skill: Option<&'static str>,
}

const WORKFLOW: &str = include_str!("../../../.claude/skills/tasqx-workflow/SKILL.md");
const RETRO: &str = include_str!("../../../.claude/skills/retro/SKILL.md");

/// The two items every tool gets: the MCP registration and the workflow skill.
macro_rules! common {
    ($tool:expr, $p:literal) => {
        [
            Item {
                name: concat!($p, "mcp"),
                base: "mcp",
                tool: &$tool,
                what: "MCP server, write access",
                skill: None,
            },
            Item {
                name: concat!($p, "tasqx-workflow"),
                base: "tasqx-workflow",
                tool: &$tool,
                what: "search, track, annotate",
                skill: Some(WORKFLOW),
            },
        ]
    };
}

/// Retro is installed for Claude Code only (D310): it delegates to the `Agent`
/// tool, drafts with `skill-creator` and names hookify, none of which Codex or
/// Gemini has, so a copy there would be instructions its agent cannot follow.
pub const ITEMS: [Item; 7] = {
    let [cm, cw] = common!(CLAUDE, "");
    let [xm, xw] = common!(CODEX, "codex:");
    let [gm, gw] = common!(GEMINI, "gemini:");
    [
        cm,
        cw,
        Item {
            name: "retro",
            base: "retro",
            tool: &CLAUDE,
            what: "end-of-session lessons",
            skill: Some(RETRO),
        },
        xm,
        xw,
        gm,
        gw,
    ]
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    NotInstalled,
    /// The MCP registration runs `tasqx mcp serve --scope write`.
    Installed,
    /// A skill byte-equal to the bundled one.
    Current,
    /// A skill that is not the bundled one, or a registration that runs
    /// something other than the write-scope server.
    Differs,
    /// The tool's config is there and cannot be read, so what it holds is not
    /// known. Setup leaves it alone, `--force` or not (D326).
    Unreadable,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NotInstalled => "not installed",
            Status::Installed => "installed",
            Status::Current => "current",
            Status::Differs => "differs",
            Status::Unreadable => "unreadable",
        }
    }

    /// Whether the reader has something to act on in this state.
    pub fn wants_attention(self) -> bool {
        matches!(
            self,
            Status::NotInstalled | Status::Differs | Status::Unreadable
        )
    }
}

fn skill_path(home: &Path, item: &Item) -> PathBuf {
    home.join(item.tool.dir)
        .join("skills")
        .join(item.base)
        .join("SKILL.md")
}

/// The config file `tool` keeps its user-level MCP servers in when setup runs
/// it. Without `--home`, Claude Code and Gemini inherit an override of their
/// home and follow it; Codex does not, because `command` removes `CODEX_HOME`.
fn config_path(tool: &Tool, home: &Home) -> PathBuf {
    config_in(tool, home, std::env::var_os(tool.home_var.0))
}

/// `config_path`, with `own` as the inherited value of the tool's variable.
fn config_in(tool: &Tool, home: &Home, own: Option<OsString>) -> PathBuf {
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
fn mcp_entry(tool: &Tool, home: &Home) -> Result<Option<Value>, String> {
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
fn without_comments(text: &str) -> String {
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

/// The file an item is written to, or that its tool registers it in.
fn target(item: &Item, home: &Home) -> PathBuf {
    match item.skill {
        None => config_path(item.tool, home),
        Some(_) => skill_path(&home.dir, item),
    }
}

pub fn status(item: &Item, home: &Home) -> Status {
    match item.skill {
        None => {
            match mcp_entry(item.tool, home) {
                Err(_) => Status::Unreadable,
                Ok(None) => Status::NotInstalled,
                Ok(Some(e)) if is_ours(&e) => Status::Installed,
                // A read-only or hand-made registration is kept, not trusted.
                Ok(Some(_)) => Status::Differs,
            }
        }
        Some(body) => match std::fs::read(skill_path(&home.dir, item)) {
            Ok(bytes) if bytes == body.as_bytes() => Status::Current,
            Ok(_) => Status::Differs,
            // A dangling symlink is the user's own link, not an absent file.
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && !std::fs::symlink_metadata(skill_path(&home.dir, item))
                        .is_ok_and(|m| m.file_type().is_symlink()) =>
            {
                Status::NotInstalled
            }
            // Unreadable is not absent: never overwrite what cannot be compared.
            Err(_) => Status::Differs,
        },
    }
}

/// Whether a `tasqx` MCP entry is the one `mcp_add` writes: a `tasqx` command
/// (bare or by path) with the write-scope `mcp serve` arguments.
fn is_ours(entry: &Value) -> bool {
    entry.get("args") == Some(&json!(SERVE))
        && entry
            .get("command")
            .and_then(Value::as_str)
            .and_then(|c| Path::new(c).file_stem())
            .is_some_and(|s| s == "tasqx")
}

/// The home setup reads and writes, and whether `--home` named it.
pub struct Home {
    pub dir: PathBuf,
    /// `--home` was given: user config is written under `dir` only (D316).
    pub given: bool,
}

/// What to launch for `tool`, which `find` detected as `found`. With `--home`,
/// that very file: Windows looks beside `tasqx.exe` before `PATH`, and a
/// relative `PATH` entry means something else once the tool starts in the home
/// (D316). A shim is that very file without `--home` too, because Windows adds
/// only `.exe` to a bare name (D326).
///
/// A shim `cmd.exe` cannot be trusted with is refused here, before anything is
/// started or created: one whose path it would expand, and one that would have
/// to start in a directory without a drive letter (a network share, or the
/// `\\?\` spelling of a local one), which it leaves for the Windows one.
fn program(tool: &Tool, home: &Home, found: Option<PathBuf>) -> Result<PathBuf, String> {
    if !home.given && !found.as_deref().is_some_and(is_shim) {
        return Ok(tool.bin.into());
    }
    let found = found.ok_or_else(|| format!("failed: `{}` is not on PATH", tool.bin))?;
    let found =
        std::path::absolute(&found).map_err(|e| format!("failed: {}: {e}", found.display()))?;
    if is_shim(&found) {
        // One percent sign is a letter to `cmd.exe`; a pair can be a variable.
        if found.to_string_lossy().matches('%').count() > 1 {
            return Err(format!(
                "failed: {} has percent signs in its path, which cmd.exe would expand; \
                 install {} in another folder",
                found.display(),
                tool.label
            ));
        }
        if home.given {
            let dir = std::path::absolute(&home.dir)
                .map_err(|e| format!("failed: {}: {e}", home.dir.display()))?;
            if dir.to_string_lossy().starts_with(r"\\") {
                return Err(format!(
                    "failed: `{}` is a batch file, and cmd.exe cannot start in {}; use a \
                     home whose path starts with a drive letter, such as C:",
                    tool.bin,
                    dir.display()
                ));
            }
        }
    }
    Ok(found)
}

/// The `PATH` a tool gets, or `None` for the one setup has. A launcher finds
/// its interpreter there, so an empty entry, which would have it look in the
/// directory it starts in, is left out; and when it `moves` to another
/// directory a relative entry (`C:tools` included) is made to go on naming what
/// it does where setup was started. A `PATH` that needs neither is not set
/// again, because setting it changes the order Windows looks in.
fn child_path(path: &OsStr, moves: bool) -> Result<Option<OsString>, String> {
    let empty = std::env::split_paths(path).any(|d| d.as_os_str().is_empty());
    if !moves && !empty {
        return Ok(None);
    }
    let kept: Vec<PathBuf> = entries(path)
        .map(|d| if moves { std::path::absolute(d) } else { Ok(d) })
        .collect::<Result<_, _>>()
        .map_err(|e| format!("failed: PATH: {e}"))?;
    std::env::join_paths(kept)
        .map(Some)
        .map_err(|e| format!("failed: PATH: {e}"))
}

/// `program`, with its home set to setup's, so `--home` reaches the profile
/// the tool writes as well as the one setup reads (D316).
fn command(tool: &Tool, home: &Home, program: &Path) -> Result<std::process::Command, String> {
    // The standard library starts a `.cmd` through the system's `cmd.exe` and
    // quotes the arguments for it, or refuses one it cannot pass intact, so no
    // command line is put together here (D326).
    let mut c = std::process::Command::new(program);
    if is_shim(program) {
        // A shim runs a bare `node`, which `cmd.exe` looks for in the current
        // directory first: a `node.exe` in the project setup was started in
        // must not run in its place.
        c.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    // Codex puts its config under $CODEX_HOME when set, which would split what
    // setup reads (`<home>/.codex`) from where `codex mcp add` writes.
    c.env_remove("CODEX_HOME");
    let mut dir = home.dir.clone();
    if home.given {
        dir = std::path::absolute(&dir)
            .map_err(|e| format!("failed: {}: {e}", home.dir.display()))?;
        let (var, sub) = tool.home_var;
        // `HOME` moves all three on Linux and macOS, so only an inherited
        // override can lead one out. On Windows Codex asks the known-folder
        // API and ignores `USERPROFILE`, so each tool is told its directory,
        // which Codex refuses when it does not exist.
        let at = if cfg!(windows) {
            dir.join(sub)
        } else {
            dir.clone()
        };
        std::fs::create_dir_all(&at)
            .map_err(|e| format!("failed: cannot create {}: {e}", at.display()))?;
        if cfg!(windows) {
            c.env(var, at);
        } else {
            c.env_remove(var);
        }
        // Gemini migrates the settings of the directory it starts in, and
        // Codex loads a project config from there.
        c.current_dir(&dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(path) = child_path(&path, home.given)? {
            c.env("PATH", path);
        }
    }
    c.env("HOME", &dir);
    #[cfg(windows)]
    c.env("USERPROFILE", &dir);
    Ok(c)
}

/// Runs `<tool> <argv>` under setup's home.
fn cli(tool: &Tool, home: &Home, argv: &[&str]) -> Result<(), String> {
    let mut c = command(tool, home, &program(tool, home, find(tool.bin))?)?;
    match c.args(argv).output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            // Some launchers say what is wrong on stdout.
            let mut why = String::from_utf8_lossy(&out.stderr);
            if why.trim().is_empty() {
                why = String::from_utf8_lossy(&out.stdout);
            }
            let why = match why.trim() {
                "" => " and printed nothing".to_string(),
                why => format!(": {why}"),
            };
            Err(format!(
                "failed: `{} {} {}` exited {}{why}",
                tool.bin,
                argv[0],
                argv[1],
                out.status
                    .code()
                    .map_or("on a signal".into(), |c| c.to_string()),
            ))
        }
        Err(e) => Err(format!("failed: cannot run `{}`: {e}", tool.bin)),
    }
}

/// What installing one item did, as the word a result line prints.
struct Outcome {
    said: String,
    failed: bool,
}

/// What the user agreed to have done with an item.
#[derive(Clone, Copy)]
enum Consent {
    /// `--yes`: whatever is not there yet.
    Missing,
    /// `--force`: what differs too.
    Replace,
    /// A check on the screen, which showed this state: what it announced for
    /// that state and nothing else.
    Shown(Status),
}

fn install(item: &Item, home: &Home, consent: Consent) -> Outcome {
    let ok = |s: &str| Outcome {
        said: s.to_string(),
        failed: false,
    };
    let st = status(item, home);
    let force = match consent {
        Consent::Missing => false,
        Consent::Replace => true,
        Consent::Shown(shown) => {
            let there = matches!(st, Status::Current | Status::Installed);
            if st != shown && !there {
                return Outcome {
                    said: format!(
                        "failed: left alone, it changed from `{}` to `{}` while setup ran; \
                         run setup again",
                        shown.label(),
                        st.label()
                    ),
                    failed: true,
                };
            }
            true
        }
    };
    match (item.skill, st) {
        (_, Status::Current) => ok("already current"),
        (None, Status::Installed) => ok("already installed"),
        (_, Status::Unreadable) => Outcome {
            said: format!(
                "failed: {}; fix that file, then run setup again",
                mcp_entry(item.tool, home).err().unwrap_or_default()
            ),
            failed: true,
        },
        (Some(_), Status::Differs) if !force => {
            ok("kept, differs from the bundled copy — rerun with --force to replace it")
        }
        (None, Status::Differs) if !force => ok(
            "kept, does not run `tasqx mcp serve --scope write` — rerun with --force to replace it",
        ),
        (Some(body), _) => {
            let path = skill_path(&home.dir, item);
            match crate::verbs::write_atomically(&path, body) {
                Ok(()) if st == Status::Differs => ok("updated"),
                Ok(()) => ok("installed"),
                Err(e) => Outcome {
                    said: format!("failed: {}", e.message),
                    failed: true,
                },
            }
        }
        (None, st) => register_mcp(item.tool, home, st == Status::Differs),
    }
}

/// How long a registration may take to appear once the client has exited, and
/// how often setup looks.
const SETTLES: Duration = Duration::from_secs(2);
const LOOKS: Duration = Duration::from_millis(50);

/// What `read` finds once `tasqx`'s own registration is there, or at the end of
/// `SETTLES`: a client may hand the write to a process that outlives it. It
/// looks before it pauses, so one that is there at once is not waited for.
fn settled(
    mut read: impl FnMut() -> Result<Option<Value>, String>,
    mut pause: impl FnMut(Duration),
) -> Result<Option<Value>, String> {
    let mut waited = Duration::ZERO;
    loop {
        let there = read();
        if matches!(&there, Ok(Some(e)) if is_ours(e)) || waited >= SETTLES {
            return there;
        }
        pause(LOOKS);
        waited += LOOKS;
    }
}

/// `<tool> mcp add`, after `<tool> mcp remove` when `replace`; a failed remove
/// adds nothing. The exit code is not the proof: Gemini logs a config it could
/// not write and exits 0, so the registration is read back (D326).
fn register_mcp(tool: &Tool, home: &Home, replace: bool) -> Outcome {
    let steps: &[&[&str]] = if replace {
        &[tool.mcp_remove, tool.mcp_add]
    } else {
        &[tool.mcp_add]
    };
    let read = || mcp_entry(tool, home);
    let before = read();
    let ran = steps.iter().try_for_each(|argv| cli(tool, home, argv));
    let there = match ran {
        Ok(()) => settled(read, std::thread::sleep),
        Err(_) => read(),
    };
    let done = ran.and_then(|()| {
        let file = config_path(tool, home);
        let but = match &there {
            Ok(Some(e)) if is_ours(e) => return Ok(()),
            Ok(Some(_)) => format!(
                "{} has a tasqx server that runs something else",
                file.display()
            ),
            Ok(None) => format!("{} has no tasqx server", file.display()),
            Err(why) => why.clone(),
        };
        Err(format!(
            "failed: `{} mcp add` exited 0, but {but}",
            tool.bin
        ))
    });
    match done {
        Ok(()) => Outcome {
            said: if replace { "updated" } else { "installed" }.to_string(),
            failed: false,
        },
        Err(mut said) => {
            if replace {
                said.push_str(match &there {
                    Ok(None) => "; your old registration was removed and nothing is in its place",
                    Ok(Some(_)) if there == before => "; your old registration is still there",
                    Ok(Some(_)) => {
                        "; your old registration is gone and another tasqx entry is there now"
                    }
                    Err(_) => "",
                });
            }
            Outcome { said, failed: true }
        }
    }
}

/// The items `--only` names (`claude:` is optional), in `ITEMS` order, among
/// the tools on offer; all of those when it names none.
fn select(only: &[String]) -> Result<Vec<&'static Item>, ApiError> {
    let offered: Vec<&'static Item> = ITEMS.iter().filter(|i| i.tool.offered()).collect();
    let bare = |n: &str| n.strip_prefix("claude:").unwrap_or(n).to_string();
    for n in only {
        let n = bare(n);
        match ITEMS.iter().find(|i| i.name == n) {
            None => {
                let valid: Vec<&str> = offered.iter().map(|i| i.name).collect();
                return Err(ApiError::bad_request(format!(
                    "unknown setup item {n:?}; the items are {}",
                    valid.join(", ")
                )));
            }
            Some(i) if !i.tool.offered() => {
                return Err(ApiError::bad_request(format!(
                    "{n:?} needs `{}` on PATH, and it is not",
                    i.tool.bin
                )));
            }
            Some(_) => {}
        }
    }
    Ok(offered
        .into_iter()
        .filter(|i| only.is_empty() || only.iter().any(|n| bare(n) == i.name))
        .collect())
}

fn home_dir(flag: Option<&Path>) -> Result<Home, ApiError> {
    match flag {
        Some(p) => Ok(Home {
            dir: p.to_path_buf(),
            given: true,
        }),
        None => directories::BaseDirs::new()
            .map(|d| Home {
                dir: d.home_dir().to_path_buf(),
                given: false,
            })
            .ok_or_else(|| {
                ApiError::bad_request("cannot determine your home directory; pass --home <DIR>")
            }),
    }
}

/// `name  said` rows, the name column fitted to the widest name shown.
fn rows(ctx: &Ctx, cells: &[(&str, String, bool)]) -> String {
    let w = cells
        .iter()
        .map(|(n, ..)| render::width(n))
        .max()
        .unwrap_or(0)
        + 2;
    let mut out = String::new();
    for (name, said, loud) in cells {
        out.push_str(&render::pad(name, w));
        out.push_str(&ctx.paint(if *loud { "warn" } else { "muted" }, said));
        out.push('\n');
    }
    out
}

/// The tools on offer: `TOOL  CLI  UNDER`, one row each.
fn tools_table(ctx: &Ctx, home: &Path, items: &[&Item]) -> String {
    let mut tools: Vec<&Tool> = Vec::new();
    for t in items.iter().map(|i| i.tool) {
        if !tools.iter().any(|x| x.id == t.id) {
            tools.push(t);
        }
    }
    let w = tools
        .iter()
        .map(|t| render::width(t.label))
        .max()
        .unwrap_or(0)
        .max(4)
        + 2;
    let cw = render::width("not on PATH") + 2;
    let mut out = ctx.paint(
        "table.label",
        &format!("{}{}UNDER", render::pad("TOOL", w), render::pad("CLI", cw)),
    );
    out.push('\n');
    for t in tools {
        out.push_str(&render::pad(t.label, w));
        out.push_str(&render::pad(
            if on_path(t.bin) {
                "on PATH"
            } else {
                "not on PATH"
            },
            cw,
        ));
        out.push_str(&ctx.paint("muted", &home.join(t.dir).display().to_string()));
        out.push('\n');
    }
    out
}

fn list(ctx: &Ctx, home: &Home, items: &[&Item]) -> (Value, String) {
    let found: Vec<(&Item, Status)> = items.iter().map(|i| (*i, status(i, home))).collect();
    let name_w = found
        .iter()
        .map(|(i, _)| render::width(i.name))
        .max()
        .unwrap_or(0)
        + 2;
    let status_w = render::width("not installed") + 2;
    let mut out = tools_table(ctx, &home.dir, items);
    out.push('\n');
    out.push_str(&ctx.paint(
        "table.label",
        &format!(
            "{}{}WHAT",
            render::pad("ITEM", name_w),
            render::pad("STATUS", status_w)
        ),
    ));
    out.push('\n');
    for (item, st) in &found {
        out.push_str(&render::pad(item.name, name_w));
        let label = render::pad(st.label(), status_w);
        out.push_str(&ctx.paint(
            if st.wants_attention() {
                "warn"
            } else {
                "muted"
            },
            &label,
        ));
        // What stands in the way says more here than what the item is.
        let why = (*st == Status::Unreadable).then(|| mcp_entry(item.tool, home).err());
        out.push_str(&ctx.paint("muted", why.flatten().as_deref().unwrap_or(item.what)));
        out.push('\n');
    }
    let mut tools: Vec<Value> = Vec::new();
    for t in items.iter().map(|i| i.tool) {
        if !tools.iter().any(|v| v["id"] == t.id) {
            tools.push(
                json!({ "id": t.id, "label": t.label, "cli": t.bin, "found": on_path(t.bin) }),
            );
        }
    }
    let json = json!({
        "home": home.dir.display().to_string(),
        "tools": tools,
        "items": found.iter().map(|(i, s)| json!({ "name": i.name, "status": s.label() })).collect::<Vec<_>>(),
    });
    // Nothing on offer: no empty tables, `run` adds the install hint.
    (json, if items.is_empty() { String::new() } else { out })
}

fn apply(ctx: &Ctx, home: &Home, chosen: &[(&Item, Consent)]) -> crate::CmdOutcome {
    let mut cells = Vec::new();
    let mut doc = Vec::new();
    let mut failed = false;
    for (item, consent) in chosen {
        let o = install(item, home, *consent);
        failed |= o.failed;
        doc.push(
            json!({ "name": item.name, "outcome": o.said, "status": status(item, home).label() }),
        );
        cells.push((item.name, o.said, o.failed));
    }
    let text = rows(ctx, &cells);
    if failed {
        return Err(ApiError::internal(format!("setup did not finish:\n{text}")));
    }
    Ok((
        json!({ "home": home.dir.display().to_string(), "items": doc }),
        text,
    ))
}

/// The flags, as `execute` hands them over.
pub struct Args<'a> {
    pub list: bool,
    pub yes: bool,
    pub force: bool,
    pub only: &'a [String],
    pub home: Option<&'a Path>,
    pub json: bool,
}

pub fn run(ctx: &Ctx, a: Args) -> crate::CmdOutcome {
    let items = select(a.only)?;
    let home = home_dir(a.home)?;
    let (json, mut text) = if a.yes {
        let consent = if a.force {
            Consent::Replace
        } else {
            Consent::Missing
        };
        let chosen: Vec<(&Item, Consent)> = items.iter().map(|i| (*i, consent)).collect();
        apply(ctx, &home, &chosen)?
    } else if a.list || a.json || items.is_empty() || !tui::is_interactive(&ctx.caps) {
        list(ctx, &home, &items)
    } else {
        screen(ctx, &home, &items)?
    };
    if !ITEMS.iter().any(|i| i.tool.offered()) {
        text.push_str(&ctx.paint("muted", NO_TOOL_HINT));
        text.push('\n');
    }
    // D178: tasqx never fetches ripwire, only says once whether it is there;
    // silent when found, so this never grows into a nag on every run.
    if !tasqx_core::mcp::ripwire_on_path() {
        text.push('\n');
        text.push_str(&ctx.paint("muted", RIPWIRE_INSTALL_HINT));
        text.push('\n');
    }
    Ok((json, text))
}

/// The checklist's keys until the reader installs (`true`) or leaves. Enter
/// reads every state again: when a checked item is no longer what the screen
/// shows, the rows are redrawn and asked about once more (D326).
fn setup_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    app: &mut tui::setup::App,
    ctx: &Ctx,
    home: &Home,
) -> std::io::Result<bool> {
    use ratatui::crossterm::event::Event;
    loop {
        let drawn = term.draw(|f| tui::setup::render(app, &ctx.theme, &ctx.caps, f))?;
        let warned = tui::drew_warning(drawn.area);
        let Some(Event::Key(key)) = input.next(None)? else {
            continue;
        };
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(false);
            }
            continue;
        }
        match app.on_key(key) {
            Some(tui::setup::Action::Install) => {
                if app.still_true(|item| status(item, home)) {
                    return Ok(true);
                }
            }
            Some(tui::setup::Action::Quit) => return Ok(false),
            None => {}
        }
    }
}

fn screen(ctx: &Ctx, home: &Home, items: &[&'static Item]) -> crate::CmdOutcome {
    let real_home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
    let at = if real_home.as_deref() == Some(home.dir.as_path()) {
        "~".to_string()
    } else {
        home.dir.display().to_string()
    };
    let rows = items
        .iter()
        .map(|i| {
            let file = target(i, home);
            let shown = match file.strip_prefix(&home.dir) {
                Ok(rest) if at == "~" => Path::new("~").join(rest),
                _ => file,
            };
            (*i, status(i, home), shown.display().to_string())
        })
        .collect();
    let mut app = tui::setup::App::new(rows, at);
    let go = tui::with_terminal(|term| setup_loop(term, &mut tui::Crossterm, &mut app, ctx, home))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?;
    finish(ctx, home, &app, go)
}

/// What the screen's answer does, once it has closed: `go` installs what is
/// checked, and anything else writes nothing.
fn finish(ctx: &Ctx, home: &Home, app: &tui::setup::App, go: bool) -> crate::CmdOutcome {
    if !go {
        return Ok((json!({ "items": [] }), String::new()));
    }
    let chosen: Vec<(&Item, Consent)> = app
        .rows
        .iter()
        .filter(|r| r.ticked)
        .map(|r| (r.item, Consent::Shown(r.status)))
        .collect();
    apply(ctx, home, &chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode;

    /// Task #28 (D310): a skill installed for Codex or Gemini must be one an
    /// agent there can follow, so it names none of Claude Code's own
    /// machinery, and retro, which needs that machinery, is Claude Code's alone.
    #[test]
    fn codex_and_gemini_skills_name_no_claude_code_machinery() {
        const CLAUDE_ONLY: [&str; 5] = [
            "`Agent`",
            "subagent_type",
            "/retro",
            "PostToolUse",
            "CLAUDE.md",
        ];
        for item in ITEMS.iter().filter(|i| i.tool.id != "claude") {
            let Some(text) = item.skill else { continue };
            for word in CLAUDE_ONLY {
                assert!(!text.contains(word), "{} names {word}", item.name);
            }
        }
        let retro: Vec<&str> = ITEMS
            .iter()
            .filter(|i| i.base == "retro")
            .map(|i| i.tool.id)
            .collect();
        assert_eq!(retro, ["claude"]);
        for tool in ["claude", "codex", "gemini"] {
            let bases: Vec<&str> = ITEMS
                .iter()
                .filter(|i| i.tool.id == tool)
                .map(|i| i.base)
                .collect();
            let want: &[&str] = if tool == "claude" {
                &["mcp", "tasqx-workflow", "retro"]
            } else {
                &["mcp", "tasqx-workflow"]
            };
            assert_eq!(bases, want, "{tool}");
        }
    }

    /// Task #141 (D316): the variables and directory each tool is started with.
    /// Without `--home`, setup launches the bare name where it was started and
    /// leaves an inherited override alone, as before; with it,
    /// each tool is pointed inside the home on Windows and its override is
    /// cleared elsewhere, where `HOME` already moves it.
    #[test]
    fn each_tool_is_given_its_home_only_when_home_is_named() {
        let tmp = std::env::temp_dir().join(format!("tasqx-setup-env-{}", std::process::id()));
        let envs = |tool: &Tool, given: bool| -> Vec<(String, Option<String>)> {
            let home = Home {
                dir: tmp.clone(),
                given,
            };
            let c = command(tool, &home, Path::new(tool.bin)).unwrap();
            assert_eq!(c.get_current_dir(), given.then_some(tmp.as_path()));
            if !given {
                let exe = Path::new("bin").join(format!("{}.exe", tool.bin));
                assert_eq!(
                    program(tool, &home, Some(exe)).unwrap(),
                    Path::new(tool.bin)
                );
            }
            let mut v: Vec<_> = c
                .get_envs()
                .map(|(k, v)| {
                    let v = v.map(|v| v.to_string_lossy().into_owned());
                    (k.to_string_lossy().into_owned(), v)
                })
                .collect();
            v.sort();
            // The developer's own PATH: only that no entry is left relative.
            if let Some(i) = v.iter().position(|(k, _)| k == "PATH") {
                let path = v.remove(i).1.unwrap();
                assert!(std::env::split_paths(&path).all(|d| if given {
                    d.is_absolute()
                } else {
                    !d.as_os_str().is_empty()
                }));
            }
            v
        };
        let dir = |p: &Path| Some(p.display().to_string());
        let home = dir(&tmp);
        for tool in [&CLAUDE, &CODEX, &GEMINI] {
            let mut base = vec![
                ("CODEX_HOME".to_string(), None),
                ("HOME".into(), home.clone()),
            ];
            if cfg!(windows) {
                base.push(("USERPROFILE".into(), home.clone()));
            }
            assert_eq!(envs(tool, false), base, "{} without --home", tool.id);
            let (var, sub) = tool.home_var;
            let own = if cfg!(windows) {
                dir(&tmp.join(sub))
            } else {
                None
            };
            base.retain(|(k, _)| k != var);
            base.push((var.to_string(), own));
            base.sort();
            assert_eq!(envs(tool, true), base, "{} with --home", tool.id);
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A file that changes while the checklist is open is not written over on
    /// the answer to an older question: the first Enter writes nothing, shows
    /// the row as it is now, unchecked, and asks again (D326).
    #[test]
    fn enter_writes_nothing_when_a_checked_item_changed_under_the_screen() {
        let ctx = Ctx::new(crate::theme::load("mono", None), crate::theme::Caps::PLAIN);
        let dir = std::env::temp_dir().join(format!("tasqx-setup-stale-{}", std::process::id()));
        let item = |base: &str| ITEMS.iter().find(|i| i.name == base).unwrap();
        let (workflow, retro) = (item("tasqx-workflow"), item("retro"));
        // Shown as missing, or as current and checked by hand.
        for shown in [Status::NotInstalled, Status::Current] {
            for again in [false, true] {
                let _ = std::fs::remove_dir_all(&dir);
                let home = Home {
                    dir: dir.clone(),
                    given: true,
                };
                let rows = [(workflow, shown), (retro, Status::NotInstalled)]
                    .map(|(i, s)| (i, s, String::new()));
                let mut app = tui::setup::App::new(rows.into(), "~".into());
                app.rows[0].ticked = true;
                app.cursor = 1;
                let mine = skill_path(&dir, workflow);
                std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
                std::fs::write(&mine, "my own\n").unwrap();

                let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
                let mut input = Script::new().key(Duration::ZERO, KeyCode::Enter);
                input = if again {
                    input.key(Duration::ZERO, KeyCode::Enter)
                } else {
                    input.ch('q')
                };
                let go = setup_loop(&mut term, &mut input, &mut app, &ctx, &home).unwrap();
                assert_eq!(input.remaining(), 0, "the first Enter installed");
                assert_eq!(go, again);
                assert!(!skill_path(&dir, retro).exists(), "wrote before asking");
                assert_eq!(app.rows[0].status, Status::Differs);
                assert!(!app.rows[0].ticked, "checked by default to be replaced");
                assert_eq!(app.cursor, 0, "the cursor is on what changed");
                finish(&ctx, &home, &app, go).unwrap();
                assert_eq!(std::fs::read_to_string(&mine).unwrap(), "my own\n");
                assert_eq!(status(retro, &home) == Status::Current, again);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same between the answer and the write, while an earlier item is
    /// still being installed: the item is left alone and said to be.
    #[test]
    fn an_item_that_changes_after_the_answer_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("tasqx-setup-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = Home {
            dir: dir.clone(),
            given: true,
        };
        let retro = ITEMS.iter().find(|i| i.name == "retro").unwrap();
        let mine = skill_path(&dir, retro);
        std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
        std::fs::write(&mine, "my own\n").unwrap();
        for shown in [Status::NotInstalled, Status::Current] {
            let o = install(retro, &home, Consent::Shown(shown));
            assert!(o.failed && o.said.contains("`differs`"), "{}", o.said);
            assert_eq!(std::fs::read_to_string(&mine).unwrap(), "my own\n");
        }
        assert!(!install(retro, &home, Consent::Shown(Status::Differs)).failed);
        assert_eq!(status(retro, &home), Status::Current);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An entry relative to a drive's own current directory (`C:tools`) is
    /// still relative after a plain join.
    #[cfg(windows)]
    #[test]
    fn a_drive_relative_entry_is_made_absolute() {
        let here = std::env::current_dir().unwrap();
        let drive = here.to_str().unwrap()[..2].to_string();
        let path = format!("{drive}runtime;;plain;");
        assert_eq!(
            child_path(OsStr::new(&path), true).unwrap(),
            Some(std::env::join_paths([here.join("runtime"), here.join("plain")]).unwrap())
        );
    }

    /// Where the tool stays in the directory setup was started in, only an
    /// empty entry goes, and a `PATH` without one is not set again.
    #[test]
    fn without_home_only_an_empty_path_entry_is_left_out() {
        let path = |dirs: &[&str]| std::env::join_paths(dirs).unwrap();
        assert_eq!(
            child_path(&path(&["plain", "", "two", ""]), false).unwrap(),
            Some(path(&["plain", "two"]))
        );
        assert_eq!(child_path(&path(&["plain", "two"]), false).unwrap(), None);
    }

    /// Which override of its home a client follows: Claude Code's and Gemini's
    /// own, when `--home` does not outrank it. Setup takes `CODEX_HOME` from the
    /// Codex it runs, so that one is not followed.
    #[test]
    fn the_config_read_is_the_one_the_client_will_use() {
        let home = |given| Home {
            dir: "home".into(),
            given,
        };
        let at = |tool, given, own: &str| config_in(tool, &home(given), Some(own.into()));
        let dir = |d: &str, file: &[&str]| file.iter().fold(PathBuf::from(d), |p, f| p.join(f));
        let claude = [".claude.json"];
        let gemini = [".gemini", "settings.json"];
        let codex = [".codex", "config.toml"];
        assert_eq!(at(&CLAUDE, false, "own"), dir("own", &claude));
        assert_eq!(at(&GEMINI, false, "own"), dir("own", &gemini));
        assert_eq!(at(&CODEX, false, "own"), dir("home", &codex));
        for (tool, file) in [(&CLAUDE, &claude[..]), (&GEMINI, &gemini), (&CODEX, &codex)] {
            assert_eq!(at(tool, true, "own"), dir("home", file));
            assert_eq!(at(tool, false, ""), dir("home", file));
            assert_eq!(config_in(tool, &home(false), None), dir("home", file));
        }
    }

    /// The registration is looked for again while it is not there, for two
    /// seconds at most, and one that is there at once is not waited for.
    #[test]
    fn a_registration_is_waited_for_no_longer_than_it_takes() {
        let ours = || Ok(Some(json!({ "command": "tasqx", "args": SERVE })));
        let looks = |arrives: usize| {
            let (mut n, mut waited) = (0, Duration::ZERO);
            let got = settled(
                || {
                    n += 1;
                    match n > arrives {
                        true => ours(),
                        false => Ok(None),
                    }
                },
                |d| waited += d,
            );
            (got, waited)
        };
        assert_eq!(looks(0), (ours(), Duration::ZERO));
        let (got, waited) = looks(5);
        assert_eq!(got, ours());
        assert!(waited < Duration::from_secs(1), "{waited:?}");
        assert_eq!(looks(usize::MAX), (Ok(None), Duration::from_secs(2)));
        // One that is there and cannot be read yet, or is still the old one.
        for first in [
            Err("half".to_string()),
            Ok(Some(json!({ "command": "old" }))),
        ] {
            let mut left = vec![ours(), first];
            assert_eq!(settled(|| left.pop().unwrap(), |_| ()), ours());
        }
    }

    /// Gemini's settings may carry comments, and a string in them may look
    /// like one.
    #[test]
    fn comments_go_and_strings_stay() {
        for (text, want) in [
            (
                r#"{"a": "http://x/*y*/", // no
                "b": /* "c": */ 1}"#,
                Some(json!({"a": "http://x/*y*/", "b": 1})),
            ),
            (r#"{"q": "\"//\\"} // é"#, Some(json!({"q": "\"//\\"}))),
            (r#"{"a": 1} /* open"#, None),
            (r#"{"a": "open // "#, None),
        ] {
            let got = serde_json::from_str::<Value>(&without_comments(text)).ok();
            assert_eq!(got, want, "{text}");
        }
    }

    /// Not a test of anything: the program the shim below runs. It writes the
    /// arguments after `--` to the file `TASQX_TEST_ARGV` names, NUL-separated.
    #[cfg(windows)]
    #[test]
    fn write_the_argv_a_shim_was_given() {
        let Some(to) = std::env::var_os("TASQX_TEST_ARGV") else {
            return;
        };
        let argv: Vec<String> = std::env::args().skip_while(|a| a != "--").skip(1).collect();
        std::fs::write(to, argv.join("\0")).unwrap();
    }

    /// Task #157 (D326): what a shim hands on is what setup passed, whatever
    /// `cmd.exe` would make of it, from a directory whose own name holds a
    /// space, an ampersand and a percent sign; with `--home` and without.
    #[cfg(windows)]
    #[test]
    fn a_shim_passes_every_argument_on_unchanged() {
        let argv = [
            "mcp",
            "two words",
            r#"say "hi""#,
            "100%",
            "%PATH%",
            "%~dp0",
            "a&b",
            r#""&echo injected&""#,
            "a|b<c>d",
            "^caret^",
            "bang!PATH!",
            "(paren)",
            r"C:\Program Files\x\",
            "",
            "--scope",
        ];
        let tmp = std::env::temp_dir().join(format!("tasqx-shim-{}", std::process::id()));
        let bin = tmp.join("npm & 100% tools");
        std::fs::create_dir_all(&bin).unwrap();
        let me = std::env::current_exe().unwrap();
        std::fs::write(
            bin.join("codex.cmd"),
            format!(
                "@echo off\r\nset \"TASQX_TEST_ARGV=%~dp0argv.txt\"\r\n\"{}\" --exact \
                 setup::tests::write_the_argv_a_shim_was_given -- %*\r\n",
                me.display()
            ),
        )
        .unwrap();
        for given in [true, false] {
            let home = Home {
                dir: tmp.join("home"),
                given,
            };
            let found = find_in("codex", bin.as_os_str());
            let shim = program(&CODEX, &home, found).unwrap();
            assert_eq!(shim, bin.join("codex.cmd"), "given {given}");
            let out = command(&CODEX, &home, &shim)
                .unwrap()
                .args(argv)
                .output()
                .unwrap();
            assert!(out.status.success(), "given {given}: {out:?}");
            let got = std::fs::read_to_string(bin.join("argv.txt")).unwrap();
            assert_eq!(got.split('\0').collect::<Vec<_>>(), argv, "given {given}");
            std::fs::remove_file(bin.join("argv.txt")).unwrap();
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A shim's bare `node` is looked up on `PATH`, not in the directory setup
    /// was started in, where a project can hold a file by that name.
    #[cfg(windows)]
    #[test]
    fn a_shim_does_not_run_a_program_from_the_current_directory() {
        let tmp = std::env::temp_dir().join(format!("tasqx-planted-{}", std::process::id()));
        let project = tmp.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let shim = tmp.join("codex.cmd");
        std::fs::write(&shim, "@\"tasqx-planted\" %*\r\n").unwrap();
        std::fs::write(
            project.join("tasqx-planted.cmd"),
            "@echo ran > \"%~dp0ran.txt\"\r\n",
        )
        .unwrap();
        let home = Home {
            dir: tmp.join("home"),
            given: false,
        };
        let mut c = command(&CODEX, &home, &shim).unwrap();
        // Said by setup, not inherited: some agent hosts export it already.
        assert!(
            c.get_envs()
                .any(|(k, v)| k == "NoDefaultCurrentDirectoryInExePath" && v.is_some()),
            "{c:?}"
        );
        let out = c.current_dir(&project).output().unwrap();
        assert!(!project.join("ran.txt").exists(), "{out:?}");
        assert!(!out.status.success(), "{out:?}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Task #79: Enter installs exactly what is checked, and every way out of
    /// the screen leaves the home as it was, checks changed or not.
    #[test]
    fn enter_installs_what_is_checked_and_leaving_writes_nothing() {
        let ctx = Ctx::new(crate::theme::load("mono", None), crate::theme::Caps::PLAIN);
        let skills = || {
            ITEMS
                .iter()
                .filter(|i| i.tool.id == "claude" && i.skill.is_some())
        };
        for (n, last) in [KeyCode::Enter, KeyCode::Char('q'), KeyCode::Esc]
            .into_iter()
            .enumerate()
        {
            let dir =
                std::env::temp_dir().join(format!("tasqx-setup-screen-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let home = Home {
                dir: dir.clone(),
                given: true,
            };
            let rows = skills()
                .map(|i| (i, status(i, &home), String::new()))
                .collect();
            let mut app = tui::setup::App::new(rows, "~".into());
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            // Uncheck the first, look around, then leave.
            let mut input = Script::new().ch(' ').ch('j').key(Duration::ZERO, last);
            let go = setup_loop(&mut term, &mut input, &mut app, &ctx, &home).unwrap();
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "wrote early");
            finish(&ctx, &home, &app, go).unwrap();
            let installed: Vec<&str> = skills()
                .filter(|i| status(i, &home) == Status::Current)
                .map(|i| i.name)
                .collect();
            if last == KeyCode::Enter {
                assert_eq!(installed, ["retro"]);
            } else {
                assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "{last:?}");
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Review round 1: under the floor the checklist shows only the warning,
    /// and Enter there installed the rows nobody could see. Every key but the
    /// way out does nothing until the window is big enough again.
    #[test]
    fn under_the_floor_enter_installs_nothing() {
        let mut app = tui::setup::App::new(
            vec![(&ITEMS[0], Status::NotInstalled, String::new())],
            "~".into(),
        );
        let home = Home {
            dir: std::env::temp_dir().join("tasqx-setup-floor"),
            given: true,
        };
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
        let mut input = Script::new().key(Duration::ZERO, KeyCode::Enter).ch('q');
        let go = setup_loop(&mut term, &mut input, &mut app, &ctx, &home).unwrap();
        assert!(!go, "a hidden Enter installed");
        assert_eq!(input.remaining(), 0);
    }
}
