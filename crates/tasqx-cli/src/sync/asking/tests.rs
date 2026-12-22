use super::super::guided::tests::{plain, Does, Script};
use super::super::prompt::Key;
use super::super::tests::scratch;
use super::*;

const VERSION: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n";

/// `run` with a dialogue that follows `does`, and who was asked.
fn with<T>(does: Vec<Does>, run: impl FnOnce(&Asking, &mut Dialogue) -> T) -> (T, Script) {
    let mut person = Script::new(does);
    let ctx = plain(100);
    let asking = Asking {
        store: Path::new("unused.db"),
        ctx: plain(100),
        env: &|_| None,
    };
    let mut dialogue = Dialogue {
        person: &mut person,
        ctx: &ctx,
    };
    let got = run(&asking, &mut dialogue);
    (got, person)
}

/// A copy that is all here.
fn plant_copy(root: &Path) {
    std::fs::create_dir_all(root.join("snapshots")).unwrap();
    std::fs::write(root.join("snapshots").join(VERSION.trim()), "abc").unwrap();
    std::fs::write(root.join("HEAD"), VERSION).unwrap();
}

fn before(name: &str, path: &Path) -> Result<Before, ApiError> {
    let values = remote::Values::from([("path".into(), path.display().to_string())]);
    with(vec![], |a, d| a.before(d, name, &values)).0
}

#[test]
fn a_folder_with_a_copy_is_told_from_a_new_one_and_a_bucket_is_unknown() {
    let root = scratch("asking-before");
    assert_eq!(before("dir", &root).unwrap(), Before::Nothing);
    plant_copy(&root);
    assert_eq!(before("dir", &root).unwrap(), Before::Copy);
    assert_eq!(before("r2", &root).unwrap(), Before::Unknown);
    assert_eq!(before("dir", Path::new("no")).unwrap(), Before::Nothing);
}

#[test]
fn preparing_leaves_a_copy_as_it_is_and_refuses_the_files_of_something_else() {
    let root = scratch("asking-prepare");
    plant_copy(&root);
    let ((_, made), _) = with(vec![], |_, d| prepare(d, &root).unwrap());
    drop(made);
    assert_eq!(
        std::fs::read(root.join("HEAD")).unwrap(),
        VERSION.as_bytes()
    );
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);

    std::fs::write(root.join("HEAD"), "ref: refs/heads/main").unwrap();
    let (refused, _) = with(vec![], |_, d| prepare(d, &root).unwrap_err());
    let Stopped::Refused(refused) = refused else {
        panic!("{refused:?}");
    };
    assert!(refused.contains("holds other files"), "{refused}");
}

/// It would be written over by the first push, and the folder may be the last
/// copy of some tasks.
#[test]
fn a_folder_that_will_not_do_gets_a_way_out_that_deletes_nothing() {
    let refused = |root: &Path| {
        let guided = with(vec![], |_, d| prepare(d, root).unwrap_err()).0;
        let Stopped::Refused(guided) = guided else {
            panic!("{guided:?}");
        };
        [guided, before("dir", root).unwrap_err().to_string()]
    };
    let root = scratch("asking-history");
    let file = root.join("history");
    std::fs::write(&file, "ls -la").unwrap();
    for why in refused(&root) {
        assert!(why.contains(&file.display().to_string()), "{why}");
        assert!(why.contains("Move it"), "{why}");
    }
    let why = not_here(&root, "its file HEAD is not there");
    assert!(why.contains("keep this folder as it is"), "{why}");
    assert!(why.contains("the newest tasks"), "{why}");
    assert!(why.contains("in a new folder"), "{why}");
    assert!(!why.contains("empty the folder"), "{why}");
}

/// A script that sets the variable is asked nothing, and an empty one is
/// refused before anything is asked.
#[test]
fn the_environment_answers_before_the_person() {
    let mut person = Script::new([]);
    let ctx = plain(100);
    for (value, taken) in [("from env", true), ("", false)] {
        let env = |k: &str| (k == PASSPHRASE_ENV).then(|| value.to_string());
        let asking = Asking {
            store: Path::new("unused.db"),
            ctx: plain(100),
            env: &env,
        };
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &ctx,
        };
        let got = asking.passphrase(&mut dialogue, &|_| panic!("looked at the remote"));
        assert_eq!(got.is_ok(), taken);
    }
    assert_eq!(person.said, "");
}

/// No way out of the question repeats the words where the terminal keeps them.
#[test]
fn no_way_out_of_the_proposal_repeats_it() {
    let (got, person) = with(vec![], |a, d| a.passphrase(d, &|_| Ok(Before::Nothing)));
    let error = got.unwrap_err().to_string();
    assert_eq!(error.matches("cancelled").count(), 1, "{error}");
    // Six long words take two lines.
    let lines = person.pages.lines().skip(2);
    let shown = lines.take_while(|line| !line.trim().is_empty());
    let shown: Vec<&str> = shown.flat_map(str::split_whitespace).collect();
    assert!(shown.len() >= 6, "{}", person.pages);
    // One word can be in the message by chance: "setup" is in the word list.
    let repeated = shown.iter().filter(|word| error.contains(**word));
    assert!(repeated.count() < 2, "{error}");
    assert_eq!(person.said, "");

    let enter = vec![Does::Press(Key::Enter)];
    let (got, person) = with(enter, |a, d| {
        let got = a.passphrase(d, &|_| Ok(Before::Nothing));
        d.is_set_up();
        got
    });
    let (words, is_new) = got.unwrap();
    let on_one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(is_new && on_one_line(&person.pages).contains(&words));
    assert!(person.said.contains("A new sync passphrase is set"));
    let said = on_one_line(&person.said);
    assert!(!said.contains(&words), "{said}");
}

/// Another computer synced while this one was asked: its passphrase is the one
/// that opens the copy, so the new one is dropped before anything is saved.
#[test]
fn a_copy_that_comes_in_during_the_questions_takes_the_place_of_the_proposal() {
    let root = scratch("asking-race");
    let looks = std::cell::Cell::new(0);
    let does = vec![Does::Press(Key::Enter), Does::TypeTwice("the first one's")];
    let (got, person) = with(does, |a, d| {
        a.passphrase(d, &|d| {
            if looks.replace(looks.get() + 1) == 1 {
                plant_copy(&root);
            }
            let path = root.display().to_string();
            a.before(d, "dir", &remote::Values::from([("path".into(), path)]))
        })
    });
    assert_eq!(got.unwrap(), ("the first one's".to_string(), false));
    let said = &person.said;
    assert!(said.contains("another computer has just arrived"), "{said}");
}

#[test]
fn without_a_connector_or_a_terminal_the_refusal_names_the_way_out() {
    let setup = |connector: Option<&str>, set: &[&str]| SyncAction::Setup {
        connector: connector.map(str::to_string),
        set: set.iter().map(|s| s.to_string()).collect(),
    };
    assert!(refusal(None).is_ok());
    assert!(refusal(Some(&setup(Some("dir"), &["path=/x"]))).is_ok());
    let e = refusal(Some(&setup(None, &["path=/x"]))).unwrap_err();
    assert_eq!(e.code, tasqx_core::ErrorCode::BadRequest);
    assert!(e.message.contains("sync setup dir --set path="), "{e}");
}
