use crate::verbs::editor::editor_body;

/// A fake editor: `sh` running a script that writes `body` to the file it is given.
fn fake(tag: &str, body: &str) -> String {
    script(tag, &format!("printf '%s' '{body}' > \"$1\"\n"))
}

/// `sh <script>`, never the script itself: exec'ing a file this test binary just
/// wrote fails with ETXTBSY while a sibling test's forked child still holds the
/// write fd it inherited, so the script is only ever read.
fn script(tag: &str, text: &str) -> String {
    let p = std::env::temp_dir().join(format!("tasqx-fakeed-{tag}-{}.sh", std::process::id()));
    std::fs::write(&p, text).unwrap();
    format!("sh {}", p.display())
}

#[test]
fn what_the_editor_saves_is_the_body() {
    assert_eq!(editor_body(&fake("a", "line one"), "").unwrap(), "line one");
}

/// Like `fake`, but `body` goes through printf's escapes (`\n`).
fn fake_raw(tag: &str, body: &str) -> String {
    script(tag, &format!("printf '{body}' > \"$1\"\n"))
}

#[test]
fn a_trailing_newline_from_the_editor_is_dropped() {
    assert_eq!(
        editor_body(&fake_raw("n", "text\\n\\n"), "").unwrap(),
        "text"
    );
    // Unchanged is judged on the trimmed text: a save that only adds the newline aborts.
    assert!(editor_body(&fake_raw("n2", "same\\n"), "same").is_err());
}

#[test]
fn a_planted_symlink_is_refused_not_followed() {
    let dir = std::env::temp_dir().join(format!("tasqx-plant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let victim = dir.join("victim");
    std::fs::write(&victim, "precious").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let err = super::write_new(&link, "overwritten").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    // A real note file is private and distinct per call.
    let (a, b) = (
        super::create_note_file("x").unwrap(),
        super::create_note_file("y").unwrap(),
    );
    assert_ne!(a, b);
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&a).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    let _ = std::fs::remove_file(a);
    let _ = std::fs::remove_file(b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_or_unchanged_file_stores_nothing() {
    assert!(editor_body(&fake("b", ""), "").is_err());
    assert!(editor_body(&fake("c", "same"), "same").is_err());
    assert!(editor_body("/nonexistent-editor", "").is_err());
}
