use crate::theme::{default_theme, Caps, Ctx};
use crate::verbs::memory_superseded::{
    find_superseded_sources, superseded_matches, superseded_report, SupersededSource,
};

fn ctx() -> Ctx {
    Ctx::new(default_theme(), Caps::PLAIN)
}

/// The shape `run_memory_import` builds from a successful scan: a
/// `note:` line per candidate, and the `superseded` JSON key set.
#[test]
fn ok_with_candidates_notes_and_reports_them() {
    let found = Ok(vec![SupersededSource {
        id: "3f2".to_string(),
        source: "./docs/a.md".to_string(),
        matches: vec!["repo/docs/a.md".to_string()],
        same_file: true,
    }]);

    let (text, json) = superseded_report(&ctx(), found);

    assert!(text.contains("./docs/a.md"));
    assert!(text.contains("repo/docs/a.md"));
    assert!(text.contains("same file"));
    assert!(text.contains("tasqx memory rm 3f2"));
    let json = json.unwrap();
    assert_eq!(json[0]["id"], "3f2");
    assert_eq!(json[0]["same_file"], true);
}

/// #972: a legacy doc with no recorded file is only a HINT — the wording
/// must not claim it is the same file, because a bare `README.md` may be
/// any repo's.
#[test]
fn an_unknown_origin_candidate_is_worded_as_a_hint() {
    let found = Ok(vec![SupersededSource {
        id: "3f2".to_string(),
        source: "README.md".to_string(),
        matches: vec!["clouter/README.md".to_string()],
        same_file: false,
    }]);

    let (text, json) = superseded_report(&ctx(), found);

    assert!(!text.contains("same file"), "{text}");
    assert!(text.contains("no recorded file"), "{text}");
    assert!(text.contains("tasqx memory rm 3f2"));
    assert_eq!(json.unwrap()[0]["same_file"], false);
}

/// #972: which batch entries a stored doc is reported against, and how.
#[test]
fn superseded_matches_only_claims_the_same_file_when_the_origins_agree() {
    let batch = vec![(
        "clouter/README.md".to_string(),
        Some("/src/clouter/README.md".to_string()),
    )];

    // Another repo's doc under a legacy bare key: its file is known and
    // is not this one, so it is not reported at all.
    assert_eq!(
        superseded_matches("README.md", Some("/src/other/README.md"), &batch),
        None
    );
    // The same file under the legacy key: reported, as the same file.
    assert_eq!(
        superseded_matches("README.md", Some("/src/clouter/README.md"), &batch),
        Some((vec!["clouter/README.md".to_string()], true))
    );
    // No recorded file: reported as a hint only.
    assert_eq!(
        superseded_matches("README.md", None, &batch),
        Some((vec!["clouter/README.md".to_string()], false))
    );
    // A `./`-led spelling still counts as a suffix of the new key.
    assert_eq!(
        superseded_matches("./README.md", None, &batch),
        Some((vec!["clouter/README.md".to_string()], false))
    );
    // Not a suffix at all: nothing.
    assert_eq!(superseded_matches("docs/README.md", None, &batch), None);
}

/// #804: on unix `\` is legal inside one file name, so `docs/a\b.md` is
/// its own key and not a spelling of `docs/a/b.md`, either way round.
#[cfg(unix)]
#[test]
fn a_unix_backslash_file_name_is_not_a_spelling_of_the_slashed_path() {
    let slashed = vec![("repo/docs/a/b.md".to_string(), None)];
    assert_eq!(superseded_matches(r"docs/a\b.md", None, &slashed), None);
    let backslashed = vec![(r"repo/docs/a\b.md".to_string(), None)];
    assert_eq!(superseded_matches("docs/a/b.md", None, &backslashed), None);
    // The same literal name still matches itself as a suffix.
    assert_eq!(
        superseded_matches(r"docs/a\b.md", None, &backslashed),
        Some((vec![r"repo/docs/a\b.md".to_string()], false))
    );
}

/// One candidate whose `memory.get` fails (a doc removed between the
/// list and the get) is skipped; the other candidate's confirmed match
/// still comes back, rather than the whole scan ending in `Err`.
#[test]
fn a_failing_get_skips_that_candidate_and_keeps_the_rest() {
    let batch = vec![(
        "clouter/README.md".to_string(),
        Some("/src/clouter/README.md".to_string()),
    )];
    let mut call = |method: &str, params: &serde_json::Value| match method {
        "memory.list" => Ok(serde_json::json!({ "docs": [
            { "id": "gone", "source": "README.md" },
            { "id": "kept", "source": "./README.md" },
        ]})),
        "memory.get" if params["id"] == "kept" => {
            Ok(serde_json::json!({ "origin_path": "/src/clouter/README.md" }))
        }
        "memory.get" => Err(tasqx_core::ApiError::internal("no such doc")),
        other => panic!("unexpected call {other}"),
    };

    let found = find_superseded_sources(&mut call, &batch).expect("the scan survives");

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "kept");
    assert!(found[0].same_file);
}

/// No candidates: no note, no key — `run_memory_import` must not print an
/// empty line or set `superseded` to `[]`.
#[test]
fn ok_with_no_candidates_is_silent() {
    let (text, json) = superseded_report(&ctx(), Ok(Vec::new()));

    assert!(text.is_empty());
    assert!(json.is_none());
}

/// A failing scan (an unreachable backend after `memory.import` already
/// committed) must not fail the command: one `note:` line, no
/// `superseded` key, and the import's own result stands.
#[test]
fn err_becomes_one_note_and_no_superseded_key() {
    let found = Err(tasqx_core::ApiError::internal("store closed"));

    let (text, json) = superseded_report(&ctx(), found);

    assert!(text.contains("could not run"));
    assert!(text.contains("store closed"));
    assert!(json.is_none());
}
