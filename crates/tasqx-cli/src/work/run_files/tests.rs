use super::*;

const SESSION: &str = "0199f0e2-0000-7000-8000-00000000000a";

/// A folder of the test's own to run the sweep in.
fn folder() -> tempfile::TempDir {
    tempfile::tempdir().expect("a scratch folder")
}

fn context_in(folder: &Path, session: &str) -> PathBuf {
    folder.join(format!("{PREFIX}{session}.md"))
}

/// A run that still has its files keeps them, also when it is this process
/// that looks; a dropped one takes both along.
#[test]
fn a_live_run_keeps_its_files_and_removes_both_when_it_ends() {
    let dir = folder();
    let context = context_in(dir.path(), SESSION);
    let files = RunFiles::write(&context, "the brief", true).expect("written");
    let sessions = files.sessions.clone().expect("a sessions file");

    remove_dead(dir.path());
    assert_eq!(
        std::fs::read_to_string(&context).expect("kept"),
        "the brief"
    );
    assert!(sessions.exists());

    drop(files);
    assert!(!context.exists() && !sessions.exists());
}

/// What a killed run leaves is the same two files with nobody holding them.
#[test]
fn the_files_of_a_dead_run_go() {
    let dir = folder();
    let context = context_in(dir.path(), SESSION);
    let sessions = context.with_extension("sessions");
    std::fs::write(&context, "the brief").unwrap();
    std::fs::write(&sessions, "").unwrap();
    remove_dead(dir.path());
    assert!(!context.exists() && !sessions.exists());
}

/// Only a run's own name is one: whoever made the others, it was not a run of
/// this version. An empty context is a run that is just starting.
#[test]
fn every_other_name_and_an_empty_context_stay() {
    let dir = folder();
    let other = "0199f0e2-0000-7000-8000-00000000000b";
    let names = [
        format!("tasqx-work-{SESSION}.md"),
        format!("{PREFIX}{SESSION}.md.bak"),
        format!("{PREFIX}{SESSION}.txt"),
        format!("{PREFIX}{SESSION}.sessions"),
        format!("{PREFIX}{}.md", SESSION.to_uppercase()),
        format!("{PREFIX}{}.md", SESSION.replace('-', "0")),
        format!("{PREFIX}notes.md"),
        format!("{PREFIX}.md"),
        format!("my-{PREFIX}{SESSION}.md"),
        "notes.md".to_string(),
    ];
    for name in &names {
        std::fs::write(dir.path().join(name), "mine").unwrap();
    }
    std::fs::write(context_in(dir.path(), other), "").unwrap();
    std::fs::create_dir(context_in(
        dir.path(),
        "0199f0e2-0000-7000-8000-00000000000c",
    ))
    .unwrap();
    remove_dead(dir.path());
    let left = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(left, names.len() + 2);
}

/// A link with a run's name is not one, and what it points at is not touched.
#[cfg(unix)]
#[test]
fn a_link_is_left_and_not_followed() {
    let dir = folder();
    let target = dir.path().join("precious.txt");
    std::fs::write(&target, "precious").unwrap();
    let link = context_in(dir.path(), SESSION);
    std::os::unix::fs::symlink(&target, &link).unwrap();
    remove_dead(dir.path());
    assert!(link.symlink_metadata().is_ok() && target.exists());
}

/// A planted file is refused, not written into, and stays.
#[test]
fn a_run_never_writes_over_a_file_that_is_there() {
    let dir = folder();
    let context = context_in(dir.path(), SESSION);
    std::fs::write(&context, "planted").unwrap();
    assert!(RunFiles::write(&context, "the brief", false).is_err());
    assert_eq!(std::fs::read_to_string(&context).unwrap(), "planted");
}
