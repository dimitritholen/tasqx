//! One byte order mark in front of what a verb reads from stdin, or `import`
//! from a file. Windows PowerShell 5.1 puts it on stdin when the console's code page is 65001, so
//! `echo '{…}' | tasqx api` was "malformed" for a request that was fine.

mod common;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const BOM: &str = "\u{FEFF}";
const LIST: &str = r#"{"tasqx":"1","method":"task.list","params":{}}"#;

struct Store(PathBuf);

impl Store {
    /// A store with one task in it.
    fn new(tag: &str) -> Self {
        let store = Store(common::scratch(&format!("stdin-bom-{tag}")));
        for args in [&["init", "work"][..], &["add", "paint"]] {
            let out = store.piped(args, "");
            assert!(out.status.success(), "{args:?}: {}", text(&out));
        }
        store
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(common::tasqx_exe());
        c.args(args)
            .env("TASQX_DB", self.0.join("tasks.db"))
            .env("TASQX_CONFIG_DIR", &self.0)
            .env("TASQX_SOCK", self.0.join("no-daemon.sock"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    fn piped(&self, args: &[&str], input: &str) -> Output {
        feed(self.command(args), input)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn feed(mut c: Command, input: &str) -> Output {
    let mut child = c.spawn().expect("spawn tasqx");
    let mut stdin = child.stdin.take().expect("a piped stdin");
    // A verb that does not read stdin may be gone before this is written.
    let _ = stdin.write_all(input.as_bytes());
    drop(stdin);
    child.wait_with_output().expect("run tasqx")
}

fn text(out: &Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    s
}

#[test]
fn api_reads_a_request_behind_a_byte_order_mark() {
    let store = Store::new("api");
    let out = store.piped(&["api"], &format!("{BOM}{LIST}"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("paint"), "{}", text(&out));
}

/// One mark, in front: a second one, or one further on, is not JSON.
#[test]
fn api_takes_one_mark_and_only_in_front() {
    let store = Store::new("api-two");
    for input in [format!("{BOM}{BOM}{LIST}"), format!("{LIST}{BOM}")] {
        let out = store.piped(&["api"], &input);
        assert_eq!(out.status.code(), Some(2), "{input:?}: {}", text(&out));
    }
}

#[test]
fn import_reads_a_document_behind_a_byte_order_mark() {
    let store = Store::new("import");
    let doc = store.piped(&["export"], "");
    let doc = String::from_utf8(doc.stdout).expect("an export");
    let out = store.piped(&["import", "-", "--dry-run"], &format!("{BOM}{doc}"));
    assert!(out.status.success(), "{}", text(&out));
}

/// Task #267: the same document in a file, as `Out-File -Encoding utf8` of
/// Windows PowerShell 5.1 writes it. A second mark is still not JSON.
#[test]
fn import_reads_a_file_behind_one_byte_order_mark() {
    let store = Store::new("import-file");
    let file = store.0.join("b.json");
    let path = file.to_str().expect("a UTF-8 path");
    for (marks, code) in [(BOM.to_string(), 0), (BOM.repeat(2), 2)] {
        std::fs::write(&file, format!(r#"{marks}{{"tasks":[]}}"#)).expect("write the file");
        let out = store.piped(&["import", path, "--dry-run"], "");
        assert_eq!(out.status.code(), Some(code), "{marks:?}: {}", text(&out));
    }
}

/// Task #267: a person who tries the server from PowerShell sends a mark in
/// front of the first line. One on a later line is not JSON.
#[test]
fn mcp_serve_reads_its_first_line_behind_a_byte_order_mark() {
    let store = Store::new("mcp");
    let ping = |id: u8| format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"ping"}}"#);
    let input = format!("{BOM}{}\n{BOM}{}\n", ping(1), ping(2));
    let out = store.piped(&["mcp", "serve"], &input);
    let said = String::from_utf8(out.stdout).expect("UTF-8 replies");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    let first = lines[0];
    assert!(first.contains(r#""id":1"#), "{said}");
    assert!(!first.contains("error"), "{said}");
    assert!(lines[1].contains("-32700"), "{said}");
}

/// The note is kept as it was typed, so the mark must not become part of it,
/// and a mark alone is an empty note.
#[test]
fn a_piped_note_is_stored_without_the_mark() {
    let store = Store::new("annotate");
    for args in [&["annotate", "1", "-"][..], &["annotate", "1"]] {
        let out = store.piped(args, &format!("{BOM}primer first"));
        assert!(out.status.success(), "{args:?}: {}", text(&out));
    }
    let shown = text(&store.piped(&["show", "1", "--json"], ""));
    assert!(shown.contains("primer first"), "{shown}");
    assert!(!shown.contains(BOM), "{shown}");
    let empty = store.piped(&["annotate", "1", "-"], BOM);
    assert_eq!(empty.status.code(), Some(2), "{}", text(&empty));
}

#[test]
fn hook_reads_an_event_behind_a_byte_order_mark() {
    let store = Store::new("hook");
    let mut c = store.command(&["hook", "claude"]);
    c.env("TASQX_WORK_TASK", "1")
        .env("TASQX_WORK_SESSION", "this-session");
    // Another session's event: read, and then left alone without a word.
    let out = feed(c, &format!(r#"{BOM}{{"session_id":"another"}}"#));
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(text(&out), "");
}
