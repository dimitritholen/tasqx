//! The second copies of HEAD that a sync client makes, and a HEAD that is not
//! there: what is merged, what is kept, and what is refused (D352).

use super::folders::{Holds, A, B, FOLDERS};
use super::*;

/// OneDrive puts the computer's name behind the file's: the copy is merged and
/// superseded like the others', and its blob outlives every push before that.
#[test]
fn a_onedrive_copy_of_head_is_pulled_kept_and_then_superseded() {
    let (work, remote, c) = configured("onedrive");
    let mut head = version(push_bytes(&c, &work, b"this machine", None));
    let other = plant(&remote, "HEAD-DESKTOP-B", b"machine b");
    for i in 0..6 {
        let next = format!("blob {i}");
        head = version(push_bytes(&c, &work, next.as_bytes(), Some(&head)));
    }
    assert!(
        blob(&remote, &other).exists(),
        "pruned before it was merged"
    );
    assert_eq!(pulled(&c, &work), vec![head.clone(), other]);
    version(push_bytes(&c, &work, b"merged", Some(&head)));
    assert!(!remote.join("HEAD-DESKTOP-B").exists());
}

/// A match is merged and deleted, so a file that is not a pointer, or whose
/// name no computer has, is neither. Its blob stays all the same.
#[test]
fn a_file_that_only_looks_like_a_onedrive_copy_is_left_alone() {
    let (work, remote, c) = configured("onedrive-look-alikes");
    let mut head = version(push_bytes(&c, &work, b"this machine", None));
    std::fs::write(remote.join("HEAD-notes"), "remember the milk").unwrap();
    let named = ["HEAD-", "HEAD-pc.txt", "HEAD-my copy", "HEAD.bak"];
    let blobs = named.map(|name| plant(&remote, name, name.as_bytes()));
    assert_eq!(pulled(&c, &work), vec![head.clone()]);
    for i in 0..6 {
        let next = format!("blob {i}");
        head = version(push_bytes(&c, &work, next.as_bytes(), Some(&head)));
    }
    for (name, hash) in named.iter().zip(blobs) {
        assert!(remote.join(name).exists(), "{name}");
        assert!(blob(&remote, &hash).exists(), "the blob of {name}");
    }
    assert!(remote.join("HEAD-notes").exists());
    let kept = std::fs::read_dir(remote.join("snapshots")).unwrap().count();
    assert_eq!(kept, 5 + named.len(), "the notes stopped the pruning");
}

/// What a copy that is still arriving names is unknown, so nothing is known to
/// be unneeded.
#[test]
fn a_copy_that_is_still_arriving_stops_pruning() {
    for (label, name) in [
        ("arriving-onedrive", "HEAD-DESKTOP-B"),
        ("arriving-icloud", ".HEAD 2.icloud"),
    ] {
        let (work, remote, c) = configured(label);
        let mut head = version(push_bytes(&c, &work, b"first", None));
        let first = head.clone();
        std::fs::write(remote.join(name), "").unwrap();
        for i in 0..6 {
            let next = format!("blob {i}");
            head = version(push_bytes(&c, &work, next.as_bytes(), Some(&head)));
        }
        assert!(blob(&remote, &first).exists(), "{label}: pruned");
    }
}

/// HEAD is gone for good, and a copy of it still names a whole snapshot: pull
/// hands that back, and the push that merged it writes HEAD again.
#[test]
fn a_readable_copy_stands_in_for_a_head_that_is_gone() {
    let (work, remote, c) = configured("stand-in");
    let head = version(push_bytes(&c, &work, b"first", None));
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    let b = plant(&remote, "HEAD (pc's conflicted copy 2026-12-22)", b"b");
    let c2 = plant(&remote, "HEAD-DESKTOP-B", b"c");
    assert_eq!(pulled(&c, &work), vec![b.clone(), c2]);
    // Nobody who has not pulled it may write over it.
    let none = push_bytes(&c, &work, b"new", None);
    assert!(matches!(none, PushOutcome::Conflict));
    let stale = push_bytes(&c, &work, b"new", Some(&head));
    assert!(matches!(stale, PushOutcome::Conflict));

    let merged = version(push_bytes(&c, &work, b"merged", Some(&b)));
    assert_eq!(pulled(&c, &work), vec![merged]);
    assert!(blob(&remote, &head).exists(), "pruned on partial knowledge");
}

#[test]
fn a_copy_that_stands_in_without_its_snapshot_is_not_an_empty_remote() {
    let (work, remote, c) = configured("stand-in-torn");
    version(push_bytes(&c, &work, b"first", None));
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    let b = plant(&remote, "HEAD 2", b"b");
    std::fs::remove_file(blob(&remote, &b)).unwrap();
    let msg = c.pull(&work.join("out")).unwrap_err().to_string();
    assert!(msg.contains("not fully synced yet"), "{msg}");
}

/// Not every computer has every task, and the folder may be the last copy.
#[test]
fn a_copy_that_stays_incomplete_gets_a_way_out_that_deletes_nothing() {
    for missing in ["HEAD", "snapshots"] {
        let (work, remote, c) = configured("way-out");
        let head = version(push_bytes(&c, &work, b"first", None));
        match missing {
            "HEAD" => std::fs::remove_file(remote.join("HEAD")).unwrap(),
            _ => std::fs::remove_file(blob(&remote, &head)).unwrap(),
        }
        let msg = c.pull(&work.join("out")).unwrap_err().to_string();
        assert!(msg.contains("not fully synced yet"), "{msg}");
        assert!(msg.contains("keep this folder as it is"), "{msg}");
        assert!(msg.contains("the newest tasks"), "{msg}");
        assert!(msg.contains("in a new folder"), "{msg}");
        assert!(!msg.contains("empty the folder"), "{msg}");
    }
}

/// `history` is a name that other programs use too.
#[test]
fn a_history_of_something_else_is_refused_and_never_written_over() {
    let (work, remote, c) = configured("foreign-history");
    let file = remote.join("history");
    std::fs::write(&file, "ls -la\ncd ..\n").unwrap();
    let outgoing = work.join("outgoing");
    std::fs::write(&outgoing, b"first").unwrap();
    let Configured::Rejected(error) = c.configure(&values(&remote)).unwrap() else {
        panic!("setup took the folder");
    };
    for msg in [
        error,
        c.pull(&work.join("out")).unwrap_err().to_string(),
        c.push(&outgoing, None).unwrap_err().to_string(),
    ] {
        assert!(msg.contains(&file.display().to_string()), "{msg}");
        assert!(msg.contains("move it"), "{msg}");
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"ls -la\ncd ..\n");
}

#[test]
fn a_push_that_is_refused_before_it_uploads_leaves_no_blob() {
    let (work, remote, c) = configured("refused");
    version(push_bytes(&c, &work, b"first", None));
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    let outgoing = work.join("outgoing");
    std::fs::write(&outgoing, b"second").unwrap();
    c.push(&outgoing, None).unwrap_err();
    assert!(!blob(&remote, &sha(b"second")).exists());
}

/// What the upload wrote can be what another file names by now, and a folder
/// that cannot be read does not say so. It goes when nothing names it for a week (D361).
#[test]
fn a_push_that_is_refused_after_its_upload_deletes_nothing() {
    for (label, moved) in [("late-conflict", true), ("late-unreadable", false)] {
        let (work, remote, c) = configured(label);
        let head = version(push_bytes(&c, &work, b"first", None));
        std::fs::write(remote.join("lock"), b"").unwrap();
        let outgoing = work.join("late");
        std::fs::write(&outgoing, b"second").unwrap();
        let push = std::thread::spawn(move || c.push(&outgoing, Some(&head)));
        let uploaded = blob(&remote, &sha(b"second"));
        while !uploaded.exists() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        plant(&remote, "HEAD-DESKTOP-B", b"second");
        if moved {
            plant(&remote, "HEAD", b"third");
        } else {
            std::fs::remove_file(remote.join("HEAD")).unwrap();
            std::fs::write(remote.join(".HEAD.icloud"), b"x").unwrap();
        }
        // The push breaks a stale lock itself. One deleted from here can still
        // be in the way for a moment on Windows.
        let lock = std::fs::File::options()
            .write(true)
            .open(remote.join("lock"))
            .unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        lock.set_modified(old).unwrap();
        drop(lock);
        let end = push.join().unwrap();
        assert_eq!(matches!(end, Ok(PushOutcome::Conflict)), moved, "{label}");
        assert!(uploaded.exists(), "{label}: the named blob is gone");
    }
}

/// The table that setup's own look at a folder is held to as well.
#[test]
fn a_folder_is_read_as_the_shared_table_says() {
    for folder in FOLDERS {
        let (work, remote, c) = configured(folder.label);
        std::fs::create_dir_all(remote.join("snapshots")).unwrap();
        for (name, text) in folder.files {
            std::fs::write(remote.join(name), text).unwrap();
        }
        for (name, text) in folder.snapshots {
            std::fs::write(blob(&remote, name), text).unwrap();
        }
        let holds = match c.pull(&work.join("out")) {
            Ok(snapshots) => match snapshots.first().map(|s| s.version.as_str()) {
                None => Holds::Nothing,
                Some(A) => Holds::Copy(A),
                Some(_) => Holds::Copy(B),
            },
            Err(e) if e.to_string().contains("not fully synced yet") => Holds::Part,
            Err(_) => Holds::Foreign,
        };
        assert_eq!(holds, folder.holds, "{}", folder.label);
    }
}

/// A cloud client can deliver a snapshot before the HEAD that names it. The
/// first push here does not know that one, so it does not delete it.
#[test]
fn a_first_push_deletes_no_snapshot_it_does_not_know() {
    let (work, remote, c) = configured("blob-first");
    let theirs = plant(&remote, "HEAD", b"theirs");
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    version(push_bytes(&c, &work, b"ours", None));
    assert!(blob(&remote, &theirs).exists());
}
