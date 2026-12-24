//! `tasqx sync join` with the real `tasqx-remote-r2`, against a fake bucket. The
//! secret is in `TASQX_R2_SECRET_ACCESS_KEY` in every run, so none of them
//! reaches the keyring of this machine (D199).

#[path = "../../../tasqx-remote-r2/tests/fake_s3/mod.rs"]
pub(crate) mod fake_s3;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fake_s3::FakeS3;
use tasqx_core::remote::Connector;

use crate::world::{Machine, World, PASSPHRASE};

type Ran = (i32, String, String);

fn world(tag: &str) -> (World, FakeS3) {
    let world = World::new(tag);
    world.install_binary("tasqx-remote-r2");
    (world, FakeS3::start())
}

pub(crate) fn cmd(m: &Machine, s3: &FakeS3, args: &[&str]) -> Command {
    let mut cmd = m.cmd(args);
    cmd.env("TASQX_R2_ENDPOINT", s3.endpoint())
        .env("NO_PROXY", "127.0.0.1")
        .env("TASQX_R2_SECRET_ACCESS_KEY", fake_s3::SECRET)
        .env("TASQX_SYNC_SECRET_ACCESS_KEY", fake_s3::SECRET);
    cmd
}

/// A run on a machine that has the R2 secret in its environment.
fn run(m: &Machine, s3: &FakeS3, args: &[&str], more: &[(&str, &str)]) -> Ran {
    let out = cmd(m, s3, args).envs(more.iter().copied()).output();
    let out = out.expect("run tasqx");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        out.status.code().unwrap_or(-1),
        text(&out.stdout),
        text(&out.stderr),
    )
}

fn ok(m: &Machine, s3: &FakeS3, args: &[&str]) -> String {
    let (code, out, err) = run(m, s3, args, &[]);
    assert_eq!(code, 0, "tasqx {args:?}:\n{out}{err}");
    out
}

/// Machine `a`, set up through the bucket and synced, and its join code.
fn first<'w>(world: &'w World, s3: &FakeS3) -> (Machine<'w>, String) {
    let a = world.machine("a");
    let bucket = format!("bucket={}", fake_s3::BUCKET);
    let account = format!("account_id={}", fake_s3::ACCOUNT);
    let key_id = format!("access_key_id={}", fake_s3::ACCESS_KEY_ID);
    let mut setup = vec!["sync", "setup", "r2"];
    for value in [&bucket, &account, &key_id, "object_key="] {
        setup.extend(["--set", value]);
    }
    ok(&a, s3, &setup);
    ok(&a, s3, &["init", "home"]);
    ok(&a, s3, &["add", "from a"]);
    ok(&a, s3, &["sync"]);
    let code = ok(&a, s3, &["sync", "join"]).trim().to_string();
    (a, code)
}

/// Every file of a machine, for "nothing was changed" to be a real claim.
pub(crate) fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

#[test]
fn a_second_computer_syncs_with_the_code_and_the_two_secrets() {
    let (world, s3) = world("join");
    let (_, code) = first(&world, &s3);
    let b = world.machine("b");
    let typed = code.to_lowercase().replace('-', " ");
    let mut args = vec!["sync", "join"];
    args.extend(typed.split(' '));
    let (exit, out, err) = run(&b, &s3, &args, &[]);
    assert_eq!(exit, 0, "{out}{err}");
    assert!(
        err.contains(fake_s3::BUCKET) && err.contains(fake_s3::ACCOUNT),
        "{err}"
    );
    ok(&b, &s3, &["sync"]);
    assert!(b.export().to_string().contains("from a"));
    assert_eq!(ok(&b, &s3, &["sync", "join"]).trim(), code);
    let json = ok(&b, &s3, &["--json", "sync", "join"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["join_code"], code.as_str());
}

/// D374, review round 1: a join takes a store out of the folder that an older
/// tasqx shared between stores, as a setup does, and says so there.
#[test]
fn a_join_leaves_an_id_with_the_settings_that_it_no_longer_uses() {
    let (world, s3) = world("join-left");
    let (_, code) = first(&world, &s3);
    let b = world.machine("b");
    let shared = b.dir.join("remotes").join("r2");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("config.json"), "{}").unwrap();
    std::fs::write(b.key_file(), PASSPHRASE).unwrap();
    std::fs::write(b.state_file(), r#"{"connector":"r2"}"#).unwrap();
    ok(&b, &s3, &["sync", "join", &code]);
    assert!(shared.with_extension("setup").is_file());
}

/// Over every field that the connector itself calls secret, and the
/// passphrase, in each of the forms that a code could hold it in.
#[test]
fn a_code_holds_no_secret() {
    let (world, s3) = world("join-secret");
    let (a, code) = first(&world, &s3);
    let exe = format!("tasqx-remote-r2{}", std::env::consts::EXE_SUFFIX);
    let connector = Connector::new(world.root.join("bin").join(exe), world.root.join("state"));
    let secret: Vec<String> = connector
        .describe()
        .unwrap()
        .fields
        .into_iter()
        .filter(|f| f.secret)
        .map(|f| f.key)
        .collect();
    assert_eq!(secret, ["secret_access_key"]);

    // Another secret of either kind gives the same code: neither is in it.
    let config = std::fs::read_to_string(a.settings_of("r2").join("config.json")).unwrap();
    for key in &secret {
        assert!(!config.contains(key.as_str()), "{config}");
    }
    let other = [
        ("TASQX_R2_SECRET_ACCESS_KEY", "another-secret"),
        ("TASQX_SYNC_SECRET_ACCESS_KEY", "another-secret"),
    ];
    std::fs::write(a.key_file(), "another passphrase").unwrap();
    let (exit, again, err) = run(&a, &s3, &["sync", "join"], &other);
    assert_eq!((exit, again.trim()), (0, code.as_str()), "{err}");
    for text in [fake_s3::SECRET, PASSPHRASE] {
        assert!(!code.contains(text));
    }
}

#[test]
fn a_mistyped_code_is_refused_unrepeated_and_makes_nothing() {
    let (world, s3) = world("join-mistyped");
    let (_, code) = first(&world, &s3);
    let b = world.machine("b");
    let wrong = code.replacen(
        &code[10..11],
        if &code[10..11] == "7" { "8" } else { "7" },
        1,
    );
    let seen = s3.seen().len();
    for typed in [&wrong, &code[..code.len() - 5], "hunter2"] {
        let (exit, out, err) = run(&b, &s3, &["sync", "join", typed], &[]);
        assert_eq!(exit, 2, "{out}{err}");
        assert!(err.contains("Nothing was changed"), "{err}");
        assert!(!err.contains(typed) && !err.contains(&typed[..7]), "{err}");
    }
    assert!(files(&b.dir).is_empty(), "a refusal made a store");
    assert_eq!(s3.seen().len(), seen, "a refusal reached the bucket");
}

#[test]
fn a_wrong_passphrase_or_secret_changes_nothing_here_or_in_the_bucket() {
    let (world, s3) = world("join-wrong");
    let (_, code) = first(&world, &s3);
    let b = world.machine("b");
    b.set_up();
    let before = files(&b.dir);
    let join = |more: &[(&str, &str)]| run(&b, &s3, &["sync", "join", &code], more);

    let (exit, _, err) = join(&[("TASQX_SYNC_PASSPHRASE", "hunter2 hunter2")]);
    assert_eq!(exit, 2, "{err}");
    assert!(err.contains("is not the one of the copy"), "{err}");
    assert!(err.contains("already syncs with a folder"), "{err}");
    let address = s3.endpoint();
    assert!(
        err.contains(&format!("{address}\n")),
        "where it goes: {err}"
    );
    assert!(!err.contains("hunter2") && !err.contains(&code), "{err}");

    s3.force(403, "SignatureDoesNotMatch");
    let (exit, _, err) = join(&[]);
    assert_eq!(exit, 2, "{err}");
    assert!(err.contains("R2 refused these credentials"), "{err}");
    assert!(!err.contains(fake_s3::SECRET), "{err}");

    assert_eq!(files(&b.dir), before);
    assert!(s3.seen().iter().filter(|r| r.method == "PUT").count() == 1);
    assert_eq!(join(&[]).0, 0, "the same code still joins");
}

/// Reading a remote can take minutes, and what syncs now is still whole then.
#[test]
fn a_sync_to_the_old_folder_works_while_the_second_look_waits() {
    let (world, s3) = world("join-slow");
    let (_, code) = first(&world, &s3);
    let before = s3.seen().len();
    ok(&world.machine("c"), &s3, &["sync", "join", &code]);
    // Two in each look, and the one in which the save checks the credentials.
    let asked = s3.seen().len() - before;
    assert_eq!(asked, 5);

    let b = world.machine("b");
    b.set_up();
    b.ok(&["init", "home"]);
    b.ok(&["add", "from b"]);
    s3.hold_after(2);
    let mut join = cmd(&b, &s3, &["sync", "join", &code]);
    let join = join.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut join = join.spawn().unwrap();
    let began = Instant::now();
    while !s3.is_holding() {
        assert!(join.try_wait().unwrap().is_none(), "it took no second look");
        assert!(began.elapsed() < Duration::from_secs(60), "no second look");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (exit, _, err) = b.run(&["sync"]);
    s3.release();
    let joined = join.wait_with_output().unwrap();
    assert_eq!(exit, 0, "{err}");
    assert!(world.remote().join("HEAD").exists(), "it synced elsewhere");
    let err = String::from_utf8_lossy(&joined.stderr);
    assert!(joined.status.success(), "{err}");
    ok(&b, &s3, &["sync"]);
    assert!(b.export().to_string().contains("from a"));
}

#[test]
fn a_script_without_the_secrets_gets_the_usual_usage_error() {
    let (world, s3) = world("join-script");
    let (_, code) = first(&world, &s3);
    let b = world.machine("b");
    for name in ["TASQX_SYNC_SECRET_ACCESS_KEY", "TASQX_SYNC_PASSPHRASE"] {
        let out = b
            .cmd(&["sync", "join", &code])
            .env("TASQX_SYNC_SECRET_ACCESS_KEY", fake_s3::SECRET)
            .env_remove(name)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{err}");
        assert!(err.contains(name) && !err.contains(&code), "{err}");
        assert!(!b.state_file().exists() && !b.key_file().exists());
    }
}

#[test]
fn a_store_without_r2_has_no_code_and_says_what_to_do() {
    let world = World::new("join-none");
    let a = world.machine("a");
    let (exit, _, err) = a.run(&["sync", "join"]);
    assert_eq!(exit, 2, "{err}");
    assert!(err.contains("tasqx sync join <join-code>"), "{err}");
    a.set_up();
    let (exit, _, err) = a.run(&["sync", "join"]);
    assert_eq!(exit, 2, "{err}");
    assert!(err.contains("choose the same folder"), "{err}");
}
