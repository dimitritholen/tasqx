use super::*;

fn names(base: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(base)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// What a killed run leaves: a folder with something in it and a lock file that
/// nobody holds.
fn leftover(base: &Path, name: &str) {
    std::fs::create_dir(base.join(name)).unwrap();
    std::fs::write(base.join(name).join("tasks.db"), "x").unwrap();
    std::fs::write(base.join(format!("{name}.lock")), "").unwrap();
}

#[test]
fn a_sweep_removes_what_a_killed_run_left() {
    let base = crate::dir("sweep-dead");
    leftover(&base, "tasqx-t1");
    leftover(&base, "tasqx-t2-7");
    assert!(sweep(&base).is_empty());
    assert_eq!(names(&base), [""; 0]);
}

#[test]
fn a_sweep_leaves_a_run_that_is_still_going() {
    let base = crate::dir("sweep-live");
    let live = Folder::new(&base).unwrap();
    assert!(sweep(&base).is_empty());
    assert!(live.path.is_dir());
    live.remove().unwrap();
    assert_eq!(names(&base), [""; 0]);
}

/// The process that made the folder can be killed while the tests go on.
#[test]
fn a_sweep_leaves_a_folder_that_only_its_tests_still_hold() {
    let base = crate::dir("sweep-held");
    leftover(&base, "tasqx-t3");
    hold(&base.join("tasqx-t3"));
    assert!(sweep(&base).is_empty());
    assert_eq!(names(&base), ["tasqx-t3", "tasqx-t3.lock"]);
}

#[test]
fn a_sweep_touches_no_other_name() {
    let base = crate::dir("sweep-names");
    let others = [
        "tasqx-0123.md",
        "tasqx-t",
        "tasqx-t.lock",
        "tasqx-t12",
        "tasqx-t12x.lock",
        "tasqx-t3-.lock",
        "tasqx-test-9.db.lock",
    ];
    for name in others {
        std::fs::write(base.join(name), "").unwrap();
    }
    assert!(sweep(&base).is_empty());
    assert_eq!(names(&base), others);
}

#[test]
fn a_kept_folder_survives_the_next_sweep() {
    let base = crate::dir("sweep-kept");
    let kept = Folder::new(&base).unwrap().keep();
    assert!(sweep(&base).is_empty());
    assert!(kept.is_dir());
}

#[test]
fn a_taken_name_gets_a_number() {
    let base = crate::dir("taken");
    let first = Folder::new(&base).unwrap();
    let second = Folder::new(&base).unwrap();
    let expected = format!("{}-1", first.path.display());
    assert_eq!(second.path.display().to_string(), expected);
}
