use super::super::asking::tests::{unused, with, OF_THE_COPY};
use super::super::asking::Became;
use super::super::guided::tests::Does;
use super::super::tests::{scratch, set_up};
use super::*;
use serde_json::json;
use std::path::Path;

fn settings() -> Values {
    [
        ("account_id", "0123456789abcdef0123456789abcdef"),
        ("bucket", "tasqx"),
        ("access_key_id", "AKIDTEST"),
        ("object_key", "k"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .into()
}

#[test]
fn a_person_sees_where_a_code_leads_before_anything_is_asked() {
    let (got, person) = with(vec![], |_, d| {
        let now = Connection::to_folder(Path::new("/box/tasqx-sync"));
        d.code_leads_to(&settings(), Some("https://eu.example"), Some(&now));
        d.agrees_to_join()
    });
    assert!(got.is_err(), "Esc joined");
    for shown in [
        "tasqx",
        "0123456789abcdef0123456789abcdef",
        "AKIDTEST",
        "https://eu.example",
        "TASQX_R2_ENDPOINT",
    ] {
        assert!(person.said.contains(shown), "{}", person.said);
    }
    assert!(
        person.said.contains("a folder:\n\n  /box/tasqx-sync"),
        "{}",
        person.said
    );
    let mut odd = settings();
    odd.insert("bucket".into(), "a\u{1b}[2Jb".into());
    let (_, person) = with(vec![], |_, d| d.code_leads_to(&odd, None, None));
    assert!(!person.said.contains('\u{1b}'), "{:?}", person.said);
    assert!(!person.said.contains("takes the place"), "{}", person.said);
}

/// The connector of a later version can call one of them secret, and its value
/// is not to reach the screen then.
#[test]
fn a_connector_that_calls_a_setting_secret_takes_no_code() {
    let field = |key: &str, secret| tasqx_core::remote::Field {
        key: key.into(),
        label: key.into(),
        secret,
        help: String::new(),
        help_url: None,
    };
    let mut remote = unused("r2");
    let keys = ["account_id", "bucket", "object_key", "access_key_id"];
    remote.description.fields = keys.map(|key| field(key, false)).into();
    remote
        .description
        .fields
        .push(field("secret_access_key", true));
    let allowed = |remote: &Remote| OfACode(settings()).allowed_by(remote);
    assert_eq!(allowed(&remote).unwrap(), settings());
    remote.description.fields[3].secret = true;
    let e = allowed(&remote).unwrap_err().message;
    assert!(e.contains("access_key_id secret"), "{e}");
    assert!(!e.contains("AKIDTEST"), "{e}");
    remote.description.fields.remove(3);
    let e = allowed(&remote).unwrap_err().message;
    assert!(e.contains("access_key_id"), "it has no such setting: {e}");
}

#[test]
fn a_code_joins_with_the_passphrase_of_the_copy_only() {
    let does = vec![Does::TypeOnce("another"), Does::TypeOnce(OF_THE_COPY)];
    let (got, person) = with(does, |a, d| a.join(d, unused("r2"), settings()));
    let answers = got.unwrap();
    assert_eq!(answers.agreed.passphrase, OF_THE_COPY);
    assert_eq!(answers.agreed.became, Became::Joined);
    assert!(person.said.contains("not the passphrase of this copy"));
    assert_eq!(person.pages, "", "a new passphrase was proposed");
}

/// The first computer has not synced. A passphrase made up here would not be
/// the one it uses.
#[test]
fn a_bucket_without_a_copy_is_not_joined() {
    let (got, person) = with(vec![], |a, d| {
        let empty = Asking {
            store: a.store,
            ctx: crate::sync::guided::tests::plain(100),
            env: a.env,
            fetch: &|_, _, _| Ok(None),
            begins: &|| Ok(()),
        };
        empty.join(d, unused("r2"), settings()).map(|_| ())
    });
    let why = got.unwrap_err().message;
    assert!(
        why.contains("Run `tasqx sync` on the first computer"),
        "{why}"
    );
    assert_eq!(person.said, "");
}

#[test]
fn the_page_after_a_new_copy_gives_the_whole_command() {
    let (_, person) = with(vec![], |_, d| d.is_set_up_with("TQX1-ABCD", true));
    let said = person.said;
    assert!(said.contains("\n  tasqx sync join TQX1-ABCD\n"), "{said}");
    assert!(said.contains("TASQX_R2_ENDPOINT"), "{said}");
}

/// Whatever else stands in the connector's file stays out of the code.
#[test]
fn only_the_settings_of_a_code_are_read_from_the_connector_s_file() {
    let root = scratch("joining-saved");
    let store = root.join("tasks.db");
    let state = State {
        connector: R2.into(),
        setup: Some("an id".into()),
        ..set_up()
    };
    let dir = state.dir(&store).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.with_extension("setup"), "an id").unwrap();
    let mut config = json!(settings());
    config["secret_access_key"] = json!("s3cret");
    std::fs::write(dir.join("config.json"), config.to_string()).unwrap();
    let (saved, _) = with(vec![], |a, _| {
        let here = Asking {
            store: &store,
            ctx: crate::sync::guided::tests::plain(100),
            env: a.env,
            fetch: a.fetch,
            begins: &|| Ok(()),
        };
        here.saved(&state).unwrap()
    });
    assert_eq!(saved, settings());
}
