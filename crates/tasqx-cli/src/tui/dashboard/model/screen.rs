//! What a layout answers with: the rung, and a rectangle per panel.

use super::panel_id::PanelId;

/// Where one panel goes. Coordinates are absolute and OUTER: row `y` is the
/// panel's title rule, and [`Placement::body`] is what may hold task text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placement {
    pub id: PanelId,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Placement {
    /// `(x, y, w, h)` of the rows this panel may write into. Never zero-height
    /// for a placed panel — that is the invariant the fit exists to keep.
    pub fn body(&self) -> (u16, u16, u16, u16) {
        (self.x, self.y + 1, self.w, self.h.saturating_sub(1))
    }
}

/// The two arrangements the screen has (D313).
///
/// Both give the task list the full width. They differ in where everything
/// else goes: under the list on a wide screen, and in the list's own place,
/// one panel at a time, on a narrow one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rung {
    /// One panel fills the frame, the focused one; the closing rule names
    /// the others and the number that brings each in.
    Narrow,
    /// The list on top, PROJECTS and ACTIVITY under it, and BURNDOWN, PULSE,
    /// EFFORT and TOKENS side by side under that.
    Wide,
}

/// The smallest frame the wide arrangement is used at.
///
/// Four metric panels side by side need 20 cells each to say anything, and
/// the list keeps at least ten rows above the two bands under it.
pub const WIDE_WIDTH: u16 = 96;

pub const WIDE_HEIGHT: u16 = 28;

/// Which arrangement a terminal of this size gets. Both axes must allow the
/// wide one: a 200x16 tmux split has room for columns and none for bands.
pub fn rung_for(width: u16, height: u16) -> Rung {
    if width >= WIDE_WIDTH && height >= WIDE_HEIGHT {
        Rung::Wide
    } else {
        Rung::Narrow
    }
}

/// The whole screen's geometry.
#[derive(Clone, Debug)]
pub struct Screen {
    pub rung: Rung,
    /// Row 0, full width.
    pub status: Placement,
    pub panels: Vec<Placement>,
    /// The frame's closing rule.
    pub rule_y: u16,
    /// The key line.
    pub footer_y: u16,
}

impl Screen {
    pub fn placement(&self, id: PanelId) -> Option<&Placement> {
        self.panels.iter().find(|p| p.id == id)
    }

    /// Whether the panels take turns in one rectangle — the narrow rung, where
    /// a digit brings its panel into the space the list had.
    pub fn has_slot(&self) -> bool {
        self.placement(PanelId::Slot).is_some()
    }
}

/// The floor below which the alternate screen is never entered (D58).
pub const MIN_WIDTH: u16 = 56;

pub const MIN_HEIGHT: u16 = 14;
