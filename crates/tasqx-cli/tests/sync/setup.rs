//! `tasqx sync setup` off a terminal, as a script runs it, and what a sync does
//! with a copy that is not all here.

use crate::world::World;

#[test]
fn setup_off_a_terminal_without_a_required_value_names_the_field() {
    let world = World::new("missing");
    let a = world.machine("a");
    let (code, out, err) = a.run(&["sync", "setup", "dir"]);
    assert_eq!(code, 2, "bad_request:\n{out}{err}");
    assert!(err.contains("path"), "names the key: {err}");
    assert!(err.contains("--set"), "names the way out: {err}");
    assert!(!a.state_file().exists());

    let (code, _, err) = a.run(&["sync", "setup", "dir", "--set", "nope=1"]);
    assert_eq!(
        code, 2,
        "an unknown key is refused before the connector: {err}"
    );
    assert!(err.contains("nope"), "{err}");

    let (code, _, err) = a.run(&["sync", "setup", "no-such-connector"]);
    assert_eq!(code, 4, "not_found: {err}");
    assert!(err.contains("tasqx-remote-no-such-connector"), "{err}");
}

/// Without a connector setup is a dialogue, which a script cannot hold: it is
/// refused as before, with no store made and no folder looked for.
#[test]
fn setup_without_a_connector_off_a_terminal_names_the_way_out_and_makes_nothing() {
    let world = World::new("noconnector");
    let a = world.machine("a");
    let dropbox = a.dir.join("Dropbox");
    std::fs::create_dir_all(&dropbox).unwrap();
    for args in [
        &["sync", "setup"][..],
        &["sync", "setup", "--set", "path=/x"],
    ] {
        let out = a
            .cmd(args)
            .env("HOME", &a.dir)
            .env("USERPROFILE", &a.dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "bad_request: {err}");
        assert!(err.contains("sync setup dir --set path="), "{err}");
        assert!(!err.contains("Dropbox"), "{err}");
    }
    assert!(!a.dir.join("tasks.db").exists(), "a refusal made a store");
    assert_eq!(std::fs::read_dir(&dropbox).unwrap().count(), 0);
}

/// The second machine's cloud client has delivered the copy without its HEAD.
/// Taken for an empty remote, its push would write over the first machine's.
#[test]
fn a_copy_whose_head_is_still_arriving_stops_the_sync_and_is_not_written_over() {
    let world = World::new("arriving");
    let (a, b) = (world.machine("a"), world.machine("b"));
    for (machine, title) in [(&a, "from a"), (&b, "from b")] {
        machine.set_up();
        machine.ok(&["init", "home"]);
        machine.ok(&["add", title]);
    }
    a.ok(&["sync"]);
    let head = world.remote().join("HEAD");
    let kept = std::fs::read(&head).unwrap();
    std::fs::remove_file(&head).unwrap();

    let (code, out, err) = b.run(&["sync"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("not fully synced yet"), "{err}");
    assert!(!head.exists(), "b wrote a HEAD of its own");

    std::fs::write(&head, kept).unwrap();
    b.ok(&["sync"]);
    assert!(b.export().to_string().contains("from a"));
}

/// Two computers set up before either had synced have a passphrase each. The
/// second to sync hears what to do, and that is all it takes.
#[test]
fn a_computer_set_up_with_another_passphrase_hears_how_to_join() {
    let world = World::new("two-keys");
    let (a, b) = (world.machine("a"), world.machine("b"));
    let path = format!("path={}", world.remote().display());
    let set_up = |machine: &crate::world::Machine, passphrase: &str| {
        let out = machine
            .cmd(&["sync", "setup", "dir", "--set", &path])
            .env("TASQX_SYNC_PASSPHRASE", passphrase)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    set_up(&a, "the first computer's words");
    set_up(&b, "the second computer's words");
    for (machine, title) in [(&a, "from a"), (&b, "from b")] {
        machine.ok(&["init", "home"]);
        machine.ok(&["add", title]);
    }
    a.ok(&["sync"]);
    let head = std::fs::read(world.remote().join("HEAD")).unwrap();
    let (code, out, err) = b.run(&["sync"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(err.contains("run `tasqx sync setup` again here"), "{err}");
    assert!(err.contains("the passphrase of that computer"), "{err}");
    assert_eq!(std::fs::read(world.remote().join("HEAD")).unwrap(), head);

    set_up(&b, "the first computer's words");
    b.ok(&["sync"]);
    assert!(b.export().to_string().contains("from a"));
}
