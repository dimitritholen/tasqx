use std::path::PathBuf;

use super::*;

/// A directory of this test's own, gone when it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tasqx-views-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn views(&self) -> Vec<Value> {
        let text = views_read_in(&self.0).unwrap().unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["views"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn names(&self) -> Vec<String> {
        self.views()
            .iter()
            .map(|view| view["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Save `count` views named after `window`, one at a time.
    fn save_each(&self, window: &str, count: u32) {
        for at in 0..count {
            views_change_in(&self.0, &[view(&format!("{window}-{at}"), at)], &[]).unwrap();
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn view(name: &str, depth: u32) -> Value {
    json!({ "project": "alpha", "name": name, "request": { "depth": depth } })
}

#[test]
fn a_change_touches_only_the_views_it_names() {
    let dir = Scratch::new("own");
    assert_eq!(views_read_in(&dir.0).unwrap(), None);
    let other_project = json!({ "project": null, "name": "A", "later": "kept" });
    views_change_in(
        &dir.0,
        &[view("A", 1), other_project.clone(), view("B", 1)],
        &[],
    )
    .unwrap();

    let text = views_change_in(&dir.0, &[view("A", 3)], &[]).unwrap();
    assert_eq!(views_read_in(&dir.0).unwrap(), Some(text));
    assert_eq!(
        dir.views(),
        [other_project.clone(), view("B", 1), view("A", 3)]
    );

    views_change_in(&dir.0, &[], &[json!({ "project": "alpha", "name": "A" })]).unwrap();
    assert_eq!(dir.views(), [other_project, view("B", 1)]);
    assert!(!dir.0.join(format!("{VIEWS_FILE}.tmp")).exists());
}

#[test]
fn saves_and_deletes_of_two_windows_at_once_are_all_in_the_file() {
    const EACH: u32 = 20;
    let dir = Scratch::new("concurrent");
    let doomed: Vec<Value> = (0..EACH).map(|at| view(&format!("old-{at}"), 1)).collect();
    views_change_in(&dir.0, &doomed, &[]).unwrap();
    std::thread::scope(|scope| {
        for window in ["left", "right"] {
            let dir = &dir;
            scope.spawn(move || dir.save_each(window, EACH));
        }
        scope.spawn(|| {
            for gone in &doomed {
                views_change_in(&dir.0, &[], std::slice::from_ref(gone)).unwrap();
            }
        });
        // A window that opens meanwhile reads a whole file.
        scope.spawn(|| {
            for _ in 0..EACH {
                assert!(dir.names().len() <= 3 * EACH as usize);
            }
        });
    });
    let mut names = dir.names();
    names.sort();
    let mut wanted: Vec<String> = (0..EACH)
        .flat_map(|at| [format!("left-{at}"), format!("right-{at}")])
        .collect();
    wanted.sort();
    assert_eq!(names, wanted);
}

#[test]
fn a_view_changed_in_both_windows_is_as_it_was_saved_last() {
    let dir = Scratch::new("last");
    views_change_in(&dir.0, &[view("A", 1)], &[]).unwrap();
    views_change_in(&dir.0, &[view("A", 2)], &[]).unwrap();
    views_change_in(&dir.0, &[view("A", 3)], &[]).unwrap();
    assert_eq!(dir.views(), [view("A", 3)]);
}

#[test]
fn a_bad_file_is_not_changed_and_is_moved_aside_once() {
    let dir = Scratch::new("bad");
    std::fs::create_dir_all(&dir.0).unwrap();
    for bad in ["{\"schema\":1,", "{\"schema\":2,\"views\":[]}", "[]"] {
        std::fs::write(dir.0.join(VIEWS_FILE), bad).unwrap();
        assert!(views_change_in(&dir.0, &[view("A", 1)], &[]).is_err());
        assert_eq!(views_read_in(&dir.0).unwrap().as_deref(), Some(bad));
    }

    let path = views_quarantine_in(&dir.0, "[]", 42).unwrap().unwrap();
    assert_eq!(path, dir.0.join("graph-views.json.corrupt-42.bak"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[]");
    assert_eq!(dir.views(), [] as [Value; 0]);

    // The other window read the bad file too, and this one saved a view since.
    views_change_in(&dir.0, &[view("A", 1)], &[]).unwrap();
    assert_eq!(views_quarantine_in(&dir.0, "[]", 43).unwrap(), None);
    assert_eq!(dir.names(), ["A"]);
}

#[test]
fn a_backup_never_takes_the_place_of_an_earlier_one() {
    let dir = Scratch::new("backups");
    std::fs::create_dir_all(&dir.0).unwrap();
    let bad = ["first", "second", "third"];
    let kept = bad.map(|text| {
        std::fs::write(dir.0.join(VIEWS_FILE), text).unwrap();
        views_quarantine_in(&dir.0, text, 42).unwrap().unwrap()
    });
    assert_eq!(kept.map(|path| std::fs::read_to_string(path).unwrap()), bad);
}

#[test]
fn a_backup_is_named_when_no_empty_file_can_be_written_after_it() {
    let dir = Scratch::new("half-way");
    // Where the new file is written first, so that write fails.
    std::fs::create_dir_all(dir.0.join(format!("{VIEWS_FILE}.tmp"))).unwrap();
    std::fs::write(dir.0.join(VIEWS_FILE), "bad").unwrap();
    let backup = views_quarantine_in(&dir.0, "bad", 42).unwrap().unwrap();
    assert_eq!(std::fs::read_to_string(backup).unwrap(), "bad");
    assert_eq!(views_read_in(&dir.0).unwrap(), None);
}

#[test]
fn windows_that_take_a_backup_name_at_once_each_get_their_own() {
    let dir = Scratch::new("names");
    std::fs::create_dir_all(&dir.0).unwrap();
    let taken = std::thread::scope(|scope| {
        let windows = [0; 8].map(|_| scope.spawn(|| backup_in(&dir.0, 42).unwrap()));
        windows.map(|window| window.join().unwrap())
    });
    let own: std::collections::HashSet<_> = taken.iter().collect();
    assert_eq!(own.len(), taken.len());
}
