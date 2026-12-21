use super::*;
use crate::docs::generate;
use crate::docs::term::{snippet, term_screen};

/// A markdown page's rendered body, by id.
fn markdown_body(id: &str) -> String {
    markdown::PAGES
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no markdown page `{id}`"))
        .body
        .clone()
}

/// Pull every `snippet()` block out of a page as (command, output) pairs.
/// The page is the only source of truth here — the test reads what a reader
/// reads, not some parallel list an author has to remember to update.
///
/// A CAPTURED screen is not one of these, although [`term_screen`] wraps it
/// in the same `.snip` container: it carries a `pre.term` instead of a
/// `pre.out`, its command was executed against the demo store rather than
/// written for a reader to follow along with, and every claim it makes is
/// already guarded by the capture job re-running it (D149). The guards below
/// are about hand-written worked examples — whether the ids line up, whether
/// a project was created first — and a recording answers none of those
/// questions.
fn snippets_of(page: &str) -> Vec<(String, String)> {
    // The header `snippet()` writes, and `term_screen` does not.
    const SNIPPET_HEAD: &str =
        "<div class=\"snip-h\"><span class=\"dollar\">$</span><button class=\"copy\"";
    assert!(
        snippet("x", "y").contains(SNIPPET_HEAD)
            && !term_screen("x", "list").contains(SNIPPET_HEAD),
        "the two block shapes are no longer told apart by their header"
    );
    let mut out = Vec::new();
    for chunk in page.split("<div class=\"snip\">").skip(1) {
        // The two shapes differ in their header: `snippet` puts a Copy
        // button beside the `$`, `term_screen` does not, and the header is
        // the first thing in the chunk — which a `<pre class="term">` test
        // is not, since the next block on the page may be a `term_block`.
        if !chunk.starts_with(SNIPPET_HEAD) {
            continue;
        }
        let Some(c0) = chunk.find("<pre class=\"cmd\"><code>") else {
            continue;
        };
        let c0 = c0 + "<pre class=\"cmd\"><code>".len();
        let Some(c1) = chunk[c0..].find("</code></pre>") else {
            continue;
        };
        let cmd = unesc(&chunk[c0..c0 + c1]);
        let body = match chunk.find("<pre class=\"out\"><code>") {
            Some(o0) => {
                let o0 = o0 + "<pre class=\"out\"><code>".len();
                match chunk[o0..].find("</code></pre>") {
                    Some(o1) => unesc(&chunk[o0..o0 + o1]),
                    None => String::new(),
                }
            }
            None => String::new(),
        };
        out.push((cmd, body));
    }
    out
}

/// Inverse of `esc` for the entities `esc` emits — enough to compare text.
fn unesc(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The quickstart's ids must be the ids a reader actually gets. short_ids are
/// assigned 1,2,3… in creation order, so the Nth `add` on the page is #N — and
/// the page claimed the 2nd add printed "Added #3", because the blocks had been
/// captured against a store seeded with extra out-of-band tasks. A reader
/// following along desynchronised at step three: every later `why 1` / `done 4`
/// / `dep 2 1` on the page pointed at something else in their store.
#[test]
fn quickstart_add_ids_are_the_ids_a_reader_gets() {
    let adds: Vec<(String, String)> = snippets_of(&markdown_body("install"))
        .into_iter()
        .filter(|(cmd, _)| cmd.starts_with("tasqx add "))
        .collect();
    assert!(adds.len() >= 2, "the quickstart must actually add tasks");
    for (i, (cmd, out)) in adds.iter().enumerate() {
        // D126: an add echoes its card, which opens `▌ #N  Title`.
        let expected = format!("▌ #{}  ", i + 1);
        assert!(
            out.starts_with(&expected),
            "quickstart add #{} ({cmd:?}) shows {:?} — short_ids are handed out in \
             creation order, so it must show {expected:?}",
            i + 1,
            out.lines().next().unwrap_or("")
        );
    }
}

/// Nothing may appear in a quickstart output block that no quickstart command
/// creates. The working-set table used to list "Write the user guide", a task
/// added by no command on the page — a ghost row inherited from the scratch
/// store the blocks were captured against, which also made the row count wrong.
#[test]
fn quickstart_output_never_shows_a_task_no_command_creates() {
    let snips = snippets_of(&markdown_body("install"));
    // Titles the page creates: the first line of each `add` block is its
    // card, `▌ #N  Title` (D126), which echoes the stored title back.
    let created: Vec<String> = snips
        .iter()
        .filter(|(cmd, _)| cmd.starts_with("tasqx add "))
        .filter_map(|(_, out)| {
            out.lines()
                .next()
                .and_then(|l| l.split_once("  "))
                .map(|(_, title)| title.trim().to_string())
        })
        .collect();
    assert!(
        !created.is_empty(),
        "no add blocks found — did the page change shape?"
    );

    // Rows of the working-set table.
    //
    // Matched on either spelling: the quickstart showed a bare `tasqx` until
    // D58 gave that a second meaning on a terminal, and the page now spells
    // the verb. What this guard is about — D20, a documented table showing a
    // task no documented command creates — is the same either way, so it
    // accepts both rather than pinning the page to one wording.
    let (_, table) = snips
        .iter()
        .find(|(cmd, _)| matches!(cmd.trim(), "tasqx" | "tasqx list"))
        .expect("the quickstart must show the working set");
    let rows: Vec<&str> = table
        .lines()
        .filter(|l| {
            l.starts_with("   ") && l.trim().chars().next().is_some_and(|c| c.is_ascii_digit())
        })
        .collect();

    for row in &rows {
        let named = created.iter().any(|t| row.contains(t.as_str()));
        assert!(
            named,
            "working-set row {row:?} shows a task no documented command creates"
        );
    }
    // …and the summary line the table OPENS with must agree with the rows
    // under it. It is the first line rather than the last since the
    // trailer moved to the top of the table; the count reads `1 task` /
    // `N tasks`, which is what `render::plural_tasks` prints.
    let want = if rows.len() == 1 {
        "1 task".to_string()
    } else {
        format!("{} tasks", rows.len())
    };
    assert!(
        table
            .lines()
            .next()
            .is_some_and(|first| first.contains(&want)),
        "the table shows {} rows but its summary line disagrees:\n{table}",
        rows.len()
    );
    assert_eq!(
        rows.len(),
        created.len(),
        "every created task should be in the working set"
    );
}

/// D23: a documented command that *files* a task into a project may only
/// name a project a documented `init` creates. The guide is one narrative
/// against one store, so this reads every page's commands, not just the
/// quickstart's.
///
/// The blocks were captured when `project:` was free-form, so
/// `project:home` appeared on two pages with no `init home` anywhere — a
/// command that, under D23, exits 4 for any reader who types it. The page
/// claims nothing on it is illustrative; this is the same class of rot D20's
/// guards exist for, one rule later.
#[test]
fn every_documented_project_is_one_a_documented_init_creates() {
    let doc = generate();
    let snips = snippets_of(&doc);
    let commands: Vec<String> = snips
        .iter()
        .flat_map(|(cmd, _)| cmd.lines())
        .map(|l| l.trim().to_string())
        .collect();

    // Projects the page creates: `tasqx init <name> [--desc ...]`.
    let created: Vec<String> = commands
        .iter()
        .filter_map(|c| c.strip_prefix("tasqx init "))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(str::to_string)
        .collect();
    assert!(
        !created.is_empty(),
        "the guide must create a project somewhere"
    );

    // Only the verbs that WRITE a project have to name a live one: `list`,
    // `export` and friends take a filter, and a filter may name anything.
    let writes: Vec<&String> = commands
        .iter()
        .filter(|c| {
            ["add", "a", "new", "modify", "mod", "m", "edit"]
                .iter()
                .any(|v| c.starts_with(&format!("tasqx {v} ")))
        })
        .collect();
    assert!(
        !writes.is_empty(),
        "the guide must show an add — did the page change shape?"
    );

    let clean = |s: &str| {
        s.trim_matches(|c| c == '"' || c == '\\' || c == '\'')
            .to_string()
    };
    let mut named: Vec<String> = Vec::new();
    for c in &writes {
        for tok in c.split_whitespace() {
            let tok = tok.trim_start_matches(['"', '\\']);
            if let Some(p) = tok
                .strip_prefix("project:")
                .or_else(|| tok.strip_prefix("proj:"))
            {
                named.push(clean(p));
            }
        }
        let mut it = c.split_whitespace();
        while let Some(tok) = it.next() {
            if tok == "--project" {
                if let Some(p) = it.next() {
                    named.push(clean(p));
                }
            }
        }
    }
    assert!(
        !named.is_empty(),
        "the guide must show a project: on an add — did the sugar change?"
    );

    for p in &named {
        assert!(
            created.contains(p),
            "a documented command files a task into project {p:?}, which no documented \
             `tasqx init` creates — under D23 that command exits 4 for the reader. \
             Documented inits: {created:?}"
        );
    }
}

/// A reader who cannot see D24 in the guide has no way to explain a report
/// count that looks too low — the tasks are still in the store, still listed
/// by `tasqx list`, just absent from the roll-up. The VERBS/METHODS drift
/// guards cannot catch this: the rule is prose, not a table they render from.
#[test]
fn reports_section_states_which_statuses_count() {
    let doc = generate();
    let reports = doc
        .split("<span id=\"h-reports\"></span>")
        .nth(1)
        .expect("a Reports section")
        .split("<h")
        .next()
        .unwrap();
    assert!(
        reports.contains("cancelled"),
        "the reports section must name the excluded status: {reports}"
    );
    assert!(
        reports.contains("--all"),
        "and the escape hatch from it: {reports}"
    );
}

/// The store path the guide prints must be the one the binary actually opens.
/// It said `%APPDATA%\tasqx\tasks.db` while `db_path()` opens
/// `%APPDATA%\tasqx\tasqx\data\tasks.db` — a reader following the page looked
/// for their data in a directory that does not exist. The VERBS/METHODS drift
/// guards cannot see this: a path is prose, not a table they render from.
#[cfg(windows)]
#[test]
fn documented_store_path_matches_the_real_one() {
    let dirs = directories::ProjectDirs::from("dev", "tasqx", "tasqx")
        .expect("a data dir on this platform");
    let real = dirs.data_dir().join("tasks.db");
    // Compare the tail below %APPDATA%, which is the part the page spells out.
    let tail: Vec<_> = real
        .components()
        .rev()
        .take(4)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\\");
    assert_eq!(
        tail, "tasqx\\tasqx\\data\\tasks.db",
        "db_path()'s shape changed"
    );

    // The page holds the path as ordinary text (the `\\` in the source literal
    // is one backslash at runtime), so a plain substring check is the whole test.
    let doc = generate();
    assert!(
        doc.contains(&tail),
        "the guide does not print the real store path ({tail})"
    );
}

/// The unix sibling of the guard above, for the same reason: the page used
/// to spell only the Windows path, so a Linux or macOS reader had nothing
/// to check theirs against — and `ProjectDirs` flattens differently per
/// platform (one plain `tasqx` segment on Linux, `dev.tasqx.tasqx` on
/// macOS), which is exactly the kind of fact prose gets wrong.
#[cfg(unix)]
#[test]
fn documented_store_path_matches_the_real_one() {
    let proj = directories::ProjectDirs::from("dev", "tasqx", "tasqx")
        .expect("a data dir on this platform");
    let base = directories::BaseDirs::new().expect("a home dir on this platform");
    let real = proj.data_dir().join("tasks.db");
    // Compare the tail below the platform data root. `$XDG_DATA_HOME` moves
    // the root, never the project-specific part, so this stays true on a
    // machine that relocates its data dir.
    let tail = real
        .strip_prefix(base.data_dir())
        .expect("the project dir lives under the platform data dir")
        .to_string_lossy()
        .into_owned();
    let documented = if cfg!(target_os = "macos") {
        "~/Library/Application Support/dev.tasqx.tasqx/tasks.db"
    } else {
        "~/.local/share/tasqx/tasks.db"
    };
    assert!(
        documented.ends_with(&tail),
        "db_path()'s shape changed: the real path ends in {tail:?}, the page prints {documented:?}"
    );

    let doc = generate();
    assert!(
        doc.contains(documented),
        "the guide does not print the real store path ({documented})"
    );
}

/// tasqx audit 2026-09 #226.6: neither `tasqx manual` nor this HTML guide
/// named a single dashboard key binding beyond `p`/enter/q/esc/ctrl-c —
/// the rest (`1-8`, `tab`/`S-tab`, `j`/`k`, `g`/`G`, `r`/`R`, `w`, `l`)
/// lived only behind the in-screen `?` overlay. Checked against the live
/// `KEYS` table, not a retyped list, so a binding added to the overlay
/// and not here fails the build.
#[test]
fn dashboard_page_names_every_key_binding_from_the_live_table() {
    let doc = generate();
    for key in crate::tui::dashboard::KEYS {
        let spelling = key.keys.split(" / ").next().unwrap_or(key.keys);
        assert!(
            doc.contains(&esc(spelling)),
            "the dashboard page never mentions the `{}` binding (help: {:?})",
            key.keys,
            key.help
        );
    }
}

/// Every urgency gauge in a sample agrees with the renderer at the
/// figure printed beside it. The agenda block drew `▄▄▃▁ 12.0` from before
/// D119, where the bar fills at `urgency::DUE_WEIGHT` (12) — a sample
/// nobody had replayed, showing a screen this build cannot produce (#562).
#[test]
fn every_gauge_in_a_sample_matches_the_renderer() {
    let wrong = crate::render::gauges_disagreeing(&generate());
    assert!(
        wrong.is_empty(),
        "{} gauge(s) in the guide disagree with the renderer:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// One sidebar entry per topic (#699). The hand-written site pages and the
/// wiki once covered the same topics side by side under "Using tasqx", so
/// a reader could not tell which to open. Two labels in one section that
/// share a significant word are two entries for one topic.
///
/// Scoped to `using`, where the two sets met. The Guides section reuses
/// "agent" across three guides that are about different things.
#[test]
fn no_two_using_pages_share_a_topic_word() {
    const FILLER: [&str; 12] = [
        "and", "the", "a", "an", "of", "on", "in", "with", "to", "for", "tasqx", "tasks",
    ];
    let mut seen: Vec<(String, String)> = Vec::new();
    for pg in PAGES.iter().filter(|p| p.section == "using") {
        let label = pg.label.replace("&amp;", " ").to_ascii_lowercase();
        let words: std::collections::BTreeSet<&str> = label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty() && !FILLER.contains(w))
            .collect();
        for w in words {
            if let Some((_, other)) = seen.iter().find(|(sw, _)| sw == w) {
                panic!(
                    "`{}` and `{other}` both list `{w}` under Using tasqx — one topic, one page",
                    pg.id
                );
            }
            seen.push((w.to_string(), pg.id.clone()));
        }
    }
}

/// Every id the five merged site pages ever shipped still resolves
/// (#699): the page ids to the page that absorbed them, and the `#h-…`
/// heading ids D226 froze to a heading somewhere on a page. The list is
/// typed here, not read from the tables that implement it, so deleting an
/// alias from them fails this instead of agreeing with itself.
#[test]
fn the_ids_of_the_merged_site_pages_still_resolve() {
    const PAGE_IDS: [(&str, &str); 5] = [
        ("scheduling", "wiki-dates-reminders-and-recurrence"),
        ("reminders", "wiki-dates-reminders-and-recurrence"),
        ("daemon", "wiki-dashboard-and-live-view"),
        ("data", "wiki-import-and-export"),
        ("themes", "wiki-settings-and-themes"),
    ];
    const HEADING_IDS: [&str; 28] = [
        "h-the-four-date-fields",
        "h-what-you-can-write",
        "h-the-rules-that-resolve-ambiguity",
        "h-a-leading-hyphen-needs-no-escaping",
        "h-estimates",
        "h-recurrence",
        "h-missed-occurrences-collapse",
        "h-month-end--precisely",
        "h-the-two-forms",
        "h-who-delivers-them",
        "h-it-fires-exactly-once",
        "h-delivery-never-fails",
        "h-firing-one-by-hand",
        "h-one-shot-or-daemon-",
        "h-socket-addresses",
        "h-running-it",
        "h-watch",
        "h-export",
        "h-filtered-exports-and-dependency-edges",
        "h-what-a-document-carries",
        "h-import",
        "h-a-field-the-schema-does-not-name-is-rejected",
        "h-a-dangling-edge-is-rejected--not-repaired",
        "h-recipes",
        "h-themes",
        "h-reports",
        "h-charts",
        "h-the-html-report",
    ];
    let doc = generate();
    let page_of = |id: &str| -> String {
        let at = doc
            .find(&format!(" id=\"{id}\""))
            .unwrap_or_else(|| panic!("no element carries the frozen id `{id}`"));
        assert_eq!(
            doc.matches(&format!(" id=\"{id}\"")).count(),
            1,
            "the frozen id `{id}` is on more than one element"
        );
        let before = &doc[..at];
        let from = before
            .rfind("<section class=\"page\" id=\"")
            .expect("an id outside any page");
        before[from + 26..]
            .split('"')
            .next()
            .expect("a page id")
            .to_string()
    };
    for (old, new) in PAGE_IDS {
        assert_eq!(page_of(old), new, "`#{old}` no longer opens `{new}`");
        assert!(
            !PAGES.iter().any(|p| p.id == old),
            "`{old}` is back in the sidebar beside the page that absorbed it"
        );
    }
    for id in HEADING_IDS {
        page_of(id);
    }
}
