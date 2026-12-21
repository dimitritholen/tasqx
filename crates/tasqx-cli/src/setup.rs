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

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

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
    config: Config::Json(".gemini/settings.json"),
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
/// there is, whose launch says what is wrong.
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
            std::env::split_paths(path)
                .map(move |d| d.join(name))
                .filter(|f| f.is_file())
        })
    };
    files().find(|f| executable(f)).or_else(|| files().next())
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
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NotInstalled => "not installed",
            Status::Installed => "installed",
            Status::Current => "current",
            Status::Differs => "differs",
        }
    }

    /// Whether the reader has something to act on in this state.
    pub fn wants_attention(self) -> bool {
        matches!(self, Status::NotInstalled | Status::Differs)
    }
}

fn skill_path(home: &Path, item: &Item) -> PathBuf {
    home.join(item.tool.dir)
        .join("skills")
        .join(item.base)
        .join("SKILL.md")
}

/// The `tasqx` entry among the tool's user-level MCP servers, whatever the
/// file format.
fn mcp_entry(tool: &Tool, home: &Path) -> Option<Value> {
    match tool.config {
        Config::Json(f) => {
            serde_json::from_str::<Value>(&std::fs::read_to_string(home.join(f)).ok()?)
                .ok()?
                .get("mcpServers")?
                .get("tasqx")
                .cloned()
        }
        Config::Toml(f) => {
            let doc: toml_edit::DocumentMut =
                std::fs::read_to_string(home.join(f)).ok()?.parse().ok()?;
            let e = doc.get("mcp_servers")?.get("tasqx")?;
            // Only the two keys `is_ours` reads; tasqx's one TOML parser
            // (D229) carries no serde. A non-string `args` element stays
            // unequal to `SERVE`, as it was through serde.
            let mut m = serde_json::Map::new();
            if let Some(c) = e.get("command").and_then(|c| c.as_str()) {
                m.insert("command".into(), c.into());
            }
            if let Some(a) = e.get("args").and_then(|a| a.as_array()) {
                let args = a
                    .iter()
                    .map(|x| x.as_str().map_or(Value::Null, Value::from));
                m.insert("args".into(), args.collect());
            }
            Some(Value::Object(m))
        }
    }
}

pub fn status(item: &Item, home: &Path) -> Status {
    match item.skill {
        None => {
            match mcp_entry(item.tool, home) {
                None => Status::NotInstalled,
                Some(e) if is_ours(&e) => Status::Installed,
                // A read-only or hand-made registration is kept, not trusted.
                Some(_) => Status::Differs,
            }
        }
        Some(body) => match std::fs::read(skill_path(home, item)) {
            Ok(bytes) if bytes == body.as_bytes() => Status::Current,
            Ok(_) => Status::Differs,
            // A dangling symlink is the user's own link, not an absent file.
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && !std::fs::symlink_metadata(skill_path(home, item))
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
fn program(tool: &Tool, home: &Home, found: Option<PathBuf>) -> Result<PathBuf, String> {
    if !home.given && !found.as_deref().is_some_and(is_shim) {
        return Ok(tool.bin.into());
    }
    let found = found.ok_or_else(|| format!("failed: `{}` is not on PATH", tool.bin))?;
    std::path::absolute(&found).map_err(|e| format!("failed: {}: {e}", found.display()))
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
        // A launcher finds its interpreter on PATH, so a relative or empty
        // entry must go on naming what it does where setup was started.
        if let Some(path) = std::env::var_os("PATH") {
            let from = std::env::current_dir().map_err(|e| format!("failed: {e}"))?;
            let path =
                std::env::join_paths(std::env::split_paths(&path).map(|entry| from.join(entry)))
                    .map_err(|e| format!("failed: PATH: {e}"))?;
            c.env("PATH", path);
        }
        // Gemini migrates the settings of the directory it starts in, and
        // Codex loads a project config from there.
        c.current_dir(&dir);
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
        Ok(out) => Err(format!(
            "failed: `{} {} {}` exited {}: {}",
            tool.bin,
            argv[0],
            argv[1],
            out.status
                .code()
                .map_or("on a signal".into(), |c| c.to_string()),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(e) => Err(format!("failed: cannot run `{}`: {e}", tool.bin)),
    }
}

/// What installing one item did, as the word a result line prints.
struct Outcome {
    said: String,
    failed: bool,
}

fn install(item: &Item, home: &Home, force: bool) -> Outcome {
    let ok = |s: &str| Outcome {
        said: s.to_string(),
        failed: false,
    };
    let st = status(item, &home.dir);
    match (item.skill, st) {
        (_, Status::Current) => ok("already current"),
        (None, Status::Installed) => ok("already installed"),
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

/// `<tool> mcp add`, after `<tool> mcp remove` when `replace`; a failed remove
/// adds nothing.
fn register_mcp(tool: &Tool, home: &Home, replace: bool) -> Outcome {
    let steps: &[&[&str]] = if replace {
        &[tool.mcp_remove, tool.mcp_add]
    } else {
        &[tool.mcp_add]
    };
    for argv in steps {
        match cli(tool, home, argv) {
            Ok(()) => {}
            Err(said) => return Outcome { said, failed: true },
        }
    }
    Outcome {
        said: if replace { "updated" } else { "installed" }.to_string(),
        failed: false,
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

fn list(ctx: &Ctx, home: &Path, items: &[&Item]) -> (Value, String) {
    let found: Vec<(&Item, Status)> = items.iter().map(|i| (*i, status(i, home))).collect();
    let name_w = found
        .iter()
        .map(|(i, _)| render::width(i.name))
        .max()
        .unwrap_or(0)
        + 2;
    let status_w = render::width("not installed") + 2;
    let mut out = tools_table(ctx, home, items);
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
        out.push_str(&ctx.paint("muted", item.what));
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
        "home": home.display().to_string(),
        "tools": tools,
        "items": found.iter().map(|(i, s)| json!({ "name": i.name, "status": s.label() })).collect::<Vec<_>>(),
    });
    // Nothing on offer: no empty tables, `run` adds the install hint.
    (json, if items.is_empty() { String::new() } else { out })
}

fn apply(ctx: &Ctx, home: &Home, chosen: &[(&Item, bool)]) -> crate::CmdOutcome {
    let mut cells = Vec::new();
    let mut doc = Vec::new();
    let mut failed = false;
    for (item, force) in chosen {
        let o = install(item, home, *force);
        failed |= o.failed;
        doc.push(
            json!({ "name": item.name, "outcome": o.said, "status": status(item, &home.dir).label() }),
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
        let chosen: Vec<(&Item, bool)> = items.iter().map(|i| (*i, a.force)).collect();
        apply(ctx, &home, &chosen)?
    } else if a.list || a.json || items.is_empty() || !tui::is_interactive(&ctx.caps) {
        list(ctx, &home.dir, &items)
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

/// The checklist's keys until the reader installs (`true`) or leaves.
fn setup_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    app: &mut tui::setup::App,
    ctx: &Ctx,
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
            Some(tui::setup::Action::Install) => return Ok(true),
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
    let rows = items.iter().map(|i| (*i, status(i, &home.dir))).collect();
    let mut app = tui::setup::App::new(rows, at);
    let go = tui::with_terminal(|term| setup_loop(term, &mut tui::Crossterm, &mut app, ctx))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?;
    finish(ctx, home, &app, go)
}

/// What the screen's answer does, once it has closed: `go` installs what is
/// checked, and anything else writes nothing.
fn finish(ctx: &Ctx, home: &Home, app: &tui::setup::App, go: bool) -> crate::CmdOutcome {
    if !go {
        return Ok((json!({ "items": [] }), String::new()));
    }
    // A tick is the consent `--force` gives on the command line.
    let chosen: Vec<(&Item, bool)> = app.ticked().map(|i| (i, true)).collect();
    apply(ctx, home, &chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode;
    use std::time::Duration;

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
                assert!(given && std::env::split_paths(&path).all(|d| d.is_absolute()));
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
            let rows = skills().map(|i| (i, status(i, &dir))).collect();
            let mut app = tui::setup::App::new(rows, "~".into());
            let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
            // Uncheck the first, look around, then leave.
            let mut input = Script::new().ch(' ').ch('j').key(Duration::ZERO, last);
            let go = setup_loop(&mut term, &mut input, &mut app, &ctx).unwrap();
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "wrote early");
            finish(&ctx, &home, &app, go).unwrap();
            let installed: Vec<&str> = skills()
                .filter(|i| status(i, &dir) == Status::Current)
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
        let mut app = tui::setup::App::new(vec![(&ITEMS[0], Status::NotInstalled)], "~".into());
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
        let mut input = Script::new().key(Duration::ZERO, KeyCode::Enter).ch('q');
        let go = setup_loop(&mut term, &mut input, &mut app, &ctx).unwrap();
        assert!(!go, "a hidden Enter installed");
        assert_eq!(input.remaining(), 0);
    }
}
