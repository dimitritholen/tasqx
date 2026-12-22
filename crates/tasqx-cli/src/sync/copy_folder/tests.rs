use super::super::tests::scratch;
use super::*;

const VERSION: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n";

const QUICK: Patience = Patience {
    limit: Duration::from_millis(80),
    pause: Duration::from_millis(5),
    quiet: Duration::from_millis(20),
    read: |path| std::fs::read(path),
};

/// Somebody who waits: whether that was said, and what happens then.
#[derive(Default)]
struct Waits<'a> {
    said: bool,
    then: Option<&'a dyn Fn()>,
    stops: bool,
}

impl Waiting for Waits<'_> {
    fn begun(&mut self) {
        self.said = true;
        if let Some(then) = self.then {
            then();
        }
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        while !done(Duration::from_millis(5)) {
            if self.said && self.stops {
                return Err(ApiError::bad_request("setup cancelled"));
            }
        }
        Ok(())
    }
}

/// The snapshot that [`VERSION`] names, in `root`.
fn snapshot(root: &Path) {
    let dir = root.join("snapshots");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(VERSION.trim()), "abc").unwrap();
}

fn put(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
}

fn settled(root: &Path, patience: Patience) -> (Held, bool) {
    let mut person = Waits::default();
    let held = settle(root, patience, &mut person).unwrap();
    (held, person.said)
}

/// What a folder with these files holds, and whether the wait was said.
fn held(tag: &str, files: &[(&str, &str)], patience: Patience) -> (Held, bool) {
    let root = scratch(tag);
    put(&root, files);
    settled(&root, patience)
}

/// The same for a folder that has the snapshot too.
fn held_whole(tag: &str, files: &[(&str, &str)], patience: Patience) -> (Held, bool) {
    let root = scratch(tag);
    put(&root, files);
    snapshot(&root);
    settled(&root, patience)
}

#[test]
fn a_folder_that_is_absent_empty_or_holds_only_clutter_holds_nothing() {
    assert_eq!(held("copy-empty", &[], QUICK), (Held::Nothing, false));
    let clutter = [("desktop.ini", "x"), (".DS_Store", "x")];
    assert_eq!(held("copy-clutter", &clutter, QUICK).0, Held::Nothing);
    let absent = scratch("copy-absent").join("not/there");
    assert_eq!(settled(&absent, QUICK).0, Held::Nothing);
}

#[test]
fn a_copy_is_told_from_the_files_of_something_else() {
    let copy = [("HEAD", VERSION), ("history", VERSION)];
    assert_eq!(held_whole("copy-there", &copy, QUICK), (Held::Copy, false));
    let git = [("HEAD", "ref: refs/heads/main\n"), ("config", "")];
    assert_eq!(held("copy-git", &git, QUICK).0, Held::Other);
    assert_eq!(held("copy-photo", &[("a.jpg", "x")], QUICK).0, Held::Other);
}

/// None of these is a new folder: taken for one, setup would propose a new
/// passphrase for a copy that is there.
#[test]
fn a_copy_that_is_not_all_here_is_neither_absent_nor_empty() {
    for (i, sign) in [
        "snapshots",
        ".HEAD.icloud",
        "HEAD (pc's conflicted copy 2026-12-22)",
    ]
    .iter()
    .enumerate()
    {
        let (held, said) = held(&format!("copy-part-{i}"), &[(sign, "x")], QUICK);
        assert!(matches!(held, Held::Arriving(_)), "{sign}: {held:?}");
        assert!(said, "{sign}: the wait was not said");
    }
    let (history, _) = held("copy-history", &[("history", VERSION)], QUICK);
    assert!(matches!(history, Held::Arriving(_)), "{history:?}");
    let (empty, _) = held("copy-zero", &[("HEAD", "")], QUICK);
    assert!(matches!(empty, Held::Arriving(_)), "{empty:?}");
}

/// The first sync would refuse it, long after setup said that all is well.
#[test]
fn a_head_whose_snapshot_is_missing_is_waited_for_and_named() {
    let files = [("HEAD", VERSION), ("history", VERSION)];
    let (Held::Arriving(why), true) = held("copy-no-blob", &files, QUICK) else {
        panic!("taken for a whole copy");
    };
    assert!(
        why.contains("the snapshot that its file HEAD names"),
        "{why}"
    );
}

/// As `tasqx-remote-dir` reads them.
#[test]
fn a_second_head_stands_in_and_a_foreign_file_is_no_sign() {
    for (i, name) in ["HEAD-DESKTOP-B", "HEAD 2", "HEAD (conflicted copy 1)"]
        .iter()
        .enumerate()
    {
        let tag = format!("copy-second-{i}");
        assert_eq!(held_whole(&tag, &[(name, VERSION)], QUICK).0, Held::Copy);
    }
    let coming = [("HEAD 2", VERSION), (".HEAD.icloud", "x")];
    let (held_, _) = held_whole("copy-coming", &coming, QUICK);
    assert!(matches!(held_, Held::Arriving(_)), "{held_:?}");
    for (name, text) in [("history", "ls -la\n"), ("HEAD-notes", "milk")] {
        let tag = format!("copy-foreign-{name}");
        assert_eq!(held(&tag, &[(name, text)], QUICK).0, Held::Other, "{name}");
    }
}

#[test]
fn the_wait_ends_as_soon_as_the_person_stops_it() {
    let root = scratch("copy-stopped");
    std::fs::write(root.join(".HEAD.icloud"), "x").unwrap();
    let patience = Patience {
        limit: Duration::from_secs(20),
        ..QUICK
    };
    let mut person = Waits {
        stops: true,
        ..Waits::default()
    };
    let began = Instant::now();
    let stopped = settle(&root, patience, &mut person).unwrap_err();
    assert!(matches!(stopped, Stopped::Cancelled(_)), "{stopped:?}");
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_file_that_is_only_online_is_waited_for_and_then_named() {
    let files = [("HEAD", VERSION)];
    let offline = Patience {
        read: |_| Err(io::Error::other("the cloud file provider is not running")),
        ..QUICK
    };
    let Held::Arriving(why) = held("copy-offline", &files, offline).0 else {
        panic!("a HEAD that cannot be read was taken for something else");
    };
    assert!(why.contains("provider is not running"), "{why}");

    // A download that never ends does not keep setup.
    let stuck = Patience {
        read: |path| {
            std::thread::sleep(Duration::from_secs(5));
            std::fs::read(path)
        },
        ..QUICK
    };
    let began = Instant::now();
    let (held_, said) = held("copy-stuck", &files, stuck);
    assert!(matches!(held_, Held::Arriving(_)) && said, "{held_:?}");
    assert!(began.elapsed() < Duration::from_secs(3));

    // One that ends within the limit is a copy.
    let slow = Patience {
        limit: Duration::from_secs(5),
        read: |path| {
            std::thread::sleep(Duration::from_millis(60));
            std::fs::read(path)
        },
        ..QUICK
    };
    assert_eq!(held_whole("copy-slow", &files, slow), (Held::Copy, true));
}

#[test]
fn a_copy_that_arrives_during_the_wait_is_found() {
    let root = scratch("copy-arrives");
    std::fs::write(root.join("history"), VERSION).unwrap();
    let patience = Patience {
        limit: Duration::from_secs(5),
        ..QUICK
    };
    let head = root.join("HEAD");
    let arrive = || {
        snapshot(&root);
        std::fs::write(&head, VERSION).unwrap();
    };
    let mut person = Waits {
        then: Some(&arrive),
        ..Waits::default()
    };
    assert_eq!(settle(&root, patience, &mut person).unwrap(), Held::Copy);
}

#[test]
fn a_folder_that_setup_made_goes_when_setup_does_not_finish() {
    let root = scratch("copy-made");
    let new = root.join(OWN_FOLDER);
    drop(make_writable(&new).unwrap());
    assert!(!new.exists(), "a setup that stopped left its folder");
    make_writable(&new).unwrap().keep();
    assert!(new.is_dir());
    assert_eq!(std::fs::read_dir(&new).unwrap().count(), 0, "the probe");
    drop(make_writable(&new).unwrap());
    assert!(new.is_dir(), "it was there before");
}

#[test]
fn a_folder_that_takes_no_file_is_refused_with_the_reason() {
    let root = scratch("copy-refused");
    let file = root.join("file");
    std::fs::write(&file, "x").unwrap();
    let why = make_writable(&file.join(OWN_FOLDER)).unwrap_err();
    assert!(
        why.contains("tasqx cannot make") && why.contains("os error"),
        "{why}"
    );
}

#[cfg(unix)]
#[test]
fn a_read_only_folder_is_refused_with_the_reason() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("copy-readonly");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes everywhere.
    if std::fs::write(root.join("as-root"), "").is_ok() {
        return;
    }
    let why = make_writable(&root).unwrap_err();
    assert!(why.contains("tasqx cannot write in"), "{why}");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn only_a_folder_with_other_files_is_in_use() {
    let root = scratch("copy-in-use");
    assert!(!is_in_use(&root) && !is_in_use(&root.join("absent")));
    std::fs::write(root.join("photo.jpg"), "x").unwrap();
    assert!(is_in_use(&root));
    std::fs::write(root.join("HEAD"), VERSION).unwrap();
    assert!(!is_in_use(&root));
}

#[test]
fn a_copy_right_in_a_folder_is_told_by_its_names() {
    let root = scratch("copy-itself");
    std::fs::write(root.join("HEAD"), VERSION).unwrap();
    assert!(!holds_a_copy_itself(&root), "a bare HEAD is anybody's");
    snapshot(&root);
    assert!(holds_a_copy_itself(&root));
    assert!(!holds_a_copy_itself(&root.join("absent")));
}
