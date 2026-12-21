//! Reading a value back, silently and strictly.

use crate::config::file::{read_table_strict, toml_value, toml_value_strict};
use crate::config::registry::find;
use crate::config::resolve::{resolve, Source};
use crate::config::tests::temp_dir;

/// `config.toml` reading used to be three functions that each hard-coded a
/// key path and swallowed every failure. The registry-driven reader has to
/// return the same values for the same file, including returning None for a
/// key the file does not mention.
#[test]
fn toml_value_reads_a_setting_out_of_a_real_file() {
    let dir = temp_dir("cfg");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "[theme]
name = \"gruvbox\"

[tokens]
enabled = true
",
    )
    .unwrap();

    assert_eq!(
        toml_value(Some(&dir), find("theme.name").unwrap()).as_deref(),
        Some("gruvbox")
    );
    assert_eq!(
        toml_value(Some(&dir), find("tokens.enabled").unwrap()).as_deref(),
        Some("true")
    );

    std::fs::write(
        dir.join("config.toml"),
        "[theme]
name = \"mono\"
",
    )
    .unwrap();
    assert_eq!(
        toml_value(Some(&dir), find("tokens.enabled").unwrap()),
        None,
        "absent key is None"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A value the writer refuses must not be reported as live by the readers.
///
/// This was a real, shipped disagreement: `config set` exited 2 on a bad
/// `detail.time_format` while `config get` and `config list` reported the
/// same word — hand-written into the file — as the setting's value, exit 0.
/// `coerce` had no `Choices` guard, so the two surfaces disagreed about
/// what the configuration was.
#[test]
fn a_value_outside_its_vocabulary_is_not_a_value_when_read_back() {
    let dir = temp_dir("badvocab");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "[detail]\ntime_format = \"iso8601\"\n\n\
         [dashboard]\npanels = \"burndwon,nwo\"\nwindow = \"fortnight\"\n",
    )
    .unwrap();

    for key in ["detail.time_format", "dashboard.panels", "dashboard.window"] {
        let s = find(key).expect("registered");
        assert_eq!(
            toml_value(Some(&dir), s),
            None,
            "{key}: a word outside the vocabulary is not a value"
        );
        let (v, src) = resolve(s, None, toml_value(Some(&dir), s).as_deref());
        assert_eq!(v, s.default, "{key} must fall to its default");
        assert_eq!(
            src,
            Source::Default,
            "{key} must report the default as its source"
        );
    }
}

#[test]
fn a_wrong_typed_value_falls_back_to_the_default_rather_than_being_coerced() {
    let dir = temp_dir("wrongtype");
    std::fs::create_dir_all(&dir).unwrap();
    let tokens = find("tokens.enabled").unwrap();
    let theme = find("theme.name").unwrap();

    for bad in ["\"true\"", "\" true \"", "1"] {
        std::fs::write(
            dir.join("config.toml"),
            format!(
                "[tokens]
enabled = {bad}
"
            ),
        )
        .unwrap();
        assert_eq!(
            toml_value(Some(&dir), tokens),
            None,
            "a quoted/numeric boolean must not be read as one: {bad}"
        );
    }
    // The right type still reads.
    std::fs::write(
        dir.join("config.toml"),
        "[tokens]
enabled = true
",
    )
    .unwrap();
    assert_eq!(toml_value(Some(&dir), tokens).as_deref(), Some("true"));

    // Symmetric: a bare boolean where a string is declared is not a string.
    std::fs::write(
        dir.join("config.toml"),
        "[theme]
name = true
",
    )
    .unwrap();
    assert_eq!(toml_value(Some(&dir), theme), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The silent fallback above is right, but `tasqx config` must not inherit
/// it. D25 made `config` loud about a MALFORMED file; `name = 42` parses
/// fine and only the declared kind disagrees, so it slipped through and
/// `config get theme.name` answered `nord` for a file that plainly said
/// otherwise — the same "you never set this" confusion D25 called
/// indefensible, one layer down. The report has to carry the key, the
/// declared type and what was actually found, because with any one of those
/// missing the user still cannot tell which line to fix.
#[test]
fn the_strict_reader_reports_a_wrong_typed_value_where_the_silent_one_hides_it() {
    let dir = temp_dir("mismatch");
    std::fs::create_dir_all(&dir).unwrap();
    let theme = find("theme.name").unwrap();
    std::fs::write(dir.join("config.toml"), "[theme]\nname = 42\n").unwrap();

    assert_eq!(
        toml_value(Some(&dir), theme),
        None,
        "the silent reader still degrades"
    );

    let read = toml_value_strict(Some(&dir), theme).expect("a wrong type is not a parse error");
    assert_eq!(read.value, None, "the caller still gets the fallback");
    let m = read
        .mismatch
        .expect("the strict reader must report the mismatch");
    assert_eq!(m.key, "theme.name");
    assert_eq!(m.declared, "string");
    assert_eq!(m.found, "integer");
    let msg = m.to_string();
    assert!(msg.contains("theme.name"), "{msg}");
    assert!(
        msg.contains("config.toml"),
        "the message must locate the file: {msg}"
    );

    // Symmetric for the other Kind, so the report is not string-specific.
    std::fs::write(dir.join("config.toml"), "[tokens]\nenabled = \"true\"\n").unwrap();
    let n = toml_value_strict(Some(&dir), find("tokens.enabled").unwrap()).unwrap();
    let m = n.mismatch.expect("a quoted boolean is a mismatch too");
    assert_eq!((m.declared, m.found), ("boolean", "string"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A mismatch check that fired on a well-typed value, or on a key the file
/// never mentions, would make `tasqx config` warn on every run — noise that
/// trains the user to ignore the one warning that matters.
#[test]
fn the_strict_reader_is_silent_when_there_is_nothing_wrong() {
    let dir = temp_dir("nomismatch");
    std::fs::create_dir_all(&dir).unwrap();
    let theme = find("theme.name").unwrap();

    std::fs::write(dir.join("config.toml"), "[theme]\nname = \"gruvbox\"\n").unwrap();
    let ok = toml_value_strict(Some(&dir), theme).unwrap();
    assert_eq!(ok.value.as_deref(), Some("gruvbox"));
    assert!(
        ok.mismatch.is_none(),
        "a value of the declared type is not a problem"
    );

    // An absent key is a fresh install, not a mistake.
    std::fs::write(dir.join("config.toml"), "[tokens]\nenabled = true\n").unwrap();
    let absent = toml_value_strict(Some(&dir), theme).unwrap();
    assert_eq!(absent.value, None);
    assert!(
        absent.mismatch.is_none(),
        "a key the file omits must not warn"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `tasqx config` must be LOUD about a file the user is explicitly asking
/// about. `set` already reported the parse error while `list`/`get` read
/// through the silent path and answered with the built-in default — so
/// someone whose theme had mysteriously reverted asked `config get` and was
/// told they never set it, which is the exact confusion the spec called
/// indefensible.
#[test]
fn the_strict_reader_reports_a_malformed_file_where_the_silent_one_hides_it() {
    let dir = temp_dir("strict");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        "[theme
name = broken",
    )
    .unwrap();

    assert!(
        toml_value(Some(&dir), find("theme.name").unwrap()).is_none(),
        "the silent reader still degrades"
    );
    let err = read_table_strict(&dir).expect_err("the strict reader must report it");
    assert!(err.message.contains("not valid TOML"), "{}", err.message);
    assert!(err.message.contains("config.toml"), "{}", err.message);

    // A missing file is not an error: that is a fresh install.
    let empty = temp_dir("strict-empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(read_table_strict(&empty)
        .expect("no file is fine")
        .is_none());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}

/// A file that does not parse keeps its message shape on both readers.
#[test]
fn a_malformed_file_reads_as_the_same_error() {
    let dir = temp_dir("roundtrip-broken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "[theme\nname = broken").unwrap();
    let err = read_table_strict(&dir).unwrap_err().message;
    assert_eq!(
        err,
        format!(
            "{} is not valid TOML: TOML parse error at line 1, column 7\n  |\n1 | [theme\n  \
             |       ^\nunclosed table, expected `]`\n",
            dir.join("config.toml").display()
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
}
