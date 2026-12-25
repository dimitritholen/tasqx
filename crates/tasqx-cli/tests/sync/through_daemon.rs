//! `sync.status` and `sync.start` (D379): a client of a real `tasqx daemon`
//! asks how sync stands and starts one, on scratch stores and a scratch folder.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::daemon::{try_connect, Conn, Frame};
use tasqx_core::response_docs::result_shape;

use crate::rig::{
    assert_no_secret, blobs, has, head, nothing_syncs, under_a_sync, until, Daemon, AT_MOST,
};
use crate::world::{as_set_up_by, Machine, Older, World, PASSPHRASE};

/// A daemon that finds the connectors of `m` alone, not an installed one.
pub(crate) fn daemon_of(m: &Machine) -> Daemon {
    Daemon::start_with(m, &[("PATH", &m.world.path_var)])
}

/// A client that is told of each sync. A test that failed prints the last status
/// that it got.
pub(crate) struct Client {
    conn: Conn,
    status: Value,
}

impl Drop for Client {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the last status: {}", self.status);
        }
    }
}

impl Client {
    /// One that is told of nothing. The daemon lets go of a client that leaves
    /// its events unread for some seconds, so a test that waits takes this one.
    pub(crate) fn untold(daemon: &Daemon) -> Client {
        Client {
            conn: try_connect(&daemon.socket).unwrap(),
            status: Value::Null,
        }
    }

    pub(crate) fn of(daemon: &Daemon) -> Client {
        let mut client = Client::untold(daemon);
        let ack = client.ask("subscribe", &json!({ "sync": true }));
        assert_eq!(ack, json!({ "subscribed": true, "sync": true }));
        client
    }

    pub(crate) fn answer(&mut self, method: &str, params: &Value) -> Value {
        self.conn.request(method, params).unwrap()
    }

    pub(crate) fn ask(&mut self, method: &str, params: &Value) -> Value {
        let answer = self.answer(method, params);
        assert_eq!(answer["ok"], true, "{method}: {answer}");
        answer["result"].clone()
    }

    pub(crate) fn status(&mut self) -> Value {
        let status = self.ask("sync.status", &json!({}));
        is_as_documented("sync.status", &status);
        self.status.clone_from(&status);
        status
    }

    pub(crate) fn start(&mut self) -> Value {
        let started = self.ask("sync.start", &json!({}));
        is_as_documented("sync.start", &started);
        started
    }

    /// The first thing that this client is told of a sync for which `is_it`
    /// holds; `what` is what did not come when it is told of none in time.
    pub(crate) fn told(&mut self, what: &str, is_it: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + AT_MOST;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let came = !left.is_zero() && self.conn.wait_frame(left).unwrap();
            assert!(came, "never told: {what}");
            match self
                .conn
                .next_frame()
                .unwrap()
                .expect("the daemon is there")
            {
                Frame::Event(told) if told["event"] == "sync.changed" && is_it(&told["data"]) => {
                    return told["data"].clone()
                }
                _ => {}
            }
        }
    }

    /// How the sync that runs ends, as this client is told.
    pub(crate) fn end(&mut self) -> Value {
        let told = self.told("a sync ended", |told| told["running"].is_null());
        told["last"].clone()
    }

    /// Start one and see it end.
    pub(crate) fn sync(&mut self) -> Value {
        let started = self.start();
        assert_eq!(started["started"], true, "{started}");
        assert_eq!(started["running"]["by"], "request", "{started}");
        self.end()
    }
}

/// Every key of `answer` is in the API reference with its type, and every key
/// that is always there is there. The conformance suite of the core has no
/// daemon to ask.
pub(crate) fn is_as_documented(method: &str, answer: &Value) {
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
    let first = client.start();
    until("it waits to push", || blobs(&world) == 1);

    let second = other.start();
    assert_eq!(second["started"], false, "{second}");
    assert_eq!(second["running"], first["running"]);
    assert_eq!(other.status()["running"], first["running"]);
    other.ask("task.add", &json!({ "title": "Meanwhile" }));
    // Whatever waited for the sync would have seen it end, 30 seconds later.
    assert_eq!(other.status()["running"], first["running"], "it waited");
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
    let below = under_a_sync(&daemon);
    let began = Instant::now();
    drop(daemon);
    until("it is gone", || nothing_syncs(&a));
    below.wait_until_gone();
    // A connector that is left gives up on the lock too, but later than this.
    assert!(began.elapsed() < Duration::from_secs(20), "it timed out");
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
    // What it sends, it sends (D380). The next one would come within a second and
    // take the place of what the one that was asked for says (D379).
    a.ok(&["config", "set", "sync.automatic", "false"]);
    std::fs::remove_file(&lock).unwrap();
    let is_asked = |told: &Value| told["last"]["by"] == "request";
    let last = client.told("how it ended", is_asked)["last"].clone();
    assert_eq!(last["ok"], true, "{last}");
}

/// What the daemon says of `own`, whatever that wrote.
fn is_unquoted(error: &Value) {
    let message = "sync: the connector `own` refused or failed (internal). `tasqx sync` in a \
                   terminal shows what it said";
    assert_eq!(*error, json!({ "code": "internal", "message": message }));
}

const TOKEN: &str = "ghp_16C7e42F292c6912E7710c838347Ae178B4a";
const PIN: &str = "zQ7";

/// Set `a` up through `own`, which keeps `TOKEN` in a folder of its own and more
/// in its settings than a file of settings has. The folder that it answers with
/// names each secret, the passphrase too.
fn set_up_with_secrets(a: &Machine) -> PathBuf {
    let folder = a.world.root.join(format!("{TOKEN} {PASSPHRASE} {PIN}"));
    std::fs::create_dir_all(&folder).unwrap();
    let path = format!("path={}", folder.display());
    a.ok(&["sync", "setup", "own", "--set", &path]);
    let kept = a.settings_of("own");
    std::fs::create_dir(kept.join("credential")).unwrap();
    let token = json!({ "token": TOKEN }).to_string();
    std::fs::write(kept.join("credential/token.json"), token).unwrap();
    let config = json!({ "path": folder, "more": "x".repeat(70_000) }).to_string();
    std::fs::write(kept.join("config.json"), config).unwrap();
    folder
}

/// What the status says of automatic sync under `how`, once it does.
fn automatic(client: &mut Client, how: &str) -> Value {
    until(how, || client.status()["automatic"][how].is_object());
    client.status()["automatic"][how].clone()
}

/// Start a sync and see it fail. The client is told of each automatic one too.
fn fails(client: &mut Client) -> Value {
    client.start();
    let told = client.told("the sync failed", |told| {
        told["last"]["by"] == "request" && told["last"]["ok"] == false
    });
    told["last"].clone()
}

/// Nobody can tell which of the words of a connector that tasqx does not know
/// are secret, so the daemon passes on none. Its version can be one too.
#[test]
fn no_secret_is_in_an_answer_an_event_a_log_or_an_argument() {
    let world = World::new("asked-secret");
    world.install_as("own");
    let a = world.machine("a");
    let folder = set_up_with_secrets(&a);
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    let went_well = client.sync();
    assert_eq!(went_well["ok"], true, "{went_well}");
    assert_eq!(went_well["result"]["version"], Value::Null, "{went_well}");
    let version = std::fs::read_to_string(folder.join("HEAD")).unwrap();
    let by_hand = a.json(&["sync", "--status"]);
    assert_eq!(by_hand["version"], version.trim(), "a person sees it");
    a.ok(&["config", "set", "sync.automatic", "true"]);
    let did = automatic(&mut client, "last");
    assert_eq!(did["did"]["version"], Value::Null, "{did}");

    std::fs::remove_dir_all(&folder).unwrap();
    a.ok(&["add", "New"]);
    let by_hand = refusal(&a, &["sync"]).to_string();
    let is_quoted = by_hand.contains(TOKEN) && by_hand.contains(PIN);
    assert!(is_quoted, "it quotes nothing: {by_hand}");
    let failed = automatic(&mut client, "failed");
    is_unquoted(&json!({ "code": "internal", "message": failed["message"] }));
    let last = fails(&mut client);
    is_unquoted(&last["error"]);
    let said = format!("{went_well}{did}{failed}{last}{}", client.status());
    for secret in [TOKEN, PASSPHRASE, PIN, version.trim()] {
        assert!(!said.contains(secret), "{said}");
    }
    for secret in [TOKEN, PASSPHRASE, PIN] {
        assert_no_secret(&a.dir, secret);
    }
}

/// A connector that was removed, or that is not where the daemon looks.
#[test]
fn a_connector_that_is_not_there_is_said_before_the_first_sync() {
    let world = World::new("asked-missing");
    world.install_as("own");
    let a = world.machine("a");
    let path = format!("path={}", world.remote().display());
    a.ok(&["sync", "setup", "own", "--set", &path]);
    let daemon = daemon_of(&a);
    let mut client = Client::of(&daemon);
    assert_eq!(client.status()["problem"], Value::Null);
    let exe = format!("tasqx-remote-own{}", std::env::consts::EXE_SUFFIX);
    std::fs::remove_file(world.root.join("bin").join(exe)).unwrap();
    let said = refusal(&a, &["sync"]);
    assert_eq!(said["code"], "not_found", "{said}");
    assert_eq!(client.status()["problem"], said);
    assert_eq!(a.json(&["sync", "--status"])["problem"], said);
    assert_eq!(client.sync()["error"], said);
}
