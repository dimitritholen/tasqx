//! The panels' names, digits and titles.

/// The panels, in the order they are numbered on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PanelId {
    /// The one task list (D80). NOW, NEXT UP, DUE, BLOCKED and RECENT were
    /// five panels over the same rows — a task could be drawn three times on
    /// one screen while the panel answering "what now" truncated at fifteen of
    /// twenty-four — and they fold in here as a marker, a column and a sort.
    Tasks,
    Projects,
    Burndown,
    /// How the work is moving: throughput, cycle time, what is aging.
    Pulse,
    /// What the open work will cost, and what it has cost.
    Effort,
    Tokens,
    /// Tasks done per day over the last weeks, as a heatmap (D318).
    Activity,
    /// The one rectangle of the narrow rung, drawn as whichever panel is
    /// focused (D313): the panels take turns in the space the list has.
    Slot,
}

/// The panels `dashboard.panels` may name, in the built-in order.
///
/// Hand-written because a `&'static [&'static str]` cannot be derived from the
/// enum at const time — so a test binds the two instead
/// (`the_panel_vocabulary_round_trips`), the shape `docs.rs` already uses
/// against clap. `Slot` is absent on purpose: it is a layout artefact, not a
/// panel anyone can ask for.
pub const PANEL_NAMES: &[&str] = &[
    "tasks", "projects", "burndown", "pulse", "effort", "tokens", "activity",
];

/// The panel names D80 retired, and the panel each now means.
///
/// A config that says `dashboard.panels = "now,next,due"` was written against a
/// screen that existed; rejecting it as five unknown words would be the tool
/// telling a reader their setting is wrong when what happened is that it moved.
/// They all resolve to `tasks`, which is where their rows went.
pub const RETIRED_PANEL_NAMES: [&str; 5] = ["now", "next", "due", "blocked", "recent"];

/// Every word `dashboard.panels` accepts: the panels, plus the names D80
/// retired.
///
/// Separate from [`PANEL_NAMES`] because the two answer different questions.
/// `PANEL_NAMES` is what the setting OFFERS — what `config list` prints and
/// what a reader should type. This is what it TOLERATES, so a file written
/// against the eight-panel screen still validates instead of being refused
/// word by word for naming panels that used to exist.
pub const ACCEPTED_PANEL_NAMES: [&str; 12] = [
    "tasks", "projects", "burndown", "pulse", "effort", "tokens", "activity", "now", "next", "due",
    "blocked", "recent",
];

impl PanelId {
    /// The name this panel goes by in config and in the `--json` document.
    /// `Slot` has none — nothing configures it.
    pub fn slug(self) -> Option<&'static str> {
        Some(match self {
            PanelId::Tasks => "tasks",
            PanelId::Projects => "projects",
            PanelId::Pulse => "pulse",
            PanelId::Effort => "effort",
            PanelId::Burndown => "burndown",
            PanelId::Tokens => "tokens",
            PanelId::Activity => "activity",
            PanelId::Slot => return None,
        })
    }

    /// The panel a config value names, or `None` for a word that is not one.
    pub fn from_slug(s: &str) -> Option<PanelId> {
        if RETIRED_PANEL_NAMES.contains(&s) {
            return Some(PanelId::Tasks);
        }
        // Walked over `PANEL_NAMES` rather than a second list of the same
        // panels written out here — that pair is exactly the drift
        // `the_panel_vocabulary_round_trips` exists to catch, and the cheapest
        // way to pass it is not to have the pair.
        PANEL_NAMES
            .iter()
            .find(|name| **name == s)
            .and_then(|name| {
                [
                    PanelId::Tasks,
                    PanelId::Projects,
                    PanelId::Burndown,
                    PanelId::Pulse,
                    PanelId::Effort,
                    PanelId::Tokens,
                    PanelId::Activity,
                ]
                .into_iter()
                .find(|p| p.slug() == Some(*name))
            })
    }

    /// The digit that focuses (or, in the slot, places) this panel.
    pub fn digit(self) -> Option<u8> {
        Some(match self {
            PanelId::Tasks => 1,
            PanelId::Projects => 2,
            PanelId::Burndown => 3,
            PanelId::Pulse => 4,
            PanelId::Effort => 5,
            PanelId::Tokens => 6,
            PanelId::Activity => 7,
            PanelId::Slot => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            PanelId::Tasks => "TASKS",
            PanelId::Projects => "PROJECTS",
            PanelId::Pulse => "PULSE",
            PanelId::Effort => "EFFORT",
            PanelId::Burndown => "BURNDOWN",
            PanelId::Tokens => "TOKENS",
            PanelId::Activity => "ACTIVITY",
            PanelId::Slot => "ANALYTICS",
        }
    }
}
