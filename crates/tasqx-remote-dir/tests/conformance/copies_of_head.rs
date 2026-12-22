//! The second copies of HEAD that a sync client makes, and a HEAD that is not
//! there: what is merged, what is kept, and what is refused (D352).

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

/// The wait is no way out when HEAD is gone for good.
#[test]
fn a_head_that_stays_away_gets_a_way_out() {
    let (work, remote, c) = configured("way-out");
    version(push_bytes(&c, &work, b"first", None));
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    let msg = c.pull(&work.join("out")).unwrap_err().to_string();
    assert!(msg.contains("deleted files"), "{msg}");
    assert!(msg.contains("on every computer"), "{msg}");
}

/// A file somebody else calls `history` is no proof of an earlier push.
#[test]
fn a_history_without_a_version_is_no_sign_of_a_copy() {
    let (work, remote, c) = configured("foreign-history");
    std::fs::write(remote.join("history"), "ls -la\ncd ..\n").unwrap();
    assert_eq!(pulled(&c, &work), Vec::<String>::new());
    version(push_bytes(&c, &work, b"first", None));
}

#[test]
fn a_push_that_is_refused_leaves_no_blob() {
    let (work, remote, c) = configured("refused");
    version(push_bytes(&c, &work, b"first", None));
    std::fs::remove_file(remote.join("HEAD")).unwrap();
    let outgoing = work.join("outgoing");
    std::fs::write(&outgoing, b"second").unwrap();
    c.push(&outgoing, None).unwrap_err();
    assert!(!blob(&remote, &sha(b"second")).exists());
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
