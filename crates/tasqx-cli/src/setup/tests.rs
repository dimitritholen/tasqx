#[cfg(windows)]
use std::ffi::OsStr;
use std::time::Duration;

use serde_json::Value;

use super::agent_tools::*;
use super::child_process::*;
use super::install::*;
use super::mcp_config::*;
use super::register::*;
use super::screen::*;
use super::status::*;
use super::tables::*;
use super::*;
#[cfg(windows)]
use crate::agent_cli::find_in;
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
            let rows = [(workflow, shown.clone()), (retro, Status::NotInstalled)]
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

/// What a shim must hand on as it got it. The one with `echo` starts a second
/// command when `cmd.exe` reads it as its own.
#[cfg(windows)]
const ARGV: [&str; 15] = [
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

/// Starts `codex.cmd` in `bin` as setup does, with [`ARGV`], and gives back
/// what the program behind it was given.
#[cfg(windows)]
fn through_shim(bin: &Path, home: &Home) -> Vec<String> {
    std::fs::create_dir_all(bin).unwrap();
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
    let shim = program(&CODEX, home, find_in("codex", bin.as_os_str())).unwrap();
    assert_eq!(shim, bin.join("codex.cmd"));
    let mut c = command(&CODEX, home, &shim).unwrap();
    let out = c.args(ARGV).output().unwrap();
    assert!(out.status.success(), "{}: {out:?}", bin.display());
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("injected"),
        "a second command ran: {out:?}"
    );
    let got = std::fs::read_to_string(bin.join("argv.txt")).unwrap();
    std::fs::remove_file(bin.join("argv.txt")).unwrap();
    got.split('\0').map(str::to_string).collect()
}

/// Task #157 (D326): what a shim hands on is what setup passed, whatever
/// `cmd.exe` would make of it, from a folder whose name holds a space and an
/// ampersand; with `--home` and without.
#[cfg(windows)]
#[test]
fn a_shim_passes_every_argument_on_unchanged() {
    let tmp = std::env::temp_dir().join(format!("tasqx-shim-{}", std::process::id()));
    for given in [true, false] {
        let home = Home {
            dir: tmp.join("home"),
            given,
        };
        let got = through_shim(&tmp.join("npm & tools"), &home);
        assert_eq!(got, ARGV, "given {given}");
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

/// A state is read once, and why a config could not be read comes with it. The
/// file is mended before the row and the refusal are written, as Windows did
/// for a home on a network: one lookup failed and the next found no file, so a
/// second read had no reason to give (task #211).
#[test]
fn an_unreadable_config_says_why_when_a_second_read_would_not() {
    let dir = std::env::temp_dir().join(format!("tasqx-setup-why-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = Home {
        dir: dir.clone(),
        given: true,
    };
    let ctx = Ctx::new(crate::theme::load("mono", None), crate::theme::Caps::PLAIN);
    for item in ITEMS.iter().filter(|i| i.skill.is_none()) {
        let file = target(item, &home);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{ not a config").unwrap();
        let found = [(item, status(item, &home))];
        std::fs::remove_file(&file).unwrap();
        let why = format!("{} cannot be read: ", file.display());
        let table = items_table(&ctx, &found);
        let [(_, st)] = found;
        let said = act(item, &home, st, true).said;
        let silent: Vec<&String> = [&table, &said]
            .into_iter()
            .filter(|text| !text.contains(&why))
            .collect();
        assert!(silent.is_empty(), "no reason in: {silent:#?}");
        assert!(!file.exists(), "{}: started the client", item.name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
