//! What `memory search` prints and which docs it keeps.

use super::support::{bin, fresh_config_dir};

/// D125: `memory search` prints one record per hit: the title, where it
/// came from and the handle that opens it on one line, the words that matched
/// under it, cut to the terminal.
///
/// It printed three lines per hit (the title with `(doc · source)`, the
/// snippet, and `id <uuid>` on a line of its own), every line at the same
/// weight, and closed on `N hit(s)`. #346's first cut made it a table, and at
/// 60 and 80 columns the 36-cell id left room for the title alone: the matched
/// words were gone, and an annotation showed an id `memory show` refuses.
#[test]
fn memory_search_off_a_terminal_is_a_record_per_hit() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("memory-search-table");
    let run = |args: &[&str]| {
        bin("memory-search-table", &dir)
            .env("COLUMNS", "60")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let mut ids = Vec::new();
    for (title, body) in [
        ("Deploy checklist", "Run the smoke tests before the deploy."),
        (
            "Release notes style",
            "Write them for users, not for the deploy log.",
        ),
        ("Unrelated", "Nothing to see."),
    ] {
        let out = run(&["--json", "memory", "add", "--", title, body]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        ids.push(v["id"].as_str().expect("an id").to_string());
    }
    for args in [
        &["init", "work"][..],
        &["add", "Ship the thing"],
        &["annotate", "1", "the deploy went out on friday"],
    ] {
        assert!(run(args).status.success(), "seeding `{}`", args.join(" "));
    }

    let out = run(&["memory", "search", "deploy"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("\"deploy\"") && lines[0].contains("3 hits"),
        "the summary must name the query, set off, and what it found: {text}"
    );
    for l in &lines {
        assert!(l.width() <= 60, "{} cells at 60: {l:?}\n{text}", l.width());
    }
    let record = |head: &str, handle: &str| {
        let at = lines
            .iter()
            .position(|l| l.starts_with(head))
            .unwrap_or_else(|| panic!("no record for {head}: {text}"));
        assert!(
            lines[at].contains(handle),
            "the handle is not on the title's line: {:?}",
            lines[at]
        );
        assert!(
            lines[at + 1].starts_with("  ") && lines[at + 1].contains("deploy"),
            "the matched words are not under the title: {text}"
        );
    };
    record("Deploy checklist", &ids[0]);
    record("Release notes style", &ids[1]);
    // An annotation's handle is its task, the one `tasqx show` takes: the
    // annotation's own id is refused by `memory show`.
    record("Ship the thing", "annotation on #1");
    assert_eq!(
        lines.len(),
        2 + 2 * 3,
        "two lines per hit and nothing more: {text}"
    );
    assert!(!text.contains("hit(s)"), "the old trailer: {text}");

    // Bounded: both numbers, and the exact flag that shows the rest (rule 10).
    let out = run(&["memory", "search", "--limit", "1", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.contains("3 hits") && l.contains("1 shown")),
        "a bounded search must name both numbers: {text}"
    );
    assert!(
        text.contains("--limit 3"),
        "the flag that shows every hit is not named: {text}"
    );

    // A miss names the expression that produced it (D69). The summary's label
    // is cut to half the width, so the note carries it WHOLE: round 1 asserted
    // exactly one copy, which this round's review overturned (D125(a)).
    let out = run(&["memory", "search", "zebra"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.contains("0 hits") && text.contains("nothing matched"),
        "{text}"
    );
    let note = text
        .lines()
        .find(|l| l.contains("nothing matched"))
        .unwrap_or_else(|| panic!("no miss note: {text}"));
    assert!(
        note.contains("\"zebra\""),
        "the note does not carry the expression: {note:?}"
    );

    // D193: no entry holds both words, so the any-word fallback answers and
    // the screen says so rather than passing a partial match off as a full one.
    // Words only: in hybrid mode meaning answers first and the OR never runs
    // (D196).
    let out = run(&["memory", "search", "--mode", "lexical", "smoke", "friday"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.contains("\"smoke\" OR \"friday\"") && l.contains("2 hits")),
        "the summary names the OR that ran: {text}"
    );
    assert!(
        text.contains("no hit had every word — these match any word"),
        "{text}"
    );
    let out = run(&[
        "--json", "memory", "search", "--mode", "lexical", "smoke", "friday",
    ]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(v["relaxed"], true, "{v}");
}

/// Task #12/D135: a doc whose body opens with `---\nkey: value\n---\n`
/// (`scripts/demo-store.py`'s own `release-process` doc, verbatim) used to
/// put the fence and the raw `key: value` line straight into the snippet:
///
///     release-process  docs/release.md  01a09c55-...
///         …How an SDK release is cut, tagged and announced --- Cut the release…
///
/// D240: `memory search --source-prefix` reaches `memory.search` as
/// `source_prefix`, so only docs whose source starts with it come back.
#[test]
fn memory_search_source_prefix_keeps_only_matching_docs() {
    let dir = fresh_config_dir("memory-search-source-prefix");
    let run = |args: &[&str]| {
        bin("memory-search-source-prefix", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    for (source, title) in [(".lessons/a.md", "lesson"), ("docs/a.md", "adr")] {
        let out = run(&[
            "memory",
            "add",
            "--source",
            source,
            "--",
            title,
            "retries are bounded",
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = run(&[
        "--json",
        "memory",
        "search",
        "--source-prefix",
        ".lessons/",
        "retries",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let titles: Vec<&str> = v["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .map(|h| h["title"].as_str().expect("title"))
        .collect();
    assert_eq!(titles, ["lesson"], "{v}");
    assert_eq!(v["total"], 1, "{v}");
}

/// D135 indexes a leading frontmatter block as flattened prose (a derived
/// `docs.search_body`, never `docs.body` itself), so the snippet `memory
/// search` prints — the same JSON `memory.search` hands `tasqx_search_memory`
/// over MCP — carries neither the `---` delimiter nor a raw `key:` prefix,
/// and a term that lived only inside the frontmatter is still findable, while
/// `docs.body` itself (and so a `--json` read of it) stays exactly what was
/// written.
#[test]
fn memory_search_snippet_never_shows_a_frontmatter_fence() {
    let dir = fresh_config_dir("memory-search-frontmatter");
    let run = |args: &[&str]| {
        bin("memory-search-frontmatter", &dir)
            .env("COLUMNS", "100")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let out = run(&[
        "memory",
        "add",
        "--source",
        "docs/release.md",
        "--",
        "release-process",
        "---\ndescription: How an SDK release is cut, tagged and announced\n---\n\
         Cut the release branch on Monday, tag after the canary has run for a day, \
         and announce in the changelog feed once the packages are live.",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run(&["memory", "search", "release"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        !text.contains("---"),
        "a frontmatter delimiter leaked: {text}"
    );
    assert!(
        !text.contains("description:"),
        "raw `key: value` frontmatter leaked as body text: {text}"
    );

    // The description's own words still find the doc: flattening keeps the
    // text as prose, `memory.import`'s unrelated frontmatter cut (#228.4)
    // does not apply here.
    let out = run(&["memory", "search", "SDK"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    // The exact count line (review finding): a loose `contains("hits")`
    // would pass just as happily on "0 hits" as on the "1 hit" a word that
    // lives only in frontmatter must produce.
    let summary = text.lines().next().unwrap_or("");
    assert!(
        summary.trim_end().ends_with("1 hit") && !summary.contains("hits"),
        "a word that lived only in frontmatter must still find exactly one doc: {summary:?}"
    );
    assert!(text.contains("release-process"), "{text}");

    // `memory show` (`memory.get`) must agree: no client shows a raw fence.
    // `show` takes an id, not a query — reuse the id `memory search` names.
    let search_out = run(&["--json", "memory", "search", "release"]);
    let v: serde_json::Value = serde_json::from_slice(&search_out.stdout).expect("json");
    let id = v["hits"][0]["id"].as_str().expect("a doc id").to_string();
    let out = run(&["memory", "show", &id]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(!text.contains("---"), "`memory show` still fences: {text}");
    assert!(
        text.contains("description  How an SDK release is cut"),
        "{text}"
    );

    // `--json memory show` is `memory.get`'s raw result: the stored body,
    // fence and all, so a caller reading the JSON API directly (or
    // round-tripping via `store.export`/`store.import`) never loses it — the
    // human TEXT rendering above is the only surface that flattens.
    let out = run(&["--json", "memory", "show", &id]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let json_body = v["body"].as_str().expect("a body field");
    assert!(
        json_body.contains("---") && json_body.contains("description:"),
        "the JSON body must stay exactly what was written: {json_body:?}"
    );
}

/// #838 review: `--raw` is words only, so it takes `--mode lexical` — which
/// the API accepts — and is refused beside a mode that runs meaning, with
/// the engine's own reason, not clap's.
#[test]
fn raw_takes_mode_lexical_and_refuses_a_mode_with_meaning() {
    let dir = fresh_config_dir("raw-mode");
    let run = |args: &[&str]| {
        bin("raw-mode", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let out = run(&["memory", "add", "--", "Deploy", "run the smoke tests"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run(&["memory", "search", "--raw", "--mode", "lexical", "smok*"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Deploy"));
    for mode in ["hybrid", "semantic"] {
        let out = run(&["memory", "search", "--raw", "--mode", mode, "smok*"]);
        assert_eq!(out.status.code(), Some(2), "{mode}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("mode: lexical"), "{mode}: {err}");
    }
}
