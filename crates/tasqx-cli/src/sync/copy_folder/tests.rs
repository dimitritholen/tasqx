use super::super::tests::scratch;
use super::*;

const VERSION: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n";

const QUICK: Patience = Patience {
    limit: Duration::from_millis(80),
    pause: Duration::from_millis(5),
    quiet: Duration::from_millis(20),
    read: |path| std::fs::read(path),
};

/// What a folder with these files holds, and whether the wait was said.
fn held(tag: &str, files: &[(&str, &str)], patience: Patience) -> (Held, bool) {
    let root = scratch(tag);
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut said = false;
    let held = settle(&root, patience, &mut || said = true).unwrap();
    (held, said)
}

#[test]
fn a_folder_that_is_absent_empty_or_holds_only_clutter_holds_nothing() {
    assert_eq!(held("copy-empty", &[], QUICK), (Held::Nothing, false));
    let clutter = [("desktop.ini", "x"), (".DS_Store", "x")];
    assert_eq!(held("copy-clutter", &clutter, QUICK).0, Held::Nothing);
    let absent = scratch("copy-absent").join("not/there");
    assert_eq!(settle(&absent, QUICK, &mut || ()), Ok(Held::Nothing));
}

#[test]
fn a_copy_is_told_from_the_files_of_something_else() {
    let copy = [("HEAD", VERSION), ("history", VERSION)];
    assert_eq!(held("copy-there", &copy, QUICK), (Held::Copy, false));
    let git = [("HEAD", "ref: refs/heads/main\n"), ("config", "")];
    assert_eq!(held("copy-git", &git, QUICK).0, Held::Other);
    assert_eq!(held("copy-photo", &[("a.jpg", "x")], QUICK).0, Held::Other);
}

/// None of these is a new folder: taken for one, setup would propose a new
/// passphrase for a copy that is there.
#[test]
fn a_copy_that_is_not_all_here_is_neither_absent_nor_empty() {
    for (i, sign) in [
        "history",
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
    let (empty, _) = held("copy-zero", &[("HEAD", "")], QUICK);
    assert!(matches!(empty, Held::Arriving(_)), "{empty:?}");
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
    assert_eq!(held("copy-slow", &files, slow), (Held::Copy, true));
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
    let mut arrive = || std::fs::write(&head, VERSION).unwrap();
    assert_eq!(settle(&root, patience, &mut arrive), Ok(Held::Copy));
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
