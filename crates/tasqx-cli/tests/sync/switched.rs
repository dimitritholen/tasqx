//! `sync.automatic` (D380): a client of a real `tasqx daemon` turns automatic
//! sync on and off, in the `config.toml` that a terminal writes too.

use std::io::Write;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};

use crate::rig::{blobs, has, head, looks_again, until};
use crate::through_daemon::{daemon_of, is_as_documented, Client};
use crate::world::{Machine, World};

/// What the client is told, which is what holds, and what `sync.status` says.
fn turn(client: &mut Client, on: bool) {
    let now = client.ask("sync.automatic", &json!({ "on": on }));
    is_as_documented("sync.automatic", &now);
    assert_eq!(now["on"], on, "{now}");
    assert_eq!(client.status()["automatic"]["on"], on);
}

fn config(m: &Machine) -> String {
    std::fs::read_to_string(m.config_file()).unwrap()
}

/// Whoever pushes waits for this lock of the folder, 30 seconds long.
fn hold_the_folder(world: &World) -> std::path::PathBuf {
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    lock
}

#[test]
fn the_daemon_follows_it_without_a_restart() {
    let world = World::new("switch-follows");
    let a = world.machine("a");
    a.set_up();
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    looks_again(&a, 5);
    assert_eq!(blobs(&world), 0, "it was off");

    turn(&mut client, true);
    until("the first copy", || !head(&world).is_empty());
    client.ask("task.add", &json!({ "title": "New" }));
    let before = head(&world);
    until("a change goes out", || head(&world) != before);

    turn(&mut client, false);
    until("nothing runs", || client.status()["running"].is_null());
    let before = head(&world);
    client.ask("task.add", &json!({ "title": "Mine alone" }));
    looks_again(&a, 20);
    assert_eq!(head(&world), before);
    assert!(has(&a, "Mine alone"));
}

#[test]
fn turning_it_off_leaves_a_sync_that_was_asked_for_alone() {
    let world = World::new("switch-asked");
    let a = world.machine("a");
    a.set_up();
    let lock = hold_the_folder(&world);
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    let running = client.start()["running"].clone();
    until("it waits to push", || blobs(&world) == 1);
    turn(&mut client, true);
    turn(&mut client, false);
    looks_again(&a, 5);
    assert_eq!(client.status()["running"], running);
    std::fs::remove_file(&lock).unwrap();
    until("it ends", || client.status()["running"].is_null());
    let last = client.status()["last"].clone();
    assert_eq!(
        (&last["by"], &last["ok"]),
        (&json!("request"), &json!(true))
    );
}

/// D366: what it has begun to send, it sends.
#[test]
fn turning_it_off_does_not_cut_off_a_push_that_has_begun() {
    let world = World::new("switch-push");
    let a = world.machine("a");
    a.set_up();
    let lock = hold_the_folder(&world);
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    turn(&mut client, true);
    until("it waits to push", || blobs(&world) == 1);
    turn(&mut client, false);
    // It reads the setting ten times a second.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(client.status()["running"]["by"], "automatic");
    std::fs::remove_file(&lock).unwrap();
    until("it is sent", || !head(&world).is_empty());
    until("it ends", || client.status()["running"].is_null());
}

#[test]
fn the_rest_of_the_file_stays_as_it_was() {
    let world = World::new("switch-file");
    let a = world.machine("a");
    let before = "# mine\n[theme]\nname = \"mono\" # for the projector\n\n\
                  [sync]\nautomatic = false # not yet\nlater = [1, 2]\n\n[unknown]\nkey = 1\n";
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    std::fs::create_dir_all(a.config_file().parent().unwrap()).unwrap();
    std::fs::write(a.config_file(), before).unwrap();
    turn(&mut client, true);
    let on = before.replace("automatic = false", "automatic = true");
    assert_eq!(config(&a), on);
    turn(&mut client, false);
    assert_eq!(config(&a), before);
}

/// Each writer puts the whole file back.
#[test]
fn a_terminal_that_writes_at_the_same_moment_loses_nothing() {
    let world = World::new("switch-both");
    let a = world.machine("a");
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    for round in 0..8 {
        let on = round % 2 == 0;
        let theme = if on { "mono" } else { "gruvbox" };
        let mut terminal = a.cmd(&["config", "set", "theme.name", theme]);
        let mut terminal = terminal.stdout(Stdio::null()).spawn().unwrap();
        while terminal.try_wait().unwrap().is_none() {
            turn(&mut client, on);
        }
        turn(&mut client, on);
        let now = config(&a);
        assert!(now.contains(&format!("name = \"{theme}\"")), "{now}");
        assert!(now.contains(&format!("automatic = {on}")), "{now}");
    }
}

/// What `tasqx api` answers with no daemon.
fn in_process(m: &Machine, request: &str) -> Value {
    let mut api = m.cmd(&["api"]);
    let mut api = api
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = api.stdin.take().unwrap();
    stdin.write_all(request.as_bytes()).unwrap();
    drop(stdin);
    serde_json::from_slice(&api.wait_with_output().unwrap().stdout).unwrap()
}

fn refused(client: &mut Client, params: &Value) -> Value {
    let answer = client.answer("sync.automatic", params);
    assert_eq!(answer["ok"], false, "{params}: {answer}");
    answer["error"].clone()
}

#[test]
fn a_file_that_cannot_be_read_or_written_is_said_and_not_touched() {
    let world = World::new("switch-broken");
    let a = world.machine("a");
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    std::fs::create_dir_all(a.config_file().parent().unwrap()).unwrap();
    for (text, says) in [
        ("[sync\nautomatic", "not valid TOML"),
        ("sync = 3\n", "take that line out"),
    ] {
        std::fs::write(a.config_file(), text).unwrap();
        let said = refused(&mut client, &json!({ "on": true }));
        assert!(said["message"].as_str().unwrap().contains(says), "{said}");
        assert_eq!(config(&a), text);
    }
    std::fs::remove_file(a.config_file()).unwrap();
    std::fs::create_dir(a.config_file()).unwrap();
    let said = refused(&mut client, &json!({ "on": true }));
    let message = said["message"].as_str().unwrap();
    assert!(message.contains("cannot read"), "{said}");
    assert!(a.config_file().is_dir());
    assert_eq!(client.status()["automatic"]["on"], false);
}

#[test]
fn it_takes_true_or_false_and_only_a_daemon_answers() {
    let world = World::new("switch-takes");
    let a = world.machine("a");
    let daemon = daemon_of(&a);
    let mut client = Client::untold(&daemon);
    for params in [
        json!({}),
        json!({ "on": "true" }),
        json!({ "on": 1 }),
        json!({ "on": null }),
        json!({ "on": true, "key": "theme.name" }),
    ] {
        assert_eq!(refused(&mut client, &params)["code"], "bad_request");
    }
    assert!(!a.config_file().exists());
    let alone = in_process(
        &a,
        r#"{"tasqx":"1","method":"sync.automatic","params":{"on":true}}"#,
    );
    assert_eq!(alone["error"]["code"], "bad_request", "{alone}");
    let said = alone["error"]["message"].as_str().unwrap();
    assert!(said.contains("tasqx config set sync.automatic"), "{said}");
}
