//! The render context every screen draws with.

use tasqx_core::markdown::TimeFormat;

use crate::theme::caps::Caps;
use crate::theme::roles::Theme;

/// The bundle every render function receives: the active theme + the detected
/// terminal capability + how wide the surface is. One lookup surface, so no
/// command hard-codes a color — or a column width.
pub struct Ctx {
    pub theme: Theme,
    pub caps: Caps,
    /// How many CELLS wide a table may lay itself out over. Not a capability
    /// (it changes when the user drags a window edge, and `Caps` is `Copy` state
    /// several tests build by literal), so it rides on the context instead.
    pub cols: usize,
    /// How the task-detail view writes timestamps and durations
    /// (`detail.time_format`, resolved once per process the same way the MCP
    /// server already does — see `config_cmd::config_detail_time_format`).
    /// Defaults to [`TimeFormat::Both`], `detail.time_format`'s own default, so
    /// a `Ctx` built by a test or another render path that never calls
    /// [`Ctx::with_time_format`] renders exactly as before this field existed.
    pub time_format: TimeFormat,
}

impl Ctx {
    /// The width to lay out for when the real one is unknowable — piped,
    /// redirected, or a terminal that will not answer. Deliberately a constant
    /// rather than "unbounded": a pipe has no width, and a table that grows to
    /// its content there would be a different shape for every store, which is
    /// exactly what a script diffing two runs must not see.
    pub const DEFAULT_COLS: usize = 100;
    /// Narrower than this and the table has no room for its own headers, so the
    /// minimum column budgets take over and rows are allowed to overflow.
    pub const MIN_COLS: usize = 40;
    /// An ultrawide terminal is not an invitation to draw a 300-cell row; past
    /// this the eye loses the line it is reading (see `typography`).
    pub const MAX_COLS: usize = 160;

    pub fn new(theme: Theme, caps: Caps) -> Self {
        Ctx {
            theme,
            caps,
            cols: Self::DEFAULT_COLS,
            time_format: TimeFormat::Both,
        }
    }

    /// Lay out for `cols` cells, clamped to the range a table can actually use.
    pub fn with_cols(mut self, cols: usize) -> Self {
        self.cols = cols.clamp(Self::MIN_COLS, Self::MAX_COLS);
        self
    }

    /// Render timestamps and durations per `detail.time_format` (D49's "on
    /// the one retreat" reaching `show`, not only `tasqx_get_task`).
    pub fn with_time_format(mut self, time_format: TimeFormat) -> Self {
        self.time_format = time_format;
        self
    }

    pub fn paint(&self, role: &str, text: &str) -> String {
        self.theme.paint(role, text, &self.caps)
    }

    /// Leading marker for footer hints (`▸` / `>`).
    pub fn arrow(&self) -> &'static str {
        if self.caps.unicode {
            "▸"
        } else {
            ">"
        }
    }

    /// Inline separator (`·` / `-`), ASCII on dumb/legacy terminals.
    pub fn mid(&self) -> &'static str {
        if self.caps.unicode {
            "·"
        } else {
            "-"
        }
    }
}
