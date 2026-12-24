//! `sync.status` and `sync.start` (D379): a client of a real `tasqx daemon`
//! asks how sync stands and starts one, on scratch stores and a scratch folder.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::daemon::{try_connect, Conn, Frame};
use tasqx_core::response_docs::result_shape;

use crate::rig::{assert_no_secret, blobs, has, head, nothing_syncs, until, Daemon};
use crate::tree::Tree;
use crate::world::{as_set_up_by, Machine, Older, World, PASSPHRASE};

/// Far less than the connector waits for a lock that nobody lets go of.
const AT_ONCE: Duration = Duration::from_secs(10);

/// A daemon that finds the connectors of `m` alone, not an installed one.
fn daemon_of(m: &Machine) -> Daemon {
    Daemon::start_with(m, &[("PATH", &m.world.path_var)])
}

/// A client that is told of each sync.
struct Client(Conn);

impl Client {
    fn of(daemon: &Daemon) -> Client {
        let conn = try_connect(&daemon.socket).unwrap();
        let mut client = Client(conn);
        let ack = client.ask("subscribe", &json!({ "sync": true }));
        assert_eq!(ack, json!({ "subscribed": true, "sync": true }));
        client
    }

    fn answer(&mut self, method: &str, params: &Value) -> Value {
        self.0.request(method, params).unwrap()
    }

    fn ask(&mut self, method: &str, params: &Value) -> Value {
        let answer = self.answer(method, params);
        assert_eq!(answer["ok"], true, "{method}: {answer}");
        answer["result"].clone()
    }

    fn status(&mut self) -> Value {
        let status = self.ask("sync.status", &json!({}));
        is_as_documented("sync.status", &status);
        status
    }

    fn start(&mut self) -> Value {
        let started = self.ask("sync.start", &json!({}));
        is_as_documented("sync.start", &started);
        started
    }

    /// The next thing that this client is told of a sync.
    fn told(&mut self) -> Value {
        loop {
            match self.0.next_frame().unwrap().expect("the daemon is there") {
                Frame::Event(told) if told["event"] == "sync.changed" => {
                    return told["data"].clone()
                }
                _ => {}
            }
        }
    }

    /// How the sync that runs ends, as this client is told.
    fn end(&mut self) -> Value {
        loop {
            let told = self.told();
            if told["running"].is_null() {
                return told["last"].clone();
            }
        }
    }

    /// Start one and see it end.
    fn sync(&mut self) -> Value {
        let started = self.start();
        assert_eq!(started["started"], true, "{started}");
        assert_eq!(started["running"]["by"], "request", "{started}");
        self.end()
    }
}

/// Every key of `answer` is in the API reference with its type, and every key
/// that is always there is there. The conformance suite of the core has no
/// daemon to ask.
fn is_as_documented(method: &str, answer: &Value) {
    let mut paths: Vec<&str> = result_shape(method).iter().map(|(path, _)| *path).collect();
    paths.dedup();
    assert!(!paths.is_empty(), "{method} is not documented");
    for path in paths {
        let fields = result_shape(method).iter().filter(|(p, _)| *p == path);
        let fields: Vec<_> = fields.flat_map(|(_, fields)| fields.iter()).collect();
        let mut steps = path.split('.').skip(1);
        let Some(object) = steps.try_fold(answer, |at, key| at.get(key)) else {
            continue;
        };
        let Some(object) = object.as_object() else {
            assert!(object.is_null(), "{path}: {object}");
            continue;
        };
        for key in object.keys() {
            let is_known = fields.iter().any(|field| field.key == key);
            assert!(is_known, "{method} {path}.{key}: {answer}");
        }
        for field in fields {
            let is_right = match object.get(field.key) {
                None => field.optional,
                Some(Value::Null) => field.null_ok,
                Some(value) => type_of(value) == field.ty,
            };
            assert!(is_right, "{method} {path}.{}: {answer}", field.key);
        }
    }
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// What `tasqx --json <args>` refuses with.
fn refusal(m: &Machine, args: &[&str]) -> Value {
    let (code, out, err) = m.run(&[&["--json"], args].concat());
    assert_ne!(code, 0, "{out}{err}");
    serde_json::from_str::<Value>(&out).unwrap()["error"].clone()
}

#[test]
fn two_stores_sync_through_their_daemons_and_lose_nothing() {
    let world = World::new("asked-two");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.ok(&["add", "From a"]);
    b.ok(&["add", "From b"]);
    a.set_up();
    b.set_up();
    let (at_a, at_b) = (daemon_of(&a), daemon_of(&b));
    let (mut to_a, mut to_b) = (Client::of(&at_a), Client::of(&at_b));

    let first = to_a.sync();
    assert_eq!(first["by"], "request", "{first}");
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["pushed"], true, "{first}");
    // Both had a #1, so one of them has another number at b.
    let second = to_b.sync();
    let did = &second["result"];
    assert_eq!(did["tasks_new"], 1, "{second}");
    assert_eq!(did["renumbered"].as_array().unwrap().len(), 1, "{second}");
    let third = to_a.sync();
    assert_eq!(third["result"]["tasks_new"], 1, "{third}");
    for m in [&a, &b] {
        assert!(has(m, "From a") && has(m, "From b"));
    }

    // Who comes later finds it.
    let status = Client::of(&at_b).status();
    assert_eq!(status["last"], second, "{status}");
    assert_eq!(status["running"], Value::Null);
    assert_eq!(status["problem"], Value::Null);
    assert_eq!(status["renumbered"], did["renumbered"], "{status}");
    let folder = world.remote().display().to_string();
    assert_eq!(status["place"], json!({ "kind": "folder", "path": folder }));

    // The CLI says the same of what is not only in the memory of the daemon.
    let (_, said, _) = at_b.run(&b, &["--json", "sync", "--status"]);
    let mut said: Value = serde_json::from_str(&said).unwrap();
    for only_here in ["running", "last"] {
        said[only_here] = status[only_here].clone();
    }
    assert_eq!(said, status);

    // Another sync since, by hand, is the last one now.
    b.ok(&["add", "Later"]);
    b.ok(&["sync"]);
    let status = to_b.status();
    assert_eq!(status["last"], Value::Null, "{status}");
    assert_eq!(status["version"], head(&world).trim());
}

/// The folder's own lock: whoever pushes waits for it, 30 seconds long.
#[test]
fn a_second_request_starts_nothing_and_a_connector_that_hangs_holds_up_nobody() {
    let world = World::new("asked-hangs");
    let a = world.machine("a");
    a.set_up();
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    let daemon = daemon_of(&a);
    let (mut client, mut other) = (Client::of(&daemon), Client::of(&daemon));
    let began = Instant::now();
    let first = client.start();
    until("it waits to push", || blobs(&world) == 1);

    let second = other.start();
    assert_eq!(second["started"], false, "{second}");
    assert_eq!(second["running"], first["running"]);
    assert_eq!(other.status()["running"], first["running"]);
    other.ask("task.add", &json!({ "title": "Meanwhile" }));
    assert!(began.elapsed() < AT_ONCE, "something waited for it");
    assert_eq!(blobs(&world), 1, "nothing else was started");

    std::fs::remove_file(&lock).unwrap();
    for one in [&mut client, &mut other] {
        let last = one.end();
        assert_eq!(last["ok"], true, "{last}");
    }
    assert_eq!(client.sync()["ok"], true, "the next one is a new one");
}

#[test]
fn a_sync_that_was_asked_for_ends_with_its_daemon() {
    let world = World::new("asked-killed");
    let a = world.machine("a");
    a.set_up();
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    let daemon = daemon_of(&a);
    Client::of(&daemon).start();
    until("it waits to push", || blobs(&world) == 1);
    assert!(!nothing_syncs(&a));
    let below = Tree::under(&daemon.child);
    let began = Instant::now();
    drop(daemon);
    until("it is gone", || nothing_syncs(&a));
    assert!(began.elapsed() < Duration::from_secs(20), "it timed out");
    below.wait_until_gone();
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(head(&world), "", "it did not go on");

    let again = daemon_of(&a);
    let mut client = Client::of(&again);
    assert_eq!(client.status()["last"], Value::Null);
    assert_eq!(client.sync()["ok"], true);
}

#[cfg(unix)]
#[test]
fn a_connector_that_hangs_does_not_hold_up_a_daemon_that_stops() {
    let world = World::new("asked-stops");
    world.install_as("own");
    let a = world.machine("a");
    let path = format!("path={}", world.remote().display());
    a.ok(&["sync", "setup", "own", "--set", &path]);
    let pulls = world.root.join("pulls");
    crate::rig::hangs(&world.root.join("bin").join("tasqx-remote-own"), &pulls);
    let mut daemon = daemon_of(&a);
    Client::of(&daemon).start();
    until("it pulls", || pulls.exists());
    let process = libc::pid_t::try_from(daemon.child.id()).unwrap();
    // SAFETY: `kill` takes two numbers; nobody has waited for the child.
    unsafe { libc::kill(process, libc::SIGTERM) };
    let began = Instant::now();
    until("the daemon is gone", || {
        daemon.child.try_wait().unwrap().is_some()
    });
    assert!(began.elapsed() < Duration::from_secs(20), "it waited");
    assert!(nothing_syncs(&a));
}

#[test]
fn a_sync_that_fails_says_why_as_the_command_does() {
    let world = World::new("asked-fails");
    let a = world.machine("a");
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    let status = client.status();
    assert_eq!(status["set_up"], false, "{status}");
    assert_eq!(status["problem"], Value::Null, "nothing is wrong");
    let refused = client.answer("sync.start", &json!({}));
    assert_eq!(refused["error"], refusal(&a, &["sync"]), "not set up");

    a.set_up();
    std::fs::remove_dir_all(world.remote()).unwrap();
    let last = client.sync();
    assert_eq!(last["ok"], false, "{last}");
    assert_eq!(last["error"], refusal(&a, &["sync"]));
    assert_eq!(client.status()["last"], last);

    // A state file that cannot be read is no other answer than the command's.
    std::fs::write(a.state_file(), "not json").unwrap();
    let said = refusal(&a, &["sync", "--status"]);
    for method in ["sync.status", "sync.start"] {
        let refused = client.answer(method, &json!({}));
        assert_eq!(refused["error"], said, "{method}");
    }
}

/// D374: nobody can tell whose the settings are, so nothing is sent.
#[test]
fn settings_that_can_be_of_another_store_are_said_before_and_after_a_sync() {
    let world = World::new("asked-shared");
    let a = world.machine("a");
    a.set_up();
    as_set_up_by(Older::V0_19, &a.dir.join("tasks.db"), "dir");
    let elsewhere = json!({ "path": world.root.join("elsewhere") }).to_string();
    std::fs::write(a.dir.join("remotes/dir/config.json"), elsewhere).unwrap();
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    let said = refusal(&a, &["sync"]);
    assert_eq!(said["code"], "bad_request", "{said}");
    let status = client.status();
    assert_eq!(status["problem"], said);
    assert_eq!(status["place"], Value::Null, "{status}");
    assert_eq!(client.sync()["error"], said);
    assert_eq!(blobs(&world), 0);
}

#[test]
fn a_sync_in_a_terminal_and_an_automatic_one_are_seen_and_give_way() {
    let world = World::new("asked-others");
    let a = world.machine("a");
    a.set_up();
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    let mut by_hand = a.cmd(&["sync"]).spawn().unwrap();
    until("it waits to push", || blobs(&world) == 1);
    assert_eq!(
        client.status()["running"],
        json!({ "by": "elsewhere", "since": null })
    );
    std::fs::remove_file(&lock).unwrap();
    assert!(by_hand.wait().unwrap().success());
    assert_eq!(client.status()["running"], Value::Null);

    // An automatic one that is sending is waited for, as by hand (D366).
    std::fs::write(&lock, "").unwrap();
    a.ok(&["add", "New"]);
    a.ok(&["config", "set", "sync.automatic", "true"]);
    until("the automatic one waits to push", || blobs(&world) == 2);
    assert_eq!(client.status()["running"]["by"], "automatic");
    let started = client.start();
    assert_eq!(started["started"], true, "{started}");
    std::fs::remove_file(&lock).unwrap();
    until("it ends", || {
        client.status()["last"]["by"] == "request" && client.status()["last"]["ok"] == true
    });
}

/// A connector can quote what it was given, and one that tasqx does not know
/// keeps its secrets where it likes: here in its settings, as a part of a path.
#[test]
fn no_secret_is_in_an_answer_an_event_a_log_or_an_argument() {
    let world = World::new("asked-secret");
    world.install_as("own");
    let a = world.machine("a");
    const TOKEN: &str = "ghp_16C7e42F292c6912E7710c838347Ae178B4a";
    // The passphrase too, which a folder can have in its name.
    let folder = world.root.join(format!("{TOKEN} {PASSPHRASE}"));
    std::fs::create_dir_all(&folder).unwrap();
    let path = format!("path={}", folder.display());
    a.ok(&["sync", "setup", "own", "--set", &path]);
    std::fs::remove_dir_all(&folder).unwrap();
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    let by_hand = refusal(&a, &["sync"]).to_string();
    assert!(by_hand.contains(TOKEN), "it quotes nothing: {by_hand}");

    client.start();
    let mut said = String::new();
    loop {
        let told = client.told();
        said.push_str(&told.to_string());
        if told["running"].is_null() {
            assert_eq!(told["last"]["ok"], false, "{told}");
            break;
        }
    }
    said.push_str(&client.status().to_string());
    a.ok(&["config", "set", "sync.automatic", "true"]);
    until("the automatic one fails too", || {
        let status = client.status();
        said.push_str(&status.to_string());
        status["automatic"]["failed"].is_object()
    });
    for secret in [TOKEN, PASSPHRASE] {
        assert!(!said.contains(secret), "{said}");
        assert_no_secret(&a.dir, secret);
    }
}
