//! The values each kind of setting takes and the words of its refusal.

use crate::config::file::{toml_value, toml_value_strict};
use crate::config::many::parse_many;
use crate::config::registry::{find, SETTINGS};
use crate::config::setting::{Choices, Home, Kind, MAX_TIMEOUT_MINUTES};
use crate::config::tests::temp_dir;
use crate::config::value::{coerce, parse_span};
use crate::config::write::{store_home_message, write_value};

/// The old reader used `toml::Value::as_bool`, so a quoted boolean was a
/// type mismatch that fell to `false`. The first registry version
/// stringified every scalar and compared `v == "true"`, which turned that
/// exact input into `true` — a real user who wrote `enabled = "true"` and
/// had been silent since install would start getting OS toasts after an
/// upgrade. Found by a differential test against the pre-registry reader,
/// not by review: no test in the suite covered a wrong-typed value.
/// A comma list is checked at write time, and the refusal names the word
/// that was wrong plus the vocabulary the binary is already holding — a
/// refusal that says only "no" makes the user guess at a list tasqx knows.
#[test]
fn a_comma_list_is_refused_by_the_word_that_is_wrong() {
    let s = find("dashboard.panels").expect("registered");
    let Choices::ManyOf(allowed) = s.choices else {
        panic!("dashboard.panels must carry an ordered vocabulary");
    };
    let dir = temp_dir("manyof");

    // A typo names itself, and the valid set is in the message.
    let err = write_value(Some(&dir), s, "now,nwo,due")
        .unwrap_err()
        .message;
    assert!(err.contains("\"nwo\""), "must name the bad word: {err}");
    assert!(err.contains("blocked"), "must name the vocabulary: {err}");

    // Position is meaning, so a name has one position.
    let err = write_value(Some(&dir), s, "now,due,now")
        .unwrap_err()
        .message;
    assert!(err.contains("twice"), "a repeat must be refused: {err}");

    // "Show nothing" is a different setting saying so.
    for empty in ["", " ", ",", " , "] {
        assert!(
            write_value(Some(&dir), s, empty).is_err(),
            "an empty list must be refused, got ok for {empty:?}"
        );
    }

    // A good list round-trips, normalised: a human hand-edits with spaces.
    write_value(Some(&dir), s, "now, due , next").expect("a spaced list is accepted");
    assert_eq!(
        toml_value(Some(&dir), s).as_deref(),
        Some("now,due,next"),
        "the spelling on disk is canonical, so every reader sees one string"
    );
    assert_eq!(parse_many(allowed, "now,due").unwrap(), vec!["now", "due"]);
}

/// A `Kind::Minutes` value is validated at the point of writing, and `0` is
/// inside its range — that zero is the entire reason this kind is not
/// `Kind::Uint`, whose range check exists to keep `otlp.port = 0` (bind
/// anywhere) out of the file.
///
/// Both readers are asserted, because a range enforced by the writer alone
/// is a range a hand-edited `config.toml` walks straight through: `coerce`
/// is the silent path every command takes.
#[test]
fn a_minutes_setting_takes_zero_for_off_and_refuses_what_it_cannot_mean() {
    let s = find("daemon.idle_timeout").expect("daemon.idle_timeout is registered");
    assert_eq!(s.kind, Kind::Minutes);

    let dir = temp_dir("minutes");
    write_value(Some(&dir), s, "0").expect("0 is the off switch, not an invalid timeout");
    write_value(Some(&dir), s, "15").expect("a plain number of minutes is accepted");

    for bad in ["-1", &(MAX_TIMEOUT_MINUTES + 1).to_string(), "soon", "15m"] {
        let err = write_value(Some(&dir), s, bad).unwrap_err().message;
        assert!(
            err.contains("0 = never") && err.contains(&MAX_TIMEOUT_MINUTES.to_string()),
            "the refusal of {bad:?} must name the range and what 0 means: {err}"
        );
    }

    // The silent reader agrees on the same range, including the zero.
    assert_eq!(
        coerce(s, &toml_edit::Item::Value(0.into())),
        Some("0".to_string())
    );
    assert_eq!(coerce(s, &toml_edit::Item::Value((-1i64).into())), None);
    assert_eq!(
        coerce(s, &toml_edit::Item::Value((MAX_TIMEOUT_MINUTES + 1).into())),
        None
    );
    assert_eq!(
        coerce(s, &toml_edit::Item::Value("15".into())),
        None,
        "a quoted number is the wrong type, exactly as it is for a port"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `write_value` refuses a store-homed key with a sentence that tells the
/// user where to go instead (`tasqx use`). The settings TUI must refuse with
/// the SAME sentence, and it cannot call `write_value` to get it — it
/// never attempts the write at all. Before this function the text existed
/// only as a literal inside `write_value`, so the second refusal site had
/// no way to reuse it and would have answered the same question differently.
#[test]
fn the_store_home_refusal_has_exactly_one_wording() {
    let dir = temp_dir("storemsg");
    let s = find("default_project").unwrap();

    let from_writer = write_value(Some(&dir), s, "work").unwrap_err().message;
    assert_eq!(
        from_writer,
        store_home_message(s),
        "two wordings for one refusal"
    );
    assert!(
        from_writer.contains("tasqx use"),
        "must name the command that works: {from_writer}"
    );
    assert!(
        from_writer.contains("default_project"),
        "must name the key: {from_writer}"
    );
    // The refusal happens before any filesystem work: a rejected write must
    // not leave a config directory behind.
    assert!(!dir.exists(), "a refused write created {}", dir.display());
}

/// `Choices` is what lets an interactive editor decide "Enter opens a
/// picker" without testing `key == "theme.name"` itself. Pinned by literal
/// per key: deriving both sides from `Setting::choices` would move with any
/// edit and guard nothing. A `theme.name` silently downgraded to `Free`
/// leaves `config edit` with no theme picker — and the live theme preview is
/// the whole reason that screen exists.
#[test]
fn each_setting_declares_the_value_set_an_editor_can_offer() {
    assert_eq!(find("theme.name").unwrap().choices, Choices::Themes);
    assert_eq!(find("tokens.enabled").unwrap().choices, Choices::Free);
    assert_eq!(find("default_project").unwrap().choices, Choices::Free);
    assert_eq!(
        find("detail.time_format").unwrap().choices,
        Choices::OneOf(&["iso", "relative", "both"])
    );
}

/// `Choices::OneOf` is the one variant the WRITER consults, not just an
/// editor: `Themes` is a filesystem question this module cannot answer, but
/// a fixed list is one it can, so a value outside it is refused at the point
/// of writing rather than persisted and then silently ignored on every run.
///
/// The error must name the alternatives. A refusal that says only "no" leaves
/// the user guessing at a vocabulary the binary already knows.
#[test]
fn a_one_of_setting_refuses_a_value_outside_its_list() {
    let s = find("detail.time_format").expect("detail.time_format is registered");
    assert_eq!(s.default, "both");

    let dir = temp_dir("one-of");
    let err = write_value(Some(&dir), s, "xyz").unwrap_err();
    assert!(
        err.message.contains("iso, relative, both"),
        "the refusal must list the valid values: {}",
        err.message
    );
    // Refused before any filesystem work, like every other rejected write.
    assert!(!dir.exists(), "a refused write created {}", dir.display());

    write_value(Some(&dir), s, "relative").expect("a listed value is accepted");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `config.toml` that names every setting, among comments and keys that are
/// nobody's.
const EVERY_SETTING: &str = r#"# top comment
stray = 3
notify = { enabled = true }
mcp = { add_status = "triage" }
tokens = {
  enabled = true,
}
otlp.enabled = true
otlp.port = 4319

[theme]
name = "gruvbox"  # inline note
zeta = 1
alpha = "x"

[dashboard]
enabled = false
panels = " tasks , burndown"
refresh = "manual"
window = "30d"

[board]
port = 8080  # bookmarked

# daemon comment
[daemon]
idle_timeout = 15

[sync]
automatic = true

[tasks]
stalled_after = "2d"

[detail]
time_format = "iso"

[work]
agent = "codex"
codex_hook_hint = false

[extra]
thing = 1

[[arr]]
x = 1
"#;

/// What [`EVERY_SETTING`] holds.
const WANT: &[(&str, &str)] = &[
    ("theme.name", "gruvbox"),
    ("dashboard.enabled", "false"),
    ("dashboard.panels", "tasks,burndown"),
    ("dashboard.refresh", "manual"),
    ("dashboard.window", "30d"),
    ("tokens.enabled", "true"),
    ("otlp.enabled", "true"),
    ("otlp.port", "4319"),
    ("board.port", "8080"),
    ("daemon.idle_timeout", "15"),
    ("detail.time_format", "iso"),
    ("mcp.add_status", "triage"),
    ("work.agent", "codex"),
    ("work.codex_hook_hint", "false"),
    ("tasks.stalled_after", "2d"),
    ("sync.automatic", "true"),
];

/// #737: reads moved from the `toml` crate onto `toml_edit`, the crate
/// writes already used. Pinned here over a file naming EVERY `Home::Toml`
/// setting in every shape a hand-edited file takes — `[section]` headers,
/// a top-level inline table, TOML 1.1's multi-line inline table, dotted
/// keys, comments, unknown keys — and over a second file where every key
/// carries a wrong value. Values, mismatch wording and the unknown-key
/// warnings (in `toml::Table`'s sorted order) must read the same as they
/// did on the old parser, and a write of every key must keep the comments,
/// the unknown keys and the section order.
#[test]
fn every_setting_round_trips_through_one_parser() {
    let dir = temp_dir("roundtrip");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(&path, EVERY_SETTING).unwrap();
    let toml_keys: Vec<&str> = SETTINGS
        .iter()
        .filter(|s| s.home == Home::Toml)
        .map(|s| s.key)
        .collect();
    let mut covered: Vec<&str> = WANT.iter().map(|(k, _)| *k).collect();
    covered.sort_unstable();
    let mut all = toml_keys.clone();
    all.sort_unstable();
    assert_eq!(
        covered, all,
        "the fixture must name every Home::Toml setting"
    );
    for &(key, value) in WANT {
        let s = find(key).unwrap();
        assert_eq!(toml_value(Some(&dir), s).as_deref(), Some(value), "{key}");
        let strict = toml_value_strict(Some(&dir), s).unwrap();
        assert_eq!(strict.value.as_deref(), Some(value), "{key}");
        assert_eq!(strict.mismatch, None, "{key}");
    }
    let unknown = |k: &str| crate::config_cmd::unknown_key(k).message;
    assert_eq!(
        crate::config_cmd::config_file_warnings_in(&dir),
        vec![
            unknown("extra.thing"),
            unknown("notify.enabled"),
            unknown("theme.alpha"),
            unknown("theme.zeta")
        ],
    );

    // Every key written once more: the values land, nothing else moves.
    let next = [
        ("theme.name", "mono"),
        ("dashboard.enabled", "true"),
        ("dashboard.panels", "pulse, tasks"),
        ("dashboard.refresh", "auto"),
        ("dashboard.window", "week"),
        ("tokens.enabled", "false"),
        ("otlp.enabled", "false"),
        ("otlp.port", "4320"),
        ("board.port", "8081"),
        ("daemon.idle_timeout", "0"),
        ("detail.time_format", "both"),
    ];
    for (key, value) in next {
        write_value(Some(&dir), find(key).unwrap(), value).unwrap();
    }
    for (key, value) in next {
        let want = if key == "dashboard.panels" {
            "pulse,tasks"
        } else {
            value
        };
        assert_eq!(
            toml_value(Some(&dir), find(key).unwrap()).as_deref(),
            Some(want),
            "{key}"
        );
    }
    let text = std::fs::read_to_string(&path).unwrap();
    for kept in [
        "# top comment",
        "stray = 3",
        "notify = { enabled = true }",
        "name = \"mono\"  # inline note",
        "# daemon comment",
        "port = 8081  # bookmarked",
        "zeta = 1",
        "thing = 1",
        "[[arr]]",
    ] {
        assert!(text.contains(kept), "lost {kept:?}:\n{text}");
    }
    let at = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(
        at("[theme]") < at("[dashboard]")
            && at("[dashboard]") < at("[board]")
            && at("[board]") < at("[daemon]")
            && at("[daemon]") < at("[detail]")
            && at("[detail]") < at("[extra]"),
        "section order moved:\n{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other half of the round trip: every key with a value of the wrong
/// type or outside its vocabulary is `None` to the silent reader and a
/// mismatch naming the TOML type to the strict one.
#[test]
fn every_setting_reports_a_bad_value_the_way_the_old_parser_did() {
    let dir = temp_dir("roundtrip-bad");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        r#"[theme]
name = 42
[dashboard]
enabled = "true"
panels = "tasks,tasks"
refresh = "sometimes"
window = ["week"]
[tokens]
enabled = 1979-05-27
[otlp]
enabled = { on = true }
port = 0
[board]
port = "8080"
[daemon]
idle_timeout = 99999
[detail]
time_format = 'ISO'
[mcp]
add_status = 1.5
"#,
    )
    .unwrap();
    let want: [(&str, &str, Option<&str>); 12] = [
        ("theme.name", "integer", None),
        ("dashboard.enabled", "string", None),
        (
            "dashboard.panels",
            "string",
            Some("\"tasks\" appears twice; position is meaning, so a name appears once"),
        ),
        (
            "dashboard.refresh",
            "string",
            Some("\"sometimes\" is not one of auto, manual"),
        ),
        ("dashboard.window", "array", None),
        ("tokens.enabled", "datetime", None),
        ("otlp.enabled", "table", None),
        ("otlp.port", "integer", None),
        ("board.port", "string", None),
        ("daemon.idle_timeout", "integer", None),
        (
            "detail.time_format",
            "string",
            Some("\"ISO\" is not one of iso, relative, both"),
        ),
        ("mcp.add_status", "float", None),
    ];
    for (key, found, reason) in want {
        let s = find(key).unwrap();
        assert_eq!(toml_value(Some(&dir), s), None, "{key}");
        let m = toml_value_strict(Some(&dir), s)
            .unwrap()
            .mismatch
            .unwrap_or_else(|| panic!("{key} must mismatch"));
        assert_eq!(m.found, found, "{key}");
        assert_eq!(m.reason.as_deref(), reason, "{key}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// D359: a length of time in an estimate's words, `0` or `off` for never; a
/// typo is refused where it is written, and never silently read as "never".
#[test]
fn a_span_setting_takes_a_duration_and_two_words_for_never() {
    let s = find("tasks.stalled_after").expect("tasks.stalled_after is registered");
    let dir = temp_dir("span");
    for (written, means) in [
        ("24h", Some(24)),
        ("2d", Some(48)),
        ("0", None),
        ("off", None),
        ("PT0S", None),
        ("OFF", None),
    ] {
        write_value(Some(&dir), s, written).expect(written);
        let read = toml_value(Some(&dir), s).expect(written);
        let hours = parse_span(&read).expect(written).map(|d| d.as_hours());
        assert_eq!(hours, means, "{written}");
    }
    for bad in ["soon", "-1h", "", "24"] {
        let err = write_value(Some(&dir), s, bad).unwrap_err().message;
        assert!(err.contains("0 or off"), "{bad:?}: {err}");
    }
    std::fs::write(dir.join("config.toml"), "[tasks]\nstalled_after = 0\n").unwrap();
    assert_eq!(toml_value(Some(&dir), s).as_deref(), Some("0"));
    std::fs::write(
        dir.join("config.toml"),
        "[tasks]\nstalled_after = \"soon\"\n",
    )
    .unwrap();
    assert_eq!(toml_value(Some(&dir), s), None);
    let bad = toml_value_strict(Some(&dir), s).unwrap().mismatch.unwrap();
    assert!(bad.to_string().contains("\"soon\" is not"), "{bad}");
}
