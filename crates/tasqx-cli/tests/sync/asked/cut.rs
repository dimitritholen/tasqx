//! A setup that is cancelled or killed on its way leaves the old connection or
//! the new one, never a mix (D337).

use std::time::{Duration, Instant};

use serde_json::Value;

use super::{connection_of, is_empty, Case, Going, Ran, OLD};
use crate::held::kill_with_connector;
use crate::join::files;
use crate::tree::Tree;
use crate::world::{Machine, PASSPHRASE};

/// The exit code of a run that ended because its daemon did.
const GAVE_WAY: i32 = 75;

/// A save on `m` through the bucket, waiting in its request number `at`: the
/// look has two, and the third is of the write.
fn held_save(case: &Case, m: &Machine, at: usize) -> Going {
    let look = case.look(m);
    let s3 = case.s3.as_ref().unwrap();
    s3.hold_after(at);
    let going = case.start(m, &case.save(PASSPHRASE, &look));
    wait_until(|| s3.is_holding());
    going
}

fn wait_until(it_is: impl Fn() -> bool) {
    let began = Instant::now();
    while !it_is() {
        assert!(began.elapsed() < Duration::from_secs(60), "it never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// That `m` syncs with one place, with the passphrase of that place, and with
/// which.
fn whole(case: &Case, m: &Machine) -> Value {
    let now = case.look(m)["now"].clone();
    let name = m.dir.file_name().unwrap().to_string_lossy();
    let passphrase = if now == case.old(&name) {
        OLD
    } else {
        assert_eq!(now, case.shown());
        PASSPHRASE
    };
    assert_eq!(std::fs::read_to_string(m.key_file()).unwrap(), passphrase);
    assert!(!m.dir.join("tasks.db.sync.setup").exists());
    case.ok(m, &["sync"]);
    now
}

#[test]
fn a_cancelled_look_ends_at_once_and_changes_nothing() {
    for case in Case::both("asked-cancel") {
        case.first("a");
        let b = case.elsewhere("b");
        // A look that takes long: a slow bucket, a copy that is still arriving.
        match &case.s3 {
            Some(s3) => s3.hold_after(0),
            None => std::fs::remove_file(case.world.remote().join("HEAD")).unwrap(),
        }
        let before = (connection_of(&b), files(&case.world.remote()));
        let temp = case.world.root.join("temp");
        std::fs::create_dir(&temp).unwrap();
        let going = case.start_with(&b, &case.about("look"), |cmd| {
            for name in ["TMP", "TEMP", "TMPDIR"] {
                cmd.env(name, &temp);
            }
        });
        match &case.s3 {
            Some(s3) => {
                wait_until(|| s3.is_holding());
                assert!(!is_empty(&temp), "it reads the copy in a folder of its own");
            }
            None => std::thread::sleep(Duration::from_secs(1)),
        }
        let began = Instant::now();
        let ran = going.cancelled();
        assert_eq!(ran.code, Some(GAVE_WAY), "{}", ran.said());
        assert!(began.elapsed() < Duration::from_secs(10));
        assert!(is_empty(&temp), "it left what it had read");
        assert_eq!((connection_of(&b), files(&case.world.remote())), before);
    }
}

/// End a save in each of its requests with `end`: the old connection is left.
fn cut_at_each_step(tag: &str, end: impl Fn(Going)) {
    for at in 0..=2 {
        let case = Case::bucket(&format!("{tag}-{at}"));
        case.first("a");
        let b = case.elsewhere("b");
        let going = held_save(&case, &b, at);
        let in_the_write = b.dir.join("tasks.db.sync.setup").exists();
        assert_eq!(in_the_write, at == 2, "request {at}");
        end(going);
        case.s3.as_ref().unwrap().release();
        assert_eq!(whole(&case, &b), case.old("b"), "request {at}");
    }
}

#[test]
fn a_save_that_is_cancelled_at_a_step_keeps_the_old_connection() {
    cut_at_each_step("asked-stopped", |going| {
        let ran = going.cancelled();
        assert_eq!(ran.code, Some(GAVE_WAY), "{}", ran.said());
    });
}

#[test]
fn a_save_that_is_killed_at_a_step_keeps_the_old_connection() {
    cut_at_each_step("asked-killed", |going| kill_with_connector(going.child));
}

#[test]
fn a_connector_that_is_killed_at_a_step_fails_the_save_and_changes_nothing() {
    cut_at_each_step("asked-connector", |going| {
        Tree::under(&going.child).end();
        let ran = going.ends();
        assert!(
            ran.code != Some(0) && ran.code != Some(GAVE_WAY),
            "{}",
            ran.said()
        );
    });
}

/// A write that has begun when the daemon goes is finished, and says so.
#[test]
fn a_write_that_has_begun_is_finished_when_the_daemon_goes() {
    let case = Case::bucket("asked-begun");
    case.first("a");
    let b = case.elsewhere("b");
    let Going { child, stdin } = held_save(&case, &b, 2);
    drop(stdin);
    std::thread::sleep(Duration::from_millis(300));
    case.s3.as_ref().unwrap().release();
    let out = child.wait_with_output().unwrap();
    let ran = Ran {
        code: out.status.code(),
        out: String::from_utf8(out.stdout).unwrap(),
        err: String::from_utf8(out.stderr).unwrap(),
    };
    assert_eq!(ran.answer()["joined"], true);
    assert_eq!(whole(&case, &b), case.shown());
}

/// Kill saves right after their journal is on disk, until three were surely cut
/// off in the write.
fn killed_in_the_write(case: &Case) {
    case.first("a");
    let mut cut_off = 0;
    for round in 1..=20 {
        let b = case.elsewhere(&format!("b{round}"));
        let journal = b.dir.join("tasks.db.sync.setup");
        let save = case.save(PASSPHRASE, &case.look(&b));
        let mut going = case.start(&b, &save);
        while !journal.exists() && going.child.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        kill_with_connector(going.child);
        let was_cut_off = journal.exists();
        let now = whole(case, &b);
        if was_cut_off {
            assert_eq!(now, case.old(&format!("b{round}")));
            cut_off += 1;
        }
        if cut_off == 3 {
            return;
        }
    }
    panic!("only {cut_off} saves were killed in the write");
}

#[test]
fn a_save_to_a_folder_that_is_killed_in_its_write_keeps_the_old_connection() {
    killed_in_the_write(&Case::folder("asked-kill-dir"));
}

#[test]
fn a_save_to_a_bucket_that_is_killed_in_its_write_keeps_the_old_connection() {
    killed_in_the_write(&Case::bucket("asked-kill-r2"));
}
