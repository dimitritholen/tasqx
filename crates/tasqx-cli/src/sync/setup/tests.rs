//! What a setup leaves of the one before it.

use std::path::Path;
use std::process::Command;

use tasqx_core::ErrorCode;

use super::*;
use crate::sync::shared::are_ours;
use crate::sync::state::journal_path;
use crate::sync::tests::{scratch, set_up};

/// A connector that accepts every setting, and does `also` in the store's folder.
/// Another process writes it: a test that starts a child at that moment would
/// hold the file open for writing, and then nobody can run it.
fn connector(dir: &Path, also: &str) -> Connector {
    let program = dir.join("connector");
    let text = format!(
        "#!/bin/sh\ncat > /dev/null\ncd '{}'\n{also}\n",
        dir.display()
    ) + "echo '{\"protocol\":1,\"ok\":true}'\n";
    let written = Command::new("sh")
        .args(["-c", "printf %s \"$1\" > \"$0\" && chmod +x \"$0\""])
        .arg(&program)
        .arg(text)
        .status();
    assert!(written.unwrap().success());
    Connector::new(program, dir.join("tasks.db.sync.remotes").join("fake"))
}

/// Task #315: the report was gone, though the connection it speaks of was back.
#[test]
fn a_setup_that_is_put_back_keeps_the_last_report() {
    let dir = scratch("setup-report");
    let store = dir.join("tasks.db");
    write_state(&state_path(&store), &set_up()).unwrap();
    let report = dir.join("tasks.db.sync.auto.json");
    std::fs::write(&report, "{}").unwrap();
    let set_up_with = |connector: &Connector| {
        let values = remote::Values::new();
        apply_setup(&store, "fake", connector, &[], values, "words".into())
    };

    // Its journal cannot be removed, which is the last step.
    let stuck = "rm tasks.db.sync.setup && mkdir tasks.db.sync.setup";
    let failed = set_up_with(&connector(&dir, stuck)).unwrap_err();
    assert_eq!(failed.code, ErrorCode::Internal, "{failed}");
    let state = read_state(&state_path(&store)).unwrap();
    assert_eq!(state, Some(set_up()), "it is put back");
    assert!(report.exists(), "and so is what it did last");

    std::fs::remove_dir(journal_path(&store)).unwrap();
    set_up_with(&connector(&dir, "")).unwrap();
    assert!(!report.exists(), "of another connection");
}

/// D374, review round 1: the settings of `dir` are from another store that is
/// gone. A setup that is put back at its last step gives the state a later time
/// than theirs, which must not make them those of this store.
#[test]
fn a_setup_that_is_put_back_does_not_make_the_shared_settings_its_own() {
    let dir = scratch("setup-shared");
    let store = dir.join("tasks.db");
    let old = State {
        connector: "dir".into(),
        kept_in: KeptIn::Shared,
        ..set_up()
    };
    write_state(&state_path(&store), &old).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let settings = KeptIn::Shared.dir(&store, "dir").unwrap();
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("config.json"), r#"{"path":"/b"}"#).unwrap();
    assert!(!are_ours(&store, &old).unwrap());

    let stuck = connector(&dir, "rm tasks.db.sync.setup && mkdir tasks.db.sync.setup");
    let values = remote::Values::new();
    apply_setup(&store, "fake", &stuck, &[], values, "words".into()).unwrap_err();
    let state = read_state(&state_path(&store)).unwrap().expect("a state");
    assert_eq!(state, old, "it is put back");
    assert!(!are_ours(&store, &state).unwrap());
}
