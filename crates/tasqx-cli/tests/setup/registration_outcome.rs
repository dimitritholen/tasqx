//! What `setup` says after a client reports success or failure: the config is
//! read again, not trusted.

#[cfg(unix)]
use super::support::row;
use super::support::{bin, client_script, failing_client, native, quiet_client, run};
use crate::common::scratch;

/// A client that exits 0 and writes nothing has registered nothing: setup
/// reads the config back and says so. After a `remove` that did its work, it
/// says the old registration is gone.
#[test]
fn a_registration_that_is_not_there_afterwards_is_a_failure() {
    let dir = scratch("readback");
    let path = quiet_client(&dir, "gemini");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let setup = |flags: &[&str]| {
        run(bin(&dir)
            .env("PATH", &path)
            .args(flags)
            .args(["--only", "gemini:mcp"]))
    };
    let (code, out, err) = setup(&["--yes"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("`gemini mcp add` exited 0, but") && err.contains("has no tasqx server"),
        "{err}"
    );
    assert!(!err.contains("old registration"), "{err}");

    let read_only = r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#;
    std::fs::write(&at, read_only).unwrap();
    let (code, _, err) = setup(&["--yes", "--force"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("your old registration was removed and nothing is in its place"),
        "{err}"
    );
}

/// The two halves of a replacement that fails: the add after a remove that
/// worked, and a remove that did not.
#[test]
fn a_failed_replacement_says_whether_the_old_registration_is_gone() {
    let dir = scratch("halfway");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let read_only = r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#;
    for (fails, says) in [
        (
            "add",
            "your old registration was removed and nothing is in its place",
        ),
        ("remove", "your old registration is still there"),
    ] {
        std::fs::write(&at, read_only).unwrap();
        let path = failing_client(&dir, "gemini", fails);
        let (code, _, err) =
            run(bin(&dir)
                .env("PATH", &path)
                .args(["--yes", "--force", "--only", "gemini:mcp"]));
        assert_eq!(code, 1, "{fails}: {err}");
        assert!(err.contains(says), "{fails}: {err}");
        // Its reason went to stdout, and is not lost.
        assert!(err.contains("exited 7: missing dependency"), "{err}");
    }
}

/// A client whose add leaves some other entry behind: the old registration is
/// gone, so setup must not say it is still there. In Codex's file the two may
/// differ only in a key setup has no other use for.
#[test]
fn a_replacement_that_leaves_another_entry_says_the_old_one_is_gone() {
    let dir = scratch("another");
    let json = |server: &str| format!(r#"{{"mcpServers":{{"tasqx":{{"command":"{server}"}}}}}}"#);
    let toml = |cwd: &str| format!("[mcp_servers.tasqx]\ncommand = \"mine\"\ncwd = \"{cwd}\"\n");
    for (name, file, old, new) in [
        ("gemini", ".gemini/settings.json", json("mine"), json("new")),
        ("codex", ".codex/config.toml", toml("one"), toml("two")),
    ] {
        let at = dir.join("home").join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        for (left, says, not) in [
            (&new, "old registration is gone", "still there"),
            (&old, "old registration is still there", "is gone"),
        ] {
            std::fs::write(&at, &old).unwrap();
            let next = dir.join("next.txt");
            std::fs::write(&next, left).unwrap();
            // Both halves run and exit 0; `next.txt` is what they leave.
            let path = client_script(
                &dir,
                name,
                &format!("copy /y \"{}\" \"{}\" >nul", next.display(), native(&at)),
                &format!("/bin/cp '{}' '{}'", next.display(), at.display()),
            );
            let item = format!("{name}:mcp");
            let (code, _, err) = run(bin(&dir)
                .env("PATH", &path)
                .args(["--yes", "--force", "--only", &item]));
            assert_eq!(code, 1, "{name}: {err}");
            assert_eq!(&std::fs::read_to_string(&at).unwrap(), left, "{err}");
            assert!(err.contains(says) && !err.contains(not), "{name}: {err}");
        }
    }
}

/// A client that exits before its config is written has still registered: setup
/// looks again for a moment before it calls that a failure.
#[cfg(unix)]
#[test]
fn a_registration_that_arrives_just_after_the_client_exits_is_found() {
    let dir = scratch("late");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let ours =
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#;
    let path = client_script(
        &dir,
        "gemini",
        "",
        &format!(
            "(/bin/sleep 0.7; printf '%s' '{ours}' > '{}') >/dev/null 2>&1 &\nexit 0",
            at.display()
        ),
    );
    let (code, out, err) =
        run(bin(&dir)
            .env("PATH", &path)
            .args(["--yes", "--only", "gemini:mcp"]));
    assert_eq!(code, 0, "{out}{err}");
    assert!(row(&out, "gemini:mcp").contains("installed"), "{out}");
}
