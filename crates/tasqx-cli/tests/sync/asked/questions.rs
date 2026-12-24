//! The join code, and questions that are refused.

use serde_json::{json, Value};

use super::{connection_of, Case};
use crate::join::{fake_s3, files};
use crate::world::PASSPHRASE;

fn code_of(case: &Case, m: &crate::world::Machine) -> String {
    let answer = case.ask(m, &json!({ "step": "code" })).answer();
    answer["join_code"].as_str().unwrap().to_string()
}

#[test]
fn a_join_code_leads_to_the_copy_of_the_first_computer() {
    let case = Case::bucket("asked-code");
    let a = case.first("a");
    let code = code_of(&case, &a);
    assert_eq!(case.ok(&a, &["sync", "join"]).trim(), code);

    // Where it leads, before anything is asked of the bucket.
    let s3 = case.s3.as_ref().unwrap();
    let asked = s3.seen().len();
    let b = case.elsewhere("b");
    let leads = case.ask(&b, &json!({ "step": "code", "code": code }));
    let leads = leads.answer();
    assert_eq!(leads["values"]["bucket"], fake_s3::BUCKET, "{leads}");
    assert_eq!(leads["values"]["account_id"], fake_s3::ACCOUNT, "{leads}");
    assert_eq!(leads["address"], s3.endpoint(), "{leads}");
    assert_eq!(leads["now"], case.old("b"), "{leads}");
    assert_eq!(s3.seen().len(), asked, "it asked the bucket");

    let secrets = json!({ "secret_access_key": fake_s3::SECRET });
    let look = json!({ "step": "look", "code": code, "secrets": secrets });
    let look = case.ask(&b, &look).answer();
    assert_eq!(look["copy"], true, "{look}");
    let mut save = case.save(PASSPHRASE, &look);
    save.as_object_mut().unwrap().remove("connector");
    save.as_object_mut().unwrap().remove("values");
    save["code"] = json!(code);
    let did = case.ask(&b, &save).answer();
    assert_eq!(did["joined"], true, "{did}");

    let c = case.elsewhere("c");
    case.ok(&c, &["sync", "join", &code]);
    assert_eq!(connection_of(&b), connection_of(&c));
    assert_eq!(code_of(&case, &b), code);
}

#[test]
fn a_bad_code_is_refused_unrepeated() {
    let case = Case::bucket("asked-bad-code");
    let a = case.first("a");
    let code = code_of(&case, &a);
    let b = case.world.machine("b");
    let secrets = json!({ "secret_access_key": fake_s3::SECRET });
    for typed in [&code[..code.len() - 5], "hunter2 hunter2"] {
        for question in [
            json!({ "step": "code", "code": typed }),
            json!({ "step": "look", "code": typed, "secrets": secrets }),
        ] {
            let why = case.ask(&b, &question).refused("bad_code");
            assert!(!why.contains(typed), "{why}");
        }
    }
    assert!(!b.state_file().exists());
}

#[test]
fn a_code_for_a_bucket_without_a_copy_is_early() {
    let case = Case::bucket("asked-early");
    let a = case.world.machine("a");
    case.set_up(&a);
    let code = code_of(&case, &a);
    let b = case.elsewhere("b");
    let secrets = json!({ "secret_access_key": fake_s3::SECRET, "passphrase": PASSPHRASE });
    let before = files(&b.dir);
    let look = json!({ "step": "look", "code": code, "secrets": secrets });
    case.ask(&b, &look).refused("no_copy");
    let shown = json!({ "now": case.old("b"), "copy": false });
    let save = json!({ "step": "save", "code": code, "secrets": secrets, "shown": shown });
    case.ask(&b, &save).refused("no_copy");
    assert_eq!(files(&b.dir), before);
}

/// What tasqx cannot look at, it does not set up from here.
#[test]
fn another_connector_is_refused_with_the_way_through_the_terminal() {
    let case = Case::folder("asked-other");
    case.world.install_as("folder");
    let b = case.elsewhere("b");
    let before = files(&b.dir);
    let look = case.look(&b);
    for mut question in [case.about("look"), case.save(PASSPHRASE, &look)] {
        question["connector"] = json!("folder");
        let ran = case.ask(&b, &question);
        assert_eq!(ran.code, Some(2), "{}", ran.said());
        assert!(ran.out.contains("tasqx sync setup folder"), "{}", ran.out);
    }
    assert_eq!(files(&b.dir), before);
}

/// Nobody is asked for what is missing, and a question that is none changes
/// nothing and is not repeated.
#[test]
fn an_incomplete_question_is_refused_and_changes_nothing() {
    let case = Case::bucket("asked-incomplete");
    let b = case.elsewhere("b");
    let before = files(&b.dir);
    let look = case.look(&b);
    let without = |of: &str, key: &str| {
        let mut question = case.save(PASSPHRASE, &look);
        question[of].as_object_mut().unwrap().remove(key);
        question
    };
    let mut no_shown = case.save(PASSPHRASE, &look);
    no_shown.as_object_mut().unwrap().remove("shown");
    let mut in_the_open = without("secrets", "secret_access_key");
    in_the_open["values"]["secret_access_key"] = json!("hunter2");
    for question in [
        without("values", "bucket"),
        without("secrets", "secret_access_key"),
        without("secrets", "passphrase"),
        no_shown,
        in_the_open,
        json!({ "step": "save" }),
        json!({ "step": "hunter2" }),
        json!("hunter2"),
        Value::Null,
    ] {
        let ran = case.ask(&b, &question);
        assert_eq!(ran.code, Some(2), "{question}: {}", ran.said());
        assert!(!ran.said().contains("TASQX_"), "{}", ran.said());
        assert!(!ran.said().contains("--set"), "{}", ran.said());
        assert!(!ran.said().contains("hunter2"), "{}", ran.said());
    }
    assert_eq!(files(&b.dir), before);
}
