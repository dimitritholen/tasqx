//! The markdown files the guide is made of, and the page each one is.

/// One markdown file, compiled in.
pub(in crate::docs) struct Source {
    /// The page's hash route. **Frozen**, like every id.
    pub(in crate::docs) id: &'static str,
    /// The [`super::super::pages::GROUPS`] entry it is under.
    pub(in crate::docs) group: &'static str,
    /// The sidebar entry; empty for the page's own title.
    pub(super) label: &'static str,
    /// The path under `docs/`.
    pub(super) file: &'static str,
    pub(super) text: &'static str,
}

impl Source {
    /// The file's name without its folder, which is how files link each other.
    pub(super) fn name(&self) -> &'static str {
        self.file.rsplit('/').next().unwrap_or(self.file)
    }

    /// What a heading's slug is prefixed with to make its id: `h-` in
    /// `docs/site`, and the file's own prefix everywhere else, so two pages may
    /// both have a heading "tasqx why". **Frozen**, like the ids.
    pub(super) fn heading_prefix(&self) -> String {
        let stem = self.name().trim_end_matches(".md").to_ascii_lowercase();
        match self.file.split('/').next() {
            Some("site") => "h-".to_string(),
            Some("guides") => format!("guide-{stem}--"),
            _ => format!("wiki-{stem}--"),
        }
    }
}

/// One row of [`SOURCES`]. A macro because `include_str!` takes a literal.
macro_rules! source {
    ($id:literal, $group:literal, $label:literal, $file:literal) => {
        Source {
            id: $id,
            group: $group,
            label: $label,
            file: $file,
            text: include_str!(concat!("../../../../../docs/", $file)),
        }
    };
}

/// Every page of prose, in the order the sidebar lists them.
///
/// [`tests::every_markdown_file_is_a_page_or_deliberately_not`] reads the
/// folders and fails on a file that is in neither this table nor
/// [`NOT_A_PAGE`].
pub(in crate::docs) const SOURCES: &[Source] = &[
    source!("overview", "start", "Overview", "site/overview.md"),
    source!("install", "start", "Install", "wiki/Getting-Started.md"),
    source!("wiki-first-tasks", "start", "", "wiki/First-Tasks.md"),
    source!(
        "wiki-connect-your-agent",
        "start",
        "",
        "wiki/Connect-Your-Agent.md"
    ),
    source!("wiki-desktop-app", "start", "", "wiki/Desktop-App.md"),
    source!(
        "wiki-adding-and-editing-tasks",
        "tasks",
        "Add and edit tasks",
        "wiki/Adding-and-Editing-Tasks.md"
    ),
    source!(
        "wiki-finding-tasks",
        "tasks",
        "Find tasks",
        "wiki/Finding-Tasks.md"
    ),
    source!(
        "wiki-working-on-tasks",
        "tasks",
        "Work on tasks",
        "wiki/Working-on-Tasks.md"
    ),
    source!(
        "wiki-dates-reminders-and-recurrence",
        "tasks",
        "Dates and reminders",
        "wiki/Dates-Reminders-and-Recurrence.md"
    ),
    source!("wiki-projects", "tasks", "", "wiki/Projects.md"),
    source!(
        "wiki-dashboard-and-live-view",
        "tasks",
        "Full-screen views",
        "wiki/Dashboard-and-Live-View.md"
    ),
    source!(
        "wiki-reports-and-charts",
        "tasks",
        "Reports and charts",
        "wiki/Reports-and-Charts.md"
    ),
    source!("wiki-notes", "tasks", "", "wiki/Notes.md"),
    source!("wiki-memory", "tasks", "", "wiki/Memory.md"),
    source!("guide-examples", "tasks", "", "guides/examples.md"),
    source!(
        "guide-ai-agent-workflow",
        "agents",
        "The agent loop",
        "guides/ai-agent-workflow.md"
    ),
    source!(
        "wiki-several-agents",
        "agents",
        "",
        "wiki/Several-Agents.md"
    ),
    source!(
        "guide-agent-starter-prompt",
        "agents",
        "Instructions to paste",
        "guides/agent-starter-prompt.md"
    ),
    source!(
        "guide-self-improving-agent",
        "agents",
        "Session retrospective",
        "guides/self-improving-agent.md"
    ),
    source!(
        "guide-token-accounting",
        "agents",
        "Token accounting",
        "guides/token-accounting.md"
    ),
    source!(
        "wiki-settings-and-themes",
        "data",
        "Settings and themes",
        "wiki/Settings-and-Themes.md"
    ),
    source!("wiki-the-daemon", "data", "", "wiki/The-Daemon.md"),
    source!(
        "wiki-syncing-between-machines",
        "data",
        "Sync between machines",
        "wiki/Syncing-Between-Machines.md"
    ),
    source!(
        "wiki-import-and-export",
        "data",
        "Export and import",
        "wiki/Import-and-Export.md"
    ),
    source!("commands", "reference", "", "site/commands.md"),
    source!("filters", "reference", "Filter grammar", "site/filters.md"),
    source!("mcp", "reference", "MCP tools", "site/mcp.md"),
    source!("api", "reference", "JSON API", "site/api.md"),
    source!("objects", "reference", "", "site/objects.md"),
    source!(
        "wiki-exit-codes-and-files",
        "reference",
        "",
        "wiki/Exit-Codes-and-Files.md"
    ),
    source!(
        "guide-writing-a-connector",
        "reference",
        "Writing a connector",
        "guides/writing-a-connector.md"
    ),
];

/// Markdown files that are not pages, each with the reason.
pub(super) const NOT_A_PAGE: &[(&str, &str)] = &[(
    "wiki/Home.md",
    "It is the table of contents of the folder on GitHub. Here the sidebar and \
     the Commands page are that, and they are generated.",
)];

/// The text of one page of `docs/wiki` or `docs/guides`, by file name: `tasqx manual` renders
/// its topics from the files the site reads.
///
/// # Panics
/// On a name that is not in [`SOURCES`]: the callers name literals, so a miss
/// is a typo.
pub(crate) fn wiki_source(file: &str) -> &'static str {
    SOURCES
        .iter()
        .find(|s| s.file.split_once('/').is_some_and(|(_, name)| name == file))
        .map(|s| s.text)
        .unwrap_or_else(|| panic!("`{file}` is not a page of the guide"))
}
