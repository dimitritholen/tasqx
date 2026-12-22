//! A Codex that npm installed as `codex.cmd` (task #231). The shim runs
//! through `cmd.exe`, which passes no newline in an argument and reads `"`,
//! `%`, `!`, `&`, `|`, `<`, `>` and `^` as its own, so a task's title is a way
//! into a command line: the start context must reach Codex as it reaches a
//! `codex.exe`, byte for byte, and run nothing else on the way. One too long
//! for `cmd.exe` reaches it through the context file the short form names.

use crate::common;
use std::path::{Path, PathBuf};
use std::process::Output;

/// A stand-in Codex: writes its arguments, NUL-joined, to
/// `$TASQX_RECORD/<name>-<run>.argv`, a copy of the context file `work` names
/// to `<name>-<run>.context`, and that file's path to `<name>-<run>.where`,
/// all while it runs. `<name>` is the client a shim says it runs,
/// else its own.
const RECORDER_RS: &str = r#"
fn main() {
    let exe = std::env::current_exe().unwrap();
    let name = std::env::var("TASQX_FAKE_CLI")
        .unwrap_or_else(|_| exe.file_stem().unwrap().to_string_lossy().into_owned());
    let at = std::path::PathBuf::from(std::env::var_os("TASQX_RECORD").unwrap())
        .join(format!("{name}-{}", std::env::var("TASQX_RUN").unwrap()));
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::fs::write(at.with_extension("argv"), args.join("\0")).unwrap();
    let context = std::env::var("TASQX_WORK_CONTEXT").unwrap();
    std::fs::copy(&context, at.with_extension("context")).unwrap();
    std::fs::write(at.with_extension("where"), &context).unwrap();
}
"#;

struct Scratch {
    dir: PathBuf,
    db: PathBuf,
}

impl Scratch {
    /// A store, a `codex.exe` in `exe` and npm's `codex.cmd` in `npm`, both
    /// the recorder.
    fn new(tag: &str) -> Scratch {
        let (dir, db) = common::scratch_store(&format!("work-codex-{tag}"));
        let s = Scratch { dir, db };
        let recorder = common::compiled_exe(&format!("recorder-{tag}"), RECORDER_RS);
        for (sub, file) in [("exe", "codex.exe"), ("npm", "node.exe")] {
            std::fs::create_dir_all(s.dir.join(sub)).unwrap();
            std::fs::write(s.dir.join(sub).join(file), &recorder).unwrap();
        }
        std::fs::write(
            s.dir.join("npm").join("codex.cmd"),
            common::npm_shim("codex"),
        )
        .unwrap();
        s
    }

    /// Task #1, titled `title` as it is, through the JSON API: the CLI's
    /// `add` would read some words as fields.
    fn add(&self, title: &str) {
        self.api("task.add", serde_json::json!({ "title": title }));
    }

    /// `method` with `params` through `tasqx api`, which must succeed.
    fn api(&self, method: &str, params: serde_json::Value) {
        use std::io::Write;
        let mut api = common::bin(&self.dir, &self.db)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let call = serde_json::json!({
            "tasqx": "1", "id": "a", "method": method, "params": params,
        });
        let mut stdin = api.stdin.take().unwrap();
        stdin.write_all(call.to_string().as_bytes()).unwrap();
        drop(stdin);
        let out = api.wait_with_output().unwrap();
        let reply = String::from_utf8_lossy(&out.stdout);
        assert!(reply.contains("\"result\""), "{reply}");
    }

    /// The binary on this store, `--no-daemon`, with `path` as its `PATH` and
    /// a home, and a Codex home, of the test's own.
    fn run(&self, path: &str, run: &str, args: &[&str]) -> Output {
        common::bin(&self.dir, &self.db)
            .current_dir(&self.dir)
            .env("PATH", path)
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .env("CODEX_HOME", self.dir.join("codex-home"))
            .env("TASQX_RECORD", &self.dir)
            .env("TASQX_RUN", run)
            .env("TEMP", self.temp())
            .env("TMP", self.temp())
            .env_remove("TASQX_NOW")
            .env_remove("CLAUDE_CONFIG_DIR")
            .args(args)
            .output()
            .unwrap()
    }

    /// `tasqx work 1 --agent codex` with Codex found in `sub`: the arguments
    /// it was started with and the context `work` wrote for it, if it ran.
    fn work(&self, sub: &str) -> (Output, Option<(Vec<String>, String)>) {
        let (out, ran) = self.work_at(sub);
        (out, ran.map(|(argv, context, _)| (argv, context)))
    }

    /// [`Scratch::work`], with the path `TASQX_WORK_CONTEXT` named.
    fn work_at(&self, sub: &str) -> (Output, Option<(Vec<String>, String, String)>) {
        let path = self.dir.join(sub).display().to_string();
        let out = self.run(&path, sub, &["work", "1", "--agent", "codex"]);
        let read = |ext: &str| std::fs::read_to_string(self.dir.join(format!("codex-{sub}.{ext}")));
        let ran = read("argv").ok().map(|argv| {
            let argv = argv.split('\0').map(str::to_string).collect();
            let at = read("where").expect("the context path");
            (argv, read("context").expect("the context file"), at)
        });
        (out, ran)
    }

    /// The temp folder `work` writes the context file in: its path holds a
    /// space, an ampersand and a percent sign, which reach Codex in the
    /// pointer (D347).
    fn temp(&self) -> PathBuf {
        let temp = self.dir.join("tmp a&b %PATH% !x!");
        std::fs::create_dir_all(&temp).unwrap();
        temp
    }

    fn claimed(&self) -> bool {
        let out = self.run("", "show", &["--json", "show", "1"]);
        let task: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        !task["claimed_by"].is_null() || task["status"] != "pending"
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `argv` without the start context, which tells the task as it is at each
/// launch, and with the launch's own process id left out of the actor.
fn the_rest(argv: &[String]) -> Vec<String> {
    let actor = |a: &String| a.split("work:codex:").next().unwrap_or(a).to_string();
    argv.iter()
        .filter(|a| !a.starts_with("developer_instructions="))
        .map(actor)
        .collect()
}

/// The start context Codex was given, as Codex reads `-c`: TOML.
fn context(argv: &[String]) -> String {
    let value = argv
        .iter()
        .find_map(|a| a.strip_prefix("developer_instructions="))
        .unwrap_or_else(|| panic!("no developer_instructions in {argv:?}"));
    let doc: toml_edit::DocumentMut = format!("v = {value}").parse().unwrap();
    doc["v"].as_str().unwrap().to_string()
}

/// Whether `file` sits in `folder`, however either is spelled; `file` itself
/// may be gone.
fn in_folder(file: &str, folder: &Path) -> bool {
    let parent = Path::new(file)
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok());
    parent.is_some() && parent == std::fs::canonicalize(folder).ok()
}

fn pwned(dir: &Path) -> PathBuf {
    dir.join("pwned.txt")
}

/// A title that would run a command, expand a variable or end the argument if
/// `cmd.exe` read any of it as its own, with text outside ASCII, Unicode
/// quotes and a trailing backslash.
fn hostile(dir: &Path) -> String {
    let at = pwned(dir).display().to_string();
    format!(
        "Fix \"it\" now\" & echo pwned> \"{at}\" & rem 100% %PATH% !PATH! ^| ^^ <x> (y) `y` \
         back\\slash\\\" & echo pwned>{at} | type x > y < z ( echo pwned>{at} ) \
         \u{201C}curly\u{201D} \u{2018}single\u{2019} Grüße 日本語 🚀\\"
    )
}

/// A note with CR and LF, the marks `cmd.exe` reads, and a trailing
/// backslash.
const NOTE: &str = "line one\r\nline two \"q\" (a) & b | c ^ %PATH% !PATH! < > end\\";

#[test]
fn a_codex_shim_gets_the_context_a_codex_exe_gets_byte_for_byte() {
    let s = Scratch::new("bytes");
    let title = hostile(&s.dir);
    s.add(&title);
    s.api(
        "annotation.add",
        serde_json::json!({ "ref": "1", "body": NOTE }),
    );
    let (out, exe) = s.work("exe");
    assert!(out.status.success(), "codex.exe: {out:?}");
    let (out, shim) = s.work_at("npm");
    assert!(out.status.success(), "codex.cmd: {out:?}");
    let (exe, shim) = (exe.expect("codex.exe ran"), shim.expect("codex.cmd ran"));
    assert!(in_folder(&shim.2, &s.temp()), "{}", shim.2);
    let shim = (shim.0, shim.1);
    // Each read the very context `work` wrote for it, byte for byte.
    for (argv, written) in [&exe, &shim] {
        assert_eq!(&context(argv), written);
        assert!(written.contains(&title), "{written}");
        assert!(written.contains(NOTE), "{written:?}");
    }
    assert_eq!(the_rest(&shim.0), the_rest(&exe.0));
    assert!(!pwned(&s.dir).exists(), "the title ran a command");
    assert!(!s.claimed());
}

/// `cmd.exe` takes a command line of 8191 characters at most, and a real
/// brief is often longer. Through the shim, Codex is then told who it is and
/// to read the context file first, by its path; that file holds every byte of
/// the context while Codex runs, and the title in it runs nothing (D347).
#[test]
fn a_brief_too_long_for_cmd_starts_codex_on_the_context_file() {
    let s = Scratch::new("long");
    let title = hostile(&s.dir);
    s.add(&title);
    let note = "a long note. ".repeat(2310);
    s.api(
        "annotation.add",
        serde_json::json!({ "ref": "1", "body": note }),
    );
    let (out, ran) = s.work_at("npm");
    assert!(out.status.success(), "codex.cmd: {out:?}");
    let (argv, written, at) = ran.expect("codex.cmd ran");
    assert!(written.len() > 30_000 && written.contains(&title) && written.contains(&note));
    assert!(in_folder(&at, &s.temp()), "{at}");
    let told = context(&argv);
    assert!(told.starts_with("# tasqx work: task #1\n"), "{told}");
    assert!(told.contains("actor: \"work:codex:"), "{told}");
    assert!(told.contains(&format!("`{at}`")), "{told}");
    assert!(!told.contains("Grüße") && told.len() < 2_000, "{told}");
    assert!(!pwned(&s.dir).exists(), "the title ran a command");
    assert!(!Path::new(&at).exists(), "the context outlived the run");
    assert!(!s.claimed());
    // A `codex.exe` takes the whole context on its command line.
    let (out, argv) = s.work("exe");
    assert!(out.status.success(), "{out:?}");
    let (argv, written) = argv.expect("codex.exe ran");
    assert_eq!(context(&argv), written);
}
