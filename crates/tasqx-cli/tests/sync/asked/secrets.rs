//! No secret comes out of a child: not in its answer, a refusal, what it writes
//! down, or what a connector says.

use serde_json::json;

use super::{Case, Ran};
use crate::join::files;
use crate::world::Machine;

/// Each secret, with a mark that is nowhere else.
const PASSPHRASE: &str = "marked-passphrase-51c0";
const SECRET: &str = "marked-secret-77ab";
const OF_THE_SHELL: &str = "marked-shell-90fe";
const MARKS: [&str; 3] = ["passphrase-51c0", "secret-77ab", "shell-90fe"];

fn ask(case: &Case, m: &Machine, mut question: serde_json::Value) -> Ran {
    if case.s3.is_some() && question["secrets"].is_object() {
        question["secrets"]["secret_access_key"] = json!(SECRET);
    }
    let going = case.start_with(m, &question, |cmd| {
        cmd.env("TASQX_R2_SECRET_ACCESS_KEY", SECRET)
            .env("TASQX_SYNC_PASSPHRASE", OF_THE_SHELL)
            .env("TASQX_SYNC_SECRET_ACCESS_KEY", OF_THE_SHELL);
    });
    going.ends()
}

fn says_none(ran: &Ran) {
    let said = ran.said();
    for mark in MARKS {
        assert!(!said.contains(mark), "{said}");
    }
}

/// Only the file of the passphrase has it, for the owner alone.
fn keeps_none(m: &Machine) {
    for (path, bytes) in files(&m.dir) {
        let text = String::from_utf8_lossy(&bytes);
        for mark in MARKS {
            let may = path == m.key_file() && mark == MARKS[0];
            assert!(may || !text.contains(mark), "{mark} in {}", path.display());
        }
    }
}

#[test]
fn no_answer_and_no_file_has_a_secret() {
    for case in Case::both("asked-secret") {
        let b = case.elsewhere("b");
        let look = ask(&case, &b, case.about("look"));
        says_none(&look);
        let look = look.answer();
        let saved = ask(&case, &b, case.save(PASSPHRASE, &look));
        says_none(&saved);
        saved.answer();
        keeps_none(&b);
        let ran = ask(&case, &b, json!({ "step": "code" }));
        says_none(&ran);
        // Refused: it syncs with this place now.
        let ran = ask(&case, &b, case.save(PASSPHRASE, &look));
        ran.refused("connection_changed");
        says_none(&ran);
    }
}

/// The bucket answers with the secret as its error, and the connector passes on
/// what the bucket said.
#[test]
fn what_a_connector_says_is_told_without_the_secrets() {
    let case = Case::bucket("asked-secret-said");
    let b = case.elsewhere("b");
    let s3 = case.s3.as_ref().unwrap();
    let look = case.look(&b);
    for secret in [PASSPHRASE, SECRET] {
        // At both requests of the look, and at the one of the write.
        for answered in 0..=2 {
            for _ in 0..answered {
                s3.force(404, "NoSuchKey");
            }
            s3.force(418, secret);
            let ran = ask(&case, &b, case.save(PASSPHRASE, &look));
            assert_ne!(ran.code, Some(0), "{}", ran.said());
            assert!(ran.said().contains("[hidden]"), "{}", ran.said());
            says_none(&ran);
        }
    }
    keeps_none(&b);
}

/// What the connector is given: never the passphrase, and the R2 secret not as an
/// argument. Its environment may have that one (D199): it is our own connector.
#[cfg(unix)]
#[test]
fn a_connector_gets_no_secret_as_an_argument_and_never_the_passphrase() {
    use std::os::unix::fs::PermissionsExt;
    let case = Case::bucket("asked-secret-given");
    let b = case.elsewhere("b");
    let look = case.look(&b);
    let exe = case.world.root.join("bin/tasqx-remote-r2");
    let real = case.world.root.join("real-r2");
    std::fs::rename(&exe, &real).unwrap();
    let given = case.world.root.join("given");
    let script = format!(
        "#!/bin/sh\n{{ echo \"args: $*\"; env; }} >> '{0}'\nexec '{1}' \"$@\"\n",
        given.display(),
        real.display()
    );
    std::fs::write(&exe, script).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    ask(&case, &b, case.save(PASSPHRASE, &look)).answer();
    let given = std::fs::read_to_string(given).unwrap();
    assert!(!given.contains(PASSPHRASE), "{given}");
    let args: Vec<&str> = given.lines().filter(|l| l.starts_with("args: ")).collect();
    assert!(args.len() > 1, "{given}");
    assert!(args.iter().all(|args| !args.contains(SECRET)), "{args:?}");
}
