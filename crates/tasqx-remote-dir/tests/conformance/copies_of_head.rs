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
