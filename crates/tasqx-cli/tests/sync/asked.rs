//! `tasqx sync setup --asked` (D381) as the daemon runs it, with the real
//! connectors: a folder, and a bucket on the loopback address. Each case that
//! both know runs for both.
//!
//! Every run has the R2 secret in `TASQX_R2_SECRET_ACCESS_KEY`, so none reaches
//! the keyring of this machine (D199). It also has a wrong answer in each
//! `TASQX_SYNC_*`: a child that read one would fail.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use serde_json::{json, Value};

use crate::held::spawn;
use crate::join::{self, fake_s3, fake_s3::FakeS3};
use crate::world::{Machine, World};

mod cut;
mod places;
mod questions;
mod secrets;

/// A place for the copy, and the world around it.
struct Case {
    world: World,
    /// The bucket, when it is not the folder.
    s3: Option<FakeS3>,
}

/// How a child ended.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

/// A child that was asked, and the end of its stdin that keeps it going.
struct Going {
    child: Child,
    stdin: ChildStdin,
}

impl Case {
    fn folder(tag: &str) -> Case {
        Case {
            world: World::new(tag),
            s3: None,
        }
    }

    fn bucket(tag: &str) -> Case {
        let world = World::new(tag);
        world.install_binary("tasqx-remote-r2");
        Case {
            world,
            s3: Some(FakeS3::start()),
        }
    }

    fn both(tag: &str) -> [Case; 2] {
        [
            Case::folder(&format!("{tag}-dir")),
            Case::bucket(&format!("{tag}-r2")),
        ]
    }

    fn connector(&self) -> &'static str {
        match self.s3 {
            Some(_) => "r2",
            None => "dir",
        }
    }

    /// The settings of the place, without its secret.
    fn values(&self) -> Value {
        match self.s3 {
            Some(_) => json!({
                "account_id": fake_s3::ACCOUNT,
                "bucket": fake_s3::BUCKET,
                "access_key_id": fake_s3::ACCESS_KEY_ID,
                "object_key": "",
            }),
            None => json!({ "path": self.world.remote() }),
        }
    }

    /// How an answer shows a connection with the place.
    fn shown(&self) -> Value {
        let place = match self.s3 {
            Some(_) => json!({
                "kind": "bucket",
                "account_id": fake_s3::ACCOUNT,
                "bucket": fake_s3::BUCKET,
                "object_key": "tasqx/snapshot.tqx",
            }),
            None => json!({ "kind": "folder", "path": self.world.remote() }),
        };
        json!({ "connector": self.connector(), "place": place })
    }

    fn cmd(&self, m: &Machine, args: &[&str]) -> Command {
        match &self.s3 {
            Some(s3) => join::cmd(m, s3, args),
            None => m.cmd(args),
        }
    }

    fn ok(&self, m: &Machine, args: &[&str]) -> String {
        let out = self.cmd(m, args).output().expect("run tasqx");
        assert!(out.status.success(), "tasqx {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// Set `m` up at the place, as a script does in a terminal.
    fn set_up(&self, m: &Machine) {
        let values = self.values();
        let values = values.as_object().unwrap().iter();
        let set: Vec<String> = values
            .map(|(k, v)| format!("{k}={}", v.as_str().unwrap()))
            .collect();
        let mut args = vec!["sync", "setup", self.connector()];
        for value in &set {
            args.extend(["--set", value]);
        }
        self.ok(m, &args);
    }

    /// Computer `name`, whose tasks are the copy at the place.
    fn first(&self, name: &str) -> Machine<'_> {
        let a = self.world.machine(name);
        self.set_up(&a);
        self.ok(&a, &["init", "home"]);
        self.ok(&a, &["add", "from a"]);
        self.ok(&a, &["sync"]);
        a
    }

    /// Computer `name`, which syncs with another folder and has done so.
    fn elsewhere(&self, name: &str) -> Machine<'_> {
        let b = self.world.machine(name);
        let own = self.world.root.join(format!("own-{name}"));
        std::fs::create_dir_all(&own).unwrap();
        let path = format!("path={}", own.display());
        let mut setup = b.cmd(&["sync", "setup", "dir", "--set", &path]);
        setup.env("TASQX_SYNC_PASSPHRASE", OLD);
        assert!(setup.output().unwrap().status.success());
        b.ok(&["init", "home"]);
        b.ok(&["sync"]);
        b
    }

    fn old(&self, name: &str) -> Value {
        let path = self.world.root.join(format!("own-{name}"));
        json!({ "connector": "dir", "place": { "kind": "folder", "path": path } })
    }

    /// The question of `step` about the place.
    fn about(&self, step: &str) -> Value {
        let mut question = json!({
            "step": step,
            "connector": self.connector(),
            "values": self.values(),
        });
        if self.s3.is_some() {
            question["secrets"] = json!({ "secret_access_key": fake_s3::SECRET });
        }
        question
    }

    /// The save that a person agrees to after `look`.
    fn save(&self, passphrase: &str, look: &Value) -> Value {
        let mut question = self.about("save");
        question["secrets"]["passphrase"] = json!(passphrase);
        question["shown"] = json!({ "now": look["now"], "copy": look["copy"] });
        question
    }

    fn start(&self, m: &Machine, question: &Value) -> Going {
        self.start_with(m, question, |_| {})
    }

    fn start_with(&self, m: &Machine, question: &Value, more: impl Fn(&mut Command)) -> Going {
        let mut cmd = self.cmd(m, &["--json", "sync", "setup", "--asked"]);
        cmd.env("TASQX_SYNC_PASSPHRASE", "of who started it")
            .env("TASQX_SYNC_SECRET_ACCESS_KEY", "of who started it")
            .env("TASQX_SYNC_PATH", "of who started it")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        more(&mut cmd);
        let mut child = spawn(&mut cmd);
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{question}").unwrap();
        Going { child, stdin }
    }

    fn ask(&self, m: &Machine, question: &Value) -> Ran {
        self.start(m, question).ends()
    }

    fn look(&self, m: &Machine) -> Value {
        self.ask(m, &self.about("look")).answer()
    }
}

/// The passphrase of the connection that a setup takes the place of.
const OLD: &str = "the old passphrase of b";

impl Going {
    /// Wait for the answer, as the daemon does.
    fn ends(self) -> Ran {
        let out = self.child.wait_with_output().unwrap();
        drop(self.stdin);
        Ran {
            code: out.status.code(),
            out: String::from_utf8(out.stdout).unwrap(),
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }

    /// The daemon goes, or cancels.
    fn cancelled(self) -> Ran {
        drop(self.stdin);
        let out = self.child.wait_with_output().unwrap();
        Ran {
            code: out.status.code(),
            out: String::from_utf8(out.stdout).unwrap(),
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }
}

impl Ran {
    fn said(&self) -> String {
        format!("{:?}\n{}{}", self.code, self.out, self.err)
    }

    fn answer(&self) -> Value {
        assert_eq!(self.code, Some(0), "{}", self.said());
        serde_json::from_str(&self.out).expect("JSON")
    }

    /// The sentence of a refusal, whose reason is `reason`.
    fn refused(&self, reason: &str) -> String {
        assert_ne!(self.code, Some(0), "{}", self.said());
        let answer: Value = serde_json::from_str(&self.out).expect("JSON");
        let error = &answer["error"];
        assert_eq!(error["data"]["reason"], reason, "{answer}");
        let message = error["message"].as_str().unwrap().to_string();
        assert!(!message.contains("TASQX_"), "words of a script: {message}");
        message
    }
}

/// The settings, state and passphrase of a machine, each by its name. The id of
/// a setup is another one every time, and so is the folder that
/// [`Case::elsewhere`] made for this machine alone.
fn connection_of(m: &Machine) -> Vec<(PathBuf, String)> {
    let own = format!("own-{}", m.dir.file_name().unwrap().to_string_lossy());
    let files = join::files(&m.dir).into_iter();
    let files = files.map(|(path, bytes)| (path.strip_prefix(&m.dir).unwrap().to_owned(), bytes));
    let of_sync = files.filter(|(path, _)| path.to_string_lossy().contains(".sync"));
    of_sync
        .map(|(path, bytes)| {
            let text = String::from_utf8(bytes).unwrap();
            let text = match serde_json::from_str::<Value>(&text) {
                Ok(mut state) if state["setup"].is_string() => {
                    state["setup"] = json!("an id");
                    state.to_string()
                }
                _ if path.extension().is_some_and(|e| e == "setup") => "an id".into(),
                _ => text.replace(&own, "own"),
            };
            (path, text)
        })
        .collect()
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).unwrap().next().is_none()
}
