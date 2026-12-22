use super::*;

fn scratch(label: &str) -> PathBuf {
    let name = format!("tasqx-remote-dir-lock-{label}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A lock at `path` that its push has deleted and that Windows still keeps,
/// because what this returns has it open. Until that is closed, creating the
/// file again is refused with "Access is denied", which is what a push meets
/// that comes while another one gives the lock back.
#[cfg(windows)]
fn given_back_but_still_there(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    std::fs::write(path, "1\n").unwrap();
    let open = std::fs::File::open(path).unwrap();
    let deleted = std::fs::OpenOptions::new()
        .access_mode(DELETE)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
        .unwrap();
    drop(deleted);
    let refused = std::fs::File::create_new(path).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied, "{refused}");
    open
}

#[cfg(windows)]
#[test]
fn a_lock_that_another_push_is_giving_back_is_taken_and_not_refused() {
    let path = scratch("giving-back").join("lock");
    let mut leaving = Some(given_back_but_still_there(&path));
    // Gone at the first pause, however long the machine takes to get there.
    let lock = Lock::take(path.clone(), || drop(leaving.take())).unwrap();
    assert!(leaving.is_none(), "it was never in the way");
    drop(lock);
    assert!(!path.exists());
}

#[cfg(windows)]
#[test]
fn a_folder_that_takes_no_lock_is_refused_within_a_few_seconds() {
    let root = scratch("denied");
    let path = root.join("lock");
    let _never_gone = given_back_but_still_there(&path);
    let started = Instant::now();
    let refusal = Lock::acquire(&root).unwrap_err();
    let start = format!("cannot create {}: ", path.display());
    assert!(refusal.starts_with(&start), "{refusal}");
    assert!(refusal.ends_with("(os error 5)"), "{refusal}");
    assert!(started.elapsed() < WAIT / 3, "{:?}", started.elapsed());
}

/// Only Windows refuses a file that is on its way out like that.
#[cfg(unix)]
#[test]
fn a_folder_that_takes_no_lock_is_refused_at_once() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("denied");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(root.join("probe"), "").is_ok() {
        return; // Root writes anywhere.
    }
    let refusal = Lock::take(root.join("lock"), || panic!("it waited")).unwrap_err();
    assert!(refusal.starts_with("cannot create "), "{refusal}");
}
