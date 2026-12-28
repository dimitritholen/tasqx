//! The shared interactive foundation: terminal lifecycle, capability gating and
//! theme→ratatui style mapping (DESIGN.md D26).
//!
//! Everything in this module is deliberately small and boring, because the one
//! thing an interactive layer must never do is hand back a broken terminal. The
//! screens themselves ([`dashboard`], [`memory`], [`notes`], [`pick`],
//! [`settings`] and [`setup`]) hold no terminal state at all: they are pure
//! state machines that take a key and return an intent, and a `render` function
//! that draws into a ratatui `Frame`. That split is what makes a TUI testable in
//! a repo that fails the build on a warning — the untestable surface here is the
//! handful of lines that actually put a real console into raw mode.
//!
//! Each screen's driver — the data fetch and the alt-screen loop around it —
//! sits beside its widget: [`dashboard_screen`], [`memory_screen`],
//! [`notes_screen`] and [`pick_screen`]. The settings and setup screens are
//! driven from [`crate::config_cmd`] and [`crate::setup`], next to the verbs that
//! open them. [`fuzzy`] and [`list`] are the parts the screens share.

mod basic_sgr;
pub(crate) mod browser;
pub mod dashboard;
pub(crate) mod dashboard_screen;
mod floor;
pub(crate) mod fuzzy;
pub(crate) mod help;
mod key_bar;
pub(crate) mod keys;
pub(crate) mod list;
pub(crate) mod memo;
pub mod memory;
pub(crate) mod memory_screen;
pub mod notes;
pub(crate) mod notes_screen;
pub mod pick;
pub(crate) mod pick_screen;
mod printed;
pub(crate) mod reader;
mod restore;
mod search_line;
mod session;
pub mod settings;
pub mod setup;
mod surface;
pub(crate) mod task_row;
#[cfg(test)]
pub(crate) mod testing;
mod ticker;
mod typed_input;
mod viewport;

pub(crate) use floor::{draw_too_small, drew_warning, leaves, too_small, FLOOR};
pub(crate) use key_bar::key_bar;
pub use key_bar::{Hint, Key};
pub(crate) use printed::painted_line;
pub(crate) use search_line::{ctrl_chord, search_spans, SearchLine};
pub use session::{is_interactive, is_interactive_with, with_terminal};
pub(crate) use session::{Crossterm, Input, Term};
pub use surface::rt_style;
pub(crate) use surface::{band, context_ground, Surface};
pub(crate) use typed_input::discard_typed_input;
pub use viewport::first_visible;
pub(crate) use viewport::{line_at, shows};

#[cfg(test)]
mod tests;
