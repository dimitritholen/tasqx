//! A cloud client brings files in any order. A snapshot that no file names yet
//! can be another computer's, on its way before the copy of HEAD that names it
//! (D361).

use super::*;

/// Put a snapshot in the folder that no file names.
fn unnamed(remote: &Path, bytes: &[u8]) -> PathBuf {
    let file = blob(remote, &plant(remote, "pointer", bytes));
    std::fs::remove_file(remote.join("pointer")).unwrap();
    file
}

fn push_after(c: &Connector, work: &Path, bytes: &str, head: &mut String) {
    *head = version(push_bytes(c, work, bytes.as_bytes(), Some(head)));
}

/// Make the last push one of the day before, for what the connector noted.
fn a_day_passes(work: &Path) {
    let file = work.join("state").join("unnamed.json");
    let mut noted: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for known in noted["snapshots"].as_object_mut().unwrap().values_mut() {
        if let Some(last) = known.pointer_mut("/unnamed/last") {
            *last = (last.as_u64().unwrap() - 1).into();
        }
    }
    std::fs::write(&file, noted.to_string()).unwrap();
}

/// Some clients give a file the time it was made, which can be long ago for a
/// computer that was off, and others the time it arrived. Clocks differ too.
#[test]
fn a_snapshot_that_no_pointer_names_yet_survives_a_push_whatever_its_time() {
    let day = std::time::Duration::from_secs(24 * 3600);
    let now = std::time::SystemTime::now();
    for (label, time) in [("made", now - day * 400), ("ahead", now + day * 400)] {
        let (work, remote, c) = configured(label);
        let mut head = version(push_bytes(&c, &work, b"first", None));
        let theirs = unnamed(&remote, b"theirs");
        let file = std::fs::File::options().write(true).open(&theirs).unwrap();
        file.set_modified(time).unwrap();
        drop(file);
        for i in 0..8 {
            push_after(&c, &work, &format!("blob {i}"), &mut head);
        }
        assert!(theirs.exists(), "{label}: pruned");
        // Its copy of HEAD arrives, and nothing is lost.
        let copy = plant(&remote, "HEAD-DESKTOP-B", b"theirs");
        assert_eq!(pulled(&c, &work), vec![head, copy], "{label}");
    }
}

#[test]
fn a_snapshot_that_stays_unnamed_is_pruned_after_a_week_of_pushes() {
    let (work, remote, c) = configured("unnamed-old");
    let mut head = version(push_bytes(&c, &work, b"first", None));
    let theirs = unnamed(&remote, b"theirs");
    for day in 0..7 {
        push_after(&c, &work, &format!("day {day}"), &mut head);
        assert!(theirs.exists(), "gone on day {day}");
        a_day_passes(&work);
    }
    push_after(&c, &work, "day 7", &mut head);
    assert!(!theirs.exists(), "still there");
}

/// The notes are about one folder. In another one the same snapshot is new.
#[test]
fn another_folder_starts_its_own_week() {
    let (work, remote, c) = configured("unnamed-moved");
    let mut head = version(push_bytes(&c, &work, b"first", None));
    unnamed(&remote, b"theirs");
    for day in 0..7 {
        push_after(&c, &work, &format!("day {day}"), &mut head);
        a_day_passes(&work);
    }
    let elsewhere = work.join("elsewhere");
    c.configure(&values(&elsewhere)).unwrap();
    let mut head = version(push_bytes(&c, &work, b"first", None));
    let theirs = unnamed(&elsewhere, b"theirs");
    push_after(&c, &work, "second", &mut head);
    assert!(theirs.exists());
}
