//! Writing a value and what the file looks like after it.

use crate::config::file::toml_value;
use crate::config::registry::find;
use crate::config::tests::temp_dir;
use crate::config::write::{clear_value, write_document, write_value};

/// The reason this module writes through toml_edit rather than a
/// toml::Table round trip. Verified by running it: the round trip drops
/// every comment AND reorders sections alphabetically. A user who wrote
/// "# gruvbox because the office projector washes out nord" loses it on the
/// first `tasqx config set`, with no warning.
#[test]
fn writing_a_setting_preserves_comments_and_order() {
    let dir = temp_dir("w");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let original = "# chosen for the projector
[theme]
name = \"gruvbox\"

[tokens]
enabled = true
";
    std::fs::write(&path, original).unwrap();

    write_value(Some(&dir), find("theme.name").unwrap(), "mono").unwrap();
    let after = std::fs::read_to_string(&path).unwrap();

    assert!(
        after.contains("# chosen for the projector"),
        "comment lost:
{after}"
    );
    assert!(
        after.contains("name = \"mono\""),
        "value not written:
{after}"
    );
    assert!(
        after.find("[theme]") < after.find("[tokens]"),
        "sections reordered:
{after}"
    );
    assert!(
        after.contains("enabled = true"),
        "other section damaged:
{after}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Writing must work when there is no file and no directory yet, which is
/// the state of every fresh install — and it must produce a real `[theme]`
/// section. Assigning into a missing key makes toml_edit emit an implicit
/// inline table (`theme = { name = "mono" }`): valid TOML, but not a shape
/// a user opening the file would recognise or extend by hand.
#[test]
fn writing_creates_the_file_and_its_directory() {
    let dir = temp_dir("new");

    write_value(Some(&dir), find("theme.name").unwrap(), "mono").unwrap();
    let after = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(after.contains("[theme]"), "{after}");
    assert!(after.contains("mono"), "{after}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A file we cannot parse must NOT be overwritten. Replacing it with a
/// valid file that has lost the user's content is worse than refusing, and
/// the silent reader would never have told them either way.
#[test]
fn writing_refuses_to_clobber_an_unparseable_file() {
    let dir = temp_dir("bad");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(
        &path,
        "[theme
name = broken",
    )
    .unwrap();

    let err = write_value(Some(&dir), find("theme.name").unwrap(), "mono").unwrap_err();
    assert!(err.message.contains("config.toml"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[theme
name = broken",
        "the unparseable file must be left exactly as it was"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A key set then read back must round-trip through a real file, and
/// unsetting it must fall back to the built-in default. This is the whole
/// contract of `config set` / `config unset` in one assertion chain.
#[test]
fn a_toml_key_round_trips_and_unset_falls_back_to_the_default() {
    let dir = temp_dir("rt");
    let s = find("theme.name").unwrap();

    write_value(Some(&dir), s, "gruvbox").unwrap();
    assert_eq!(toml_value(Some(&dir), s).as_deref(), Some("gruvbox"));

    assert!(
        clear_value(Some(&dir), s).unwrap(),
        "the key was present, so removal is reported"
    );
    assert_eq!(
        toml_value(Some(&dir), s),
        None,
        "unset means the file no longer names it"
    );
    assert!(
        !clear_value(Some(&dir), s).unwrap(),
        "a second unset removes nothing"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The spec's own motivating example for choosing toml_edit carries an
/// INLINE comment, and the first implementation dropped exactly that one:
/// `doc[section][name] = parsed` replaces the whole Item including its
/// decor. The block comment survived, so the original guard passed while
/// the headline case failed — and cmddoc tells the user this command
/// preserves their comments.
#[test]
fn writing_preserves_an_inline_comment_on_the_edited_line() {
    let dir = temp_dir("inline");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "# block note
[theme]
name = \"gruvbox\"  # inline note
",
    )
    .unwrap();

    write_value(Some(&dir), find("theme.name").unwrap(), "mono").unwrap();
    let after = std::fs::read_to_string(dir.join("config.toml")).unwrap();

    assert!(
        after.contains("# block note"),
        "block comment lost:
{after}"
    );
    assert!(
        after.contains("# inline note"),
        "INLINE comment lost:
{after}"
    );
    assert!(
        after.contains("name = \"mono\""),
        "value not written:
{after}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A successful write publishes to `config.toml` itself and leaves nothing
/// beside it. The failure that reaches is a write which creates the scratch
/// file and never publishes it: the new value sits in
/// `.config.toml.<pid>.0.tmp`, `config.toml` still holds the old theme, and
/// no command says a word — the reader degrades silently, so the user only
/// ever sees the setting not take.
///
/// The temp-file-then-rename shape itself is NOT observable from here.
/// Swapping `write_document` for a direct `fs::write` passes both
/// assertions below, because a writer that never makes a scratch file never
/// leaves one behind either; the atomicity of the publish needs a crash or a
/// second writer to observe, and neither is something this test can stage.
/// That shape is `tasqx_core::atomic_file::write_atomic`'s, tested there.
#[test]
fn writing_leaves_no_temp_file_behind_and_replaces_atomically() {
    let dir = temp_dir("atomic");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "[theme]
name = \"nord\"
",
    )
    .unwrap();

    write_value(Some(&dir), find("theme.name").unwrap(), "mono").unwrap();

    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        // The lock stays (D380).
        .filter(|n| n != "config.toml" && n != "config.toml.lock")
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp file not cleaned up: {leftovers:?}"
    );
    // The rename target is the real file, not a sibling.
    assert!(std::fs::read_to_string(dir.join("config.toml"))
        .unwrap()
        .contains("mono"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A failed write must leave the directory exactly as it found it, and its
/// error must name the file.
#[test]
fn a_failed_write_names_the_file_and_never_litters() {
    let dir = temp_dir("tmp-private");
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("config.toml");

    // No litter: a rename that cannot succeed must clean up after itself.
    // A directory standing where config.toml goes makes the rename fail on
    // every platform without needing permissions games.
    std::fs::create_dir_all(&target).unwrap();
    let doc: toml_edit::DocumentMut = "[theme]
name = \"nord\"
"
    .parse()
    .unwrap();
    let err = write_document(&target, &doc).expect_err("rename onto a directory must fail");
    assert!(
        err.message.contains("config.toml"),
        "the error must name the file: {}",
        err.message
    );

    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n != "config.toml")
        .collect();
    assert!(
        leftovers.is_empty(),
        "a failed write left scratch files behind: {leftovers:?}"
    );
}

/// A daemon writes the file too (D380). Each writer reads the whole file and
/// puts it back, so two at the same moment lost the change of one.
#[test]
fn two_who_write_at_the_same_moment_both_keep_their_change() {
    let dir = temp_dir("two-writers");
    let settings = ["tokens.enabled", "otlp.enabled", "sync.automatic"];
    for round in 0..20 {
        let value = if round % 2 == 0 { "true" } else { "false" };
        std::thread::scope(|scope| {
            for key in settings {
                let dir = &dir;
                scope.spawn(move || write_value(Some(dir), find(key).unwrap(), value).unwrap());
            }
        });
        for key in settings {
            let now = toml_value(Some(&dir), find(key).unwrap());
            assert_eq!(now.as_deref(), Some(value), "{key} in round {round}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// It panicked, which a person can bring about with one line by hand.
#[test]
fn a_section_that_is_no_section_is_refused_and_left_alone() {
    let dir = temp_dir("no-section");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(&path, "sync = 3 # mine\n").unwrap();
    let refused = write_value(Some(&dir), find("sync.automatic").unwrap(), "true").unwrap_err();
    assert!(refused.message.contains("`sync`"), "{refused}");
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after, "sync = 3 # mine\n");
    let _ = std::fs::remove_dir_all(&dir);
}
