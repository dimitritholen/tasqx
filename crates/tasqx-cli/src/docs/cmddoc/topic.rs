//! The concept topics a command is filed under, and their names.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    GettingStarted,
    Projects,
    Capturing,
    Dates,
    Filters,
    Screens,
    Reminders,
    Reports,
    Daemon,
    Automation,
    JsonApi,
    Completion,
}

impl Topic {
    pub const ALL: [Topic; 12] = [
        Topic::GettingStarted,
        Topic::Projects,
        Topic::Capturing,
        Topic::Dates,
        Topic::Filters,
        Topic::Screens,
        Topic::Reminders,
        Topic::Reports,
        Topic::Daemon,
        Topic::Automation,
        Topic::JsonApi,
        Topic::Completion,
    ];
    pub fn slug(&self) -> &'static str {
        match self {
            Topic::GettingStarted => "getting-started",
            Topic::Projects => "projects",
            Topic::Capturing => "capturing",
            Topic::Dates => "dates",
            Topic::Filters => "filters",
            Topic::Screens => "screens",
            Topic::Reminders => "reminders",
            Topic::Reports => "reports",
            Topic::Daemon => "daemon",
            Topic::Automation => "automation",
            Topic::JsonApi => "json-api",
            Topic::Completion => "completion",
        }
    }
    pub fn title(&self) -> &'static str {
        match self {
            Topic::GettingStarted => "Getting started",
            Topic::Projects => "Projects",
            Topic::Capturing => "Capturing tasks",
            Topic::Dates => "Dates & recurrence",
            Topic::Filters => "Filter grammar",
            Topic::Screens => "Screens & browsing",
            Topic::Reminders => "Reminders",
            Topic::Reports => "Reports & charts",
            Topic::Daemon => "Daemon & watch",
            Topic::Automation => "Automation (MCP & API)",
            Topic::JsonApi => "JSON API",
            Topic::Completion => "Shell completion",
        }
    }
}
