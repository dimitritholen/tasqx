use super::*;
use crate::sync::state::write_state;
use crate::sync::tests::{scratch, set_up};

/// The directory of stores that an older tasqx set up, all through `connector`.
struct Shared {
    root: PathBuf,
    connector: &'static str,
}

impl Shared {
    fn new(tag: &str, connector: &'static str) -> Shared {
        let of = Shared {
            root: scratch(tag),
            connector,
        };
        std::fs::create_dir_all(of.dir()).unwrap();
        of
    }

    fn dir(&self) -> PathBuf {
        let store = self.store("a");
        KeptIn::Shared.dir(&store, self.connector).unwrap()
    }

    fn store(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.db"))
    }

    /// A setup of the store `name` that leads to `place`, by 0.19.0 when it is
    /// `marked` and by 0.18.0 when not.
    fn set_up(&self, name: &str, place: &str, marked: Marked) {
        let config = serde_json::json!({ "path": place }).to_string();
        std::fs::write(self.dir().join("config.json"), config).unwrap();
        if marked == Marked::Yes {
            setup_id::renew(&self.dir()).unwrap();
        }
        self.mark(name, marked);
    }

    /// What a sync by hand of that store leaves.
    fn mark(&self, name: &str, marked: Marked) {
        let settings = match marked {
            Marked::Yes => mark(&self.dir(), self.connector).unwrap(),
            Marked::No => None,
        };
        let state = State {
            connector: self.connector.into(),
            kept_in: KeptIn::Shared,
            settings,
            ..set_up()
        };
        write_state(&state_path(&self.store(name)), &state).unwrap();
    }

    fn state(&self, name: &str) -> State {
        let state = read_state(&state_path(&self.store(name)));
        state.unwrap().expect("a state")
    }

    fn are_of(&self, name: &str) -> bool {
        are_ours(&self.store(name), &self.state(name)).unwrap()
    }

    /// The store `name` gets settings of its own, as a setup does.
    fn moves_out(&self, name: &str) {
        let state = self.state(name);
        leave(&self.store(name), &state).unwrap();
        let state = State {
            kept_in: KeptIn::Own,
            ..state
        };
        write_state(&state_path(&self.store(name)), &state).unwrap();
    }

    /// As `d` in `config edit` does.
    fn disconnects(&self, name: &str) {
        leave(&self.store(name), &self.state(name)).unwrap();
        std::fs::remove_file(state_path(&self.store(name))).unwrap();
    }
}

#[test]
fn the_settings_are_those_of_a_store_that_is_alone_with_them() {
    for connector in ["dir", "own"] {
        for marked in [Marked::Yes, Marked::No] {
            let shared = Shared::new(&format!("shared-alone-{connector}-{marked:?}"), connector);
            shared.set_up("a", "/a", marked);
            assert!(shared.are_of("a"), "{connector} {marked:?}");
            // Another connector is no business of this one.
            let state = r#"{"connector":"other"}"#;
            std::fs::write(state_path(&shared.store("c")), state).unwrap();
            // Nor is a store with settings of its own, before or after its setup.
            let state = r#"{"own_connector":"dir"}"#;
            std::fs::write(state_path(&shared.store("d")), state).unwrap();
            assert!(shared.are_of("a"), "{connector} {marked:?}");
        }
    }
}

#[test]
fn of_two_marked_stores_only_the_one_that_was_set_up_last_goes_on() {
    for connector in ["dir", "own"] {
        let shared = Shared::new(&format!("shared-marked-{connector}"), connector);
        shared.set_up("a", "/a", Marked::Yes);
        shared.set_up("b", "/b", Marked::Yes);
        assert_eq!((shared.are_of("a"), shared.are_of("b")), (false, true));
        shared.moves_out("a");
        assert!(
            shared.are_of("b"),
            "a setup of the other one changes nothing"
        );
    }
}

/// A person took both to one place, and each sync said so.
#[test]
fn two_stores_that_both_synced_there_both_go_on() {
    for connector in ["dir", "own"] {
        let shared = Shared::new(&format!("shared-both-{connector}"), connector);
        shared.set_up("a", "/one", Marked::Yes);
        shared.mark("b", Marked::Yes);
        assert!(shared.are_of("a") && shared.are_of("b"));
        shared.disconnects("b");
        assert!(shared.are_of("a"));
    }
}

/// Nobody can tell, and it stays so when the other one is gone.
#[test]
fn of_two_stores_without_a_mark_neither_goes_on() {
    for connector in ["dir", "own"] {
        for way in ["setup", "disconnect"] {
            let shared = Shared::new(&format!("shared-unmarked-{connector}-{way}"), connector);
            shared.set_up("a", "/a", Marked::No);
            shared.set_up("b", "/b", Marked::No);
            // As if both were written at once: the time says nothing then.
            shared.mark("a", Marked::No);
            assert!(!shared.are_of("a") && !shared.are_of("b"));
            match way {
                "setup" => shared.moves_out("b"),
                _ => shared.disconnects("b"),
            }
            assert!(!shared.are_of("a"), "{connector} {way}");
        }
    }
}

/// 0.18.0 set up `b` after 0.19.0 set up `a`: that changes the folder of `dir`,
/// and of another connector nothing that tasqx can see.
#[test]
fn a_mark_is_not_enough_for_an_unknown_place_beside_a_store_without_one() {
    let shared = Shared::new("shared-mixed", "own");
    shared.set_up("a", "/a", Marked::Yes);
    shared.set_up("b", "/b", Marked::No);
    assert!(!shared.are_of("a") && !shared.are_of("b"));
    shared.disconnects("b");
    assert!(!shared.are_of("a"));

    let shared = Shared::new("shared-mixed-dir", "dir");
    shared.set_up("a", "/a", Marked::Yes);
    shared.set_up("b", "/a", Marked::No);
    assert_eq!((shared.are_of("a"), shared.are_of("b")), (true, false));
}

/// A disconnect of 0.18.0 left no file of `b`, and one of 0.19.0 only the id.
#[test]
fn a_store_that_is_gone_is_noticed() {
    for marked in [Marked::No, Marked::Yes] {
        let shared = Shared::new(&format!("shared-gone-{marked:?}"), "dir");
        shared.set_up("a", "/a", Marked::No);
        assert!(shared.are_of("a"));
        let config = shared.dir().join("config.json");
        let first = std::fs::metadata(&config).unwrap().modified().unwrap();
        // Later than the state of `a`, whatever the clock of the disk can tell.
        while std::fs::metadata(&config).unwrap().modified().unwrap() <= first {
            std::thread::sleep(std::time::Duration::from_millis(5));
            shared.set_up("b", "/b", marked);
        }
        std::fs::remove_file(state_path(&shared.store("b"))).unwrap();
        assert!(!shared.are_of("a"), "{marked:?}");
    }
}

#[test]
fn a_state_beside_it_that_cannot_be_read_may_be_of_one_that_shares() {
    let shared = Shared::new("shared-corrupt", "dir");
    shared.set_up("a", "/a", Marked::No);
    std::fs::write(state_path(&shared.store("b")), "{").unwrap();
    assert!(!shared.are_of("a"));
    let e = check(&shared.store("a"), &shared.state("a"), "nothing was synced").unwrap_err();
    assert!(e.message.contains("so nothing was synced"), "{e}");
    assert!(e.message.contains("tasqx sync setup"), "{e}");
}

/// Review round 1: nobody could find the file that was in the way.
#[test]
fn the_refusal_names_each_file_that_is_in_the_way_and_no_other() {
    let said = |shared: &Shared, name: &str| {
        let e = check(
            &shared.store(name),
            &shared.state(name),
            "nothing was synced",
        );
        e.unwrap_err().message
    };
    let shared = Shared::new("shared-named", "own");
    shared.set_up("a", "/a", Marked::Yes);
    shared.set_up("b", "/b", Marked::No);
    shared.mark("c", Marked::Yes);
    std::fs::copy(
        state_path(&shared.store("b")),
        shared.root.join("copy.sync.json"),
    )
    .unwrap();
    std::fs::write(state_path(&shared.store("d")), r#"{"own_connector":"own"}"#).unwrap();
    let of_a = said(&shared, "a");
    assert!(
        of_a.contains("`b.db.sync.json`") && of_a.contains("`copy.sync.json`"),
        "{of_a}"
    );
    for not in ["`a.db", "`c.db", "`d.db"] {
        assert!(!of_a.contains(not), "{not}: {of_a}");
    }
    assert!(said(&shared, "b").contains("`c.db.sync.json`"));

    let shared = Shared::new("shared-named-none", "dir");
    shared.set_up("a", "/a", Marked::No);
    setup_id::renew(&shared.dir()).unwrap();
    assert!(!said(&shared, "a").contains("These files"));
}

/// Review round 1: `leave` is what a setup does first, also one that then fails.
#[test]
fn a_store_that_only_began_to_leave_is_where_it_was() {
    for connector in ["dir", "own"] {
        for marked in [Marked::Yes, Marked::No] {
            let shared = Shared::new(&format!("shared-began-{connector}-{marked:?}"), connector);
            shared.set_up("a", "/a", marked);
            for _ in 0..2 {
                leave(&shared.store("a"), &shared.state("a")).unwrap();
                assert!(shared.are_of("a"), "{connector} {marked:?}");
            }
        }
    }
}

/// Review round 1: `a` was moved in when `b` had left, and nothing said that `b`
/// had been there.
#[test]
fn a_store_that_comes_after_one_that_was_alone_does_not_take_its_settings() {
    for connector in ["dir", "own"] {
        for way in ["setup", "disconnect"] {
            for marked in [Marked::Yes, Marked::No] {
                let tag = format!("shared-after-{connector}-{way}-{marked:?}");
                let shared = Shared::new(&tag, connector);
                shared.set_up("b", "/b", marked);
                match way {
                    "setup" => shared.moves_out("b"),
                    _ => shared.disconnects("b"),
                }
                shared.mark("a", Marked::No);
                assert!(!shared.are_of("a"), "{tag}");
            }
        }
    }
}

/// Review round 2: the id was written before the state, and stood in the way of
/// the store itself when the state could not be written.
#[test]
fn a_store_whose_state_cannot_be_written_does_not_stand_in_its_own_way() {
    let shared = Shared::new("shared-held", "dir");
    shared.set_up("a", "/a", Marked::No);
    let state = shared.state("a");
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        const READ_AND_WRITE: u32 = 3;
        let mut open = std::fs::File::options();
        open.read(true).share_mode(READ_AND_WRITE);
        open.open(state_path(&shared.store("a"))).unwrap()
    };
    #[cfg(unix)]
    let may_write = |mode| {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&shared.root, mode).unwrap();
    };
    #[cfg(unix)]
    may_write(0o500);
    let left = leave(&shared.store("a"), &state);
    #[cfg(windows)]
    drop(held);
    #[cfg(unix)]
    may_write(0o700);
    left.unwrap_err();
    assert_eq!(shared.state("a"), state);
    assert!(shared.are_of("a"));
}

/// The id of the store that stays is its mark for a connector of which tasqx
/// does not know the place.
#[test]
fn a_store_that_leaves_does_not_take_the_id_of_one_that_stays() {
    let shared = Shared::new("shared-stays", "own");
    shared.set_up("b", "/b", Marked::Yes);
    shared.set_up("a", "/a", Marked::Yes);
    let id = setup_id(&shared.dir()).unwrap();
    shared.moves_out("b");
    assert_eq!(setup_id(&shared.dir()).unwrap(), id);
    assert!(shared.are_of("a"));
}
