//! Where each topic's text lives in `docs/wiki`, and reading it out once.

use super::shapes::shapes;
use crate::docs::cmddoc::Topic;

/// The sections of the first page that a terminal reader needs.
const FIRST_TASKS: &[&str] = &[
    "",
    "Make a project",
    "Add a task",
    "Look at the working set",
    "Work it, finish it",
    "The whole loop is four commands",
    "Getting help",
];

/// Where each topic's text lives: `(wiki page, sections)`, a section named by
/// its `## ` heading and `""` standing for the page's opening above the first
/// one. No sections named means the whole page.
///
/// The files are the one copy of this prose: the site renders them too,
/// so the terminal and the browser cannot tell a reader two different things.
fn topic_source(t: Topic) -> &'static [(&'static str, &'static [&'static str])] {
    match t {
        Topic::GettingStarted => &[
            ("First-Tasks.md", FIRST_TASKS),
            ("Exit-Codes-and-Files.md", &["Where your data lives"]),
        ],
        Topic::Projects => &[("Projects.md", &[])],
        Topic::Capturing => &[(
            "Adding-and-Editing-Tasks.md",
            &["", "tasqx add", "tasqx modify", "What a write prints"],
        )],
        Topic::Dates => &[
            (
                "Dates-Reminders-and-Recurrence.md",
                &["", "Writing a date", "The four date fields", "Recurrence"],
            ),
            ("Finding-Tasks.md", &["tasqx agenda"]),
        ],
        Topic::Filters => &[("Finding-Tasks.md", &["The filter language"])],
        Topic::Screens => &[
            (
                "Dashboard-and-Live-View.md",
                &[
                    "",
                    "Screens and pipes",
                    "tasqx dashboard",
                    "tasqx watch",
                    "tasqx board",
                ],
            ),
            ("Working-on-Tasks.md", &["tasqx pick"]),
        ],
        Topic::Reminders => &[("Dates-Reminders-and-Recurrence.md", &["Reminders"])],
        Topic::Reports => &[
            ("Reports-and-Charts.md", &[]),
            ("Settings-and-Themes.md", &["tasqx theme"]),
        ],
        Topic::Daemon => &[
            ("The-Daemon.md", &[]),
            ("Dashboard-and-Live-View.md", &["tasqx watch"]),
        ],
        Topic::Automation => &[
            (
                "Connect-Your-Agent.md",
                &["", "tasqx setup", "tasqx mcp", "tasqx api"],
            ),
            ("Several-Agents.md", &["One rule for anything automated"]),
        ],
        Topic::JsonApi => &[
            ("Connect-Your-Agent.md", &["tasqx api"]),
            ("token-accounting.md", &["tasqx tokens"]),
        ],
        Topic::Completion => &[("Settings-and-Themes.md", &["Shell completion"])],
    }
}

/// Each topic's text, in the four shapes [`body`] reads — prose at the
/// margin, a heading in capitals, `  term\tdefinition` rows, and indented
/// code — read out of the wiki pages [`topic_source`] names. Parsed once.
pub(super) fn topic_body(t: Topic) -> &'static str {
    static BODIES: std::sync::LazyLock<Vec<String>> =
        std::sync::LazyLock::new(|| Topic::ALL.iter().map(|t| read_topic(*t)).collect());
    let i = Topic::ALL
        .iter()
        .position(|x| *x == t)
        .expect("every topic is in Topic::ALL");
    &BODIES[i]
}

fn read_topic(t: Topic) -> String {
    let mut out = String::new();
    for (file, sections) in topic_source(t) {
        let src = crate::docs::wiki_source(file);
        out.push_str(&shapes(&wiki_sections(file, src, sections)));
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

/// The named sections of a wiki page, whole: each from its `## ` heading to
/// the next one. Panics on a name the page does not have, which is a typo in
/// [`topic_source`] or a heading renamed under it.
fn wiki_sections(file: &str, src: &str, wanted: &[&str]) -> String {
    // `(heading, text)`, the opening first under `""`. A `#` inside a fence
    // is code, not a heading.
    let mut parts: Vec<(String, String)> = vec![(String::new(), String::new())];
    let mut fenced = false;
    for line in src.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("# ") {
            continue;
        }
        if !fenced {
            if let Some(h) = line.strip_prefix("## ") {
                parts.push((h.trim().to_string(), String::new()));
            }
        }
        let text = &mut parts.last_mut().expect("never empty").1;
        text.push_str(line);
        text.push('\n');
    }
    if wanted.is_empty() {
        return parts.into_iter().map(|(_, text)| text).collect();
    }
    wanted
        .iter()
        .map(|w| {
            parts
                .iter()
                .find(|(h, _)| h == w)
                .map(|(_, text)| text.clone())
                .unwrap_or_else(|| panic!("docs/wiki/{file} has no section `## {w}`"))
        })
        .collect()
}
