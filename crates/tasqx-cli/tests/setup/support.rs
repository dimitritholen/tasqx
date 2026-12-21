//! `tasqx setup` in a scratch directory, and the stand-ins for the clients it
//! calls.

use crate::common;
use crate::common::scratch;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The variables that move a tool's config past `HOME`.
const OVERRIDES: [&str; 3] = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_CLI_HOME"];

/// The binary with its store and config inside `dir` and none of `OVERRIDES`
/// inherited: an agent host exports them for its own sessions, and a fake CLI
/// that follows one would write that host's real config.
pub(super) fn setup_bin(dir: &Path) -> Command {
    std::fs::create_dir_all(dir.join("nopath")).unwrap();
    stub_claude(&dir.join("nopath"));
    let mut c = common::bin(&dir.join("cfg"), &dir.join("tasks.db"));
    for var in OVERRIDES {
        c.env_remove(var);
    }
    c.env("PATH", dir.join("nopath")).arg("setup");
    c
}

/// `setup_bin` with `--home <dir>/home`.
pub(super) fn bin(dir: &Path) -> Command {
    let mut c = setup_bin(dir);
    c.arg("--home").arg(dir.join("home"));
    c
}

/// A `claude` that does nothing, so the tool counts as on PATH. On Windows
/// `on_path` only asks whether a `claude.exe` file exists, and no case that
/// runs there spawns it, so an empty file stands in.
fn stub_claude(bin_dir: &Path) {
    #[cfg(unix)]
    {
        let f = bin_dir.join("claude");
        if !f.exists() {
            write_script(&f, "#!/bin/sh\nexit 0\n");
        }
    }
    #[cfg(windows)]
    std::fs::write(bin_dir.join("claude.exe"), b"").unwrap();
}

/// Write an executable script from a child `sh`, so this multi-threaded test
/// binary never holds a write fd on it: a sibling test's forked child would
/// inherit that fd, and running the script meanwhile fails with ETXTBSY.
#[cfg(unix)]
pub(super) fn write_script(path: &Path, text: &str) {
    let ok = Command::new("sh")
        .args([
            "-c",
            "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(text)
        .status()
        .unwrap()
        .success();
    assert!(ok, "cannot write {}", path.display());
}

pub(super) fn run(c: &mut Command) -> (i32, String, String) {
    let out: Output = c.output().expect("run tasqx setup");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

pub(super) fn skill_path(dir: &Path, name: &str) -> PathBuf {
    dir.join("home/.claude/skills").join(name).join("SKILL.md")
}

pub(super) fn repo_skill(name: &str) -> Vec<u8> {
    std::fs::read(root().join(".claude/skills").join(name).join("SKILL.md"))
        .expect("the repo's skill file")
}

/// The line of `text` naming `item`, for asserting what one row says.
pub(super) fn row<'a>(text: &'a str, item: &str) -> &'a str {
    text.lines()
        .find(|l| l.split_whitespace().next() == Some(item))
        .unwrap_or_else(|| panic!("no row for {item} in:\n{text}"))
}

/// A PATH holding only fake CLIs. Each call to `name` appends its argv, space
/// joined, as one line of `<name>-calls.txt` and its working directory as one of
/// `<name>-cwd.txt`, and writes the `$HOME` it saw to `<name>-home.txt`, then
/// runs the shell line `then`. Unless that exits, `mcp add` and `mcp remove`
/// rewrite the tool's own config, never one outside `dir`. `dir` counts in both
/// its spellings: where the temp directory is behind a link, as macOS's `/var`
/// is, a tool given a path relative to its own directory sees the resolved one.
#[cfg(unix)]
pub(super) fn fake_cli(dir: &Path, name: &str, then: &str) -> (PathBuf, PathBuf, PathBuf) {
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    stub_claude(&bin_dir);
    let calls = dir.join(format!("{name}-calls.txt"));
    let home = dir.join(format!("{name}-home.txt"));
    let script = bin_dir.join(name);
    let file = match name {
        "claude" => "${CLAUDE_CONFIG_DIR:-$HOME}/.claude.json",
        "codex" => "${CODEX_HOME:-$HOME/.codex}/config.toml",
        _ => "${GEMINI_CLI_HOME:-$HOME}/.gemini/settings.json",
    };
    let added = if name == "codex" {
        "[mcp_servers.tasqx]\ncommand = \"tasqx\"\nargs = [\"mcp\", \"serve\", \"--scope\", \"write\"]"
    } else {
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#
    };
    let removed = if name == "codex" { "" } else { "{}" };
    write_script(
        &script,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\npwd -P >> '{}'\nprintf '%s' \"$HOME\" > '{}'\n{then}\n\
             f=\"{file}\"\ncase \"$f\" in '{}'/*|'{}'/*) ;; *) echo \"outside the scratch: $f\" >&2; exit 3;; esac\n\
             /bin/mkdir -p \"${{f%/*}}\"\n\
             if [ \"$2\" = add ]; then printf '%s\\n' '{added}' > \"$f\"; else printf '%s\\n' '{removed}' > \"$f\"; fi\n",
            calls.display(),
            dir.join(format!("{name}-cwd.txt")).display(),
            home.display(),
            dir.display(),
            dir.canonicalize().unwrap().display()
        ),
    );
    (bin_dir, calls, home)
}

/// The fakes' own guard: a config outside the scratch is refused and not
/// written, and one inside is written, under either spelling of both.
#[cfg(unix)]
#[test]
fn a_fake_client_writes_nothing_outside_its_scratch() {
    let dir = scratch("guard");
    let other = scratch("guardother");
    for name in ["claude", "codex", "gemini"] {
        let (bin_dir, ..) = fake_cli(&dir, name, "");
        let add = |home: &Path| {
            let mut c = Command::new(bin_dir.join(name));
            for var in OVERRIDES {
                c.env_remove(var);
            }
            run(c.args(["mcp", "add"]).env("HOME", home))
        };
        for home in [other.clone(), other.canonicalize().unwrap()] {
            let (code, _, err) = add(&home);
            assert_eq!(code, 3, "{name}: {err}");
            assert!(err.contains("outside the scratch"), "{err}");
        }
        for home in [dir.clone(), dir.canonicalize().unwrap()] {
            let (code, _, err) = add(&home);
            assert_eq!(code, 0, "{name}: {err}");
        }
    }
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
}

/// Every call to `name` ran inside `<dir>/home`, not where setup was started.
pub(super) fn ran_in_home(dir: &Path, name: &str, calls: usize) {
    let seen = std::fs::read_to_string(dir.join(format!("{name}-cwd.txt"))).unwrap();
    let at: Vec<PathBuf> = seen
        .lines()
        .map(|l| Path::new(l).canonicalize().unwrap())
        .collect();
    assert_eq!(
        at,
        vec![dir.join("home").canonicalize().unwrap(); calls],
        "{name}"
    );
}

#[cfg(unix)]
pub(super) fn fake_claude(dir: &Path, then: &str) -> (PathBuf, PathBuf, PathBuf) {
    fake_cli(dir, "claude", then)
}

/// Where a fake CLI on Windows writes, each by the real tool's own rule:
/// Codex follows `CODEX_HOME` (which must exist) and otherwise the known
/// folder, never `USERPROFILE`; Claude Code follows `CLAUDE_CONFIG_DIR` and
/// Gemini `GEMINI_CLI_HOME`, else `USERPROFILE`. `<dir>/real` stands in for
/// the known folder. Gemini also rewrites the settings of the directory it is
/// started in, as its migration of deprecated keys does. Each call appends its
/// argv to `<dir>/<name>-calls.txt` and its directory to `<dir>/<name>-cwd.txt`.
#[cfg(windows)]
const FAKE_CLI_RS: &str = r##"
use std::{env, fs, io::Write, path::PathBuf, process::exit};
fn main() {
    // Resolved: a relative PATH entry leaves a `..` in it.
    let exe = std::path::absolute(env::current_exe().unwrap()).unwrap();
    // A shim runs this as `node` and says which client it stands for.
    let name = env::var("TASQX_FAKE_CLI")
        .unwrap_or_else(|_| exe.file_stem().unwrap().to_str().unwrap().to_string());
    let dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
    let args: Vec<String> = env::args().skip(1).collect();
    let cwd = env::current_dir().unwrap();
    for (file, line) in [("calls", args.join(" ")), ("cwd", cwd.display().to_string())] {
        let mut f = fs::OpenOptions::new().create(true).append(true)
            .open(dir.join(format!("{name}-{file}.txt"))).unwrap();
        writeln!(f, "{line}").unwrap();
    }
    let var = |k: &str| {
        let v = env::var_os(k).map(PathBuf::from);
        if v.as_ref().is_some_and(|v| !v.is_absolute()) {
            eprintln!("{k} is relative: {v:?}");
            exit(4)
        }
        v
    };
    let workspace = cwd.join(".gemini/settings.json");
    if name == "gemini" && workspace.is_file() && workspace.starts_with(&dir) {
        fs::write(workspace, "{}").unwrap();
    }
    let profile = || var("USERPROFILE").unwrap();
    let file = match name.as_str() {
        "codex" => match var("CODEX_HOME") {
            Some(h) if !h.is_dir() => { eprintln!("CODEX_HOME {h:?} does not exist"); exit(1) }
            Some(h) => h.join("config.toml"),
            None => dir.join("real/.codex/config.toml"),
        },
        "claude" => var("CLAUDE_CONFIG_DIR").unwrap_or_else(profile).join(".claude.json"),
        _ => var("GEMINI_CLI_HOME").unwrap_or_else(profile).join(".gemini/settings.json"),
    };
    let text = match (args[1].as_str(), name.as_str()) {
        ("remove", _) => "",
        (_, "codex") => "[mcp_servers.tasqx]\ncommand = \"tasqx\"\nargs = [\"mcp\", \"serve\", \"--scope\", \"write\"]\n",
        _ => r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#,
    };
    // Whatever setup passes on, a fake never writes outside its scratch.
    let file = std::path::absolute(file).unwrap();
    if !file.starts_with(&dir) { eprintln!("outside the scratch: {file:?}"); exit(3) }
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}
"##;

/// A PATH holding only [`FAKE_CLI_RS`], once under each tool's name: `on_path`
/// and `Command` both want a real `.exe` here, so a script cannot stand in.
#[cfg(windows)]
pub(super) fn fake_exes(dir: &Path) -> PathBuf {
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    for name in ["claude", "codex", "gemini"] {
        std::fs::write(bin_dir.join(format!("{name}.exe")), fake_exe()).unwrap();
    }
    bin_dir
}

/// The clients as `npm install -g` leaves them on Windows (task #157): a
/// `.cmd` per tool in `<dir>/npm global`, in npm's own text, that runs a `node`
/// found on `PATH`. That `node`, in `<dir>/runtime`, is [`FAKE_CLI_RS`]. Beside
/// each `.cmd` lies the extensionless script npm writes for a Unix shell.
/// Returns a `PATH` whose `runtime` entry is relative to `dir`.
#[cfg(windows)]
pub(super) fn npm_shims(dir: &Path) -> std::ffi::OsString {
    let npm = dir.join("npm global");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&npm).unwrap();
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("node.exe"), fake_exe()).unwrap();
    for name in ["claude", "codex", "gemini"] {
        let shim = format!(
            r#"@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0
SET "TASQX_FAKE_CLI={name}"

IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

"%_prog%"  %*
"#
        );
        std::fs::write(npm.join(format!("{name}.cmd")), shim.replace('\n', "\r\n")).unwrap();
        std::fs::write(npm.join(name), "#!/bin/sh\nexit 9\n").unwrap();
    }
    std::env::join_paths([npm, PathBuf::from("runtime")]).unwrap()
}

/// [`FAKE_CLI_RS`], compiled once.
#[cfg(windows)]
fn fake_exe() -> &'static [u8] {
    static BUILT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BUILT.get_or_init(|| {
        let at = scratch("fakecli");
        std::fs::write(at.join("fake.rs"), FAKE_CLI_RS).unwrap();
        // The rustc beside the cargo that runs this test, else the one on PATH.
        let rustc = std::env::var_os("CARGO")
            .map(|c| Path::new(&c).with_file_name("rustc.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| "rustc".into());
        let out = Command::new(rustc)
            .args(["--edition", "2021", "-o", "fake.exe", "fake.rs"])
            .current_dir(&at)
            .output()
            .expect("run rustc");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read(at.join("fake.exe")).unwrap()
    })
}

/// `p` with one kind of separator, as `cmd.exe`'s own commands want it.
pub(super) fn native(p: &Path) -> String {
    p.components().collect::<PathBuf>().display().to_string()
}

/// The three fakes that register as the tools do, as a `PATH`.
pub(super) fn all_clients(dir: &Path) -> std::ffi::OsString {
    #[cfg(windows)]
    return fake_exes(dir).into();
    #[cfg(unix)]
    {
        for name in ["claude", "codex", "gemini"] {
            fake_cli(dir, name, "");
        }
        dir.join("bin").into()
    }
}

/// A Gemini that removes a registration and, asked to add one, exits 0
/// without writing it.
pub(super) fn quiet_client(dir: &Path, name: &str) -> std::ffi::OsString {
    client_script(
        dir,
        name,
        "if \"%2\"==\"remove\" >\"%GEMINI_CLI_HOME%\\.gemini\\settings.json\" echo {}\r\nexit /b 0",
        "[ \"$2\" = remove ] && echo '{}' > \"$HOME/.gemini/settings.json\"; exit 0",
    )
}

/// One whose `mcp <fails>` says why on stdout and exits 7, and whose other
/// half works.
pub(super) fn failing_client(dir: &Path, name: &str, fails: &str) -> std::ffi::OsString {
    client_script(
        dir,
        name,
        &format!(
            "if \"%2\"==\"{fails}\" (\r\necho missing dependency\r\nexit /b 7\r\n)\r\n\
             if \"%2\"==\"remove\" >\"%GEMINI_CLI_HOME%\\.gemini\\settings.json\" echo {{}}\r\nexit /b 0"
        ),
        &format!(
            "[ \"$2\" = {fails} ] && {{ echo missing dependency; exit 7; }}\n\
             [ \"$2\" = remove ] && echo '{{}}' > \"$HOME/.gemini/settings.json\"; exit 0"
        ),
    )
}

/// A client that is `batch` on Windows and `sh` elsewhere, alone on a `PATH`.
pub(super) fn client_script(dir: &Path, name: &str, batch: &str, sh: &str) -> std::ffi::OsString {
    let at = dir.join("scripted");
    std::fs::create_dir_all(&at).unwrap();
    #[cfg(windows)]
    {
        let _ = sh;
        std::fs::write(
            at.join(format!("{name}.cmd")),
            format!("@echo off\r\n{batch}\r\n"),
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        let _ = batch;
        write_script(&at.join(name), &format!("#!/bin/sh\n{sh}\n"));
    }
    at.into()
}
