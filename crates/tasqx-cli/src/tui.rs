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

pub mod dashboard;
pub(crate) mod dashboard_screen;
pub(crate) mod fuzzy;
pub(crate) mod help;
pub(crate) mod list;
pub(crate) mod memo;
pub mod memory;
pub(crate) mod memory_screen;
pub mod notes;
pub(crate) mod notes_screen;
pub mod pick;
pub(crate) mod pick_screen;
pub mod settings;
pub mod setup;
pub(crate) mod task_row;

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use ratatui::style::{Color, Modifier};

use crate::theme::{Caps, ColorDepth};

/// Whether a full-screen alt-screen UI may run at this capability level.
///
/// `Caps::PLAIN` is exactly the set of situations where writing escape codes is
/// wrong: stdout piped or redirected, `TERM=dumb`, and a pre-VT Windows console
/// under `NO_COLOR`. On any of those an alt-screen UI would either dump
/// `\x1b[?1049h` into a file or paint a screen the terminal cannot clear.
///
/// Interactivity is asked of the STREAMS, not of the colour detector.
///
/// This was first written as `*caps != Caps::PLAIN`, reusing `Caps::detect` on
/// the reasoning that one detector beats two. That was wrong, and the bug it
/// caused was worse than escape codes in a pipe: `CLICOLOR_FORCE=1 tasqx config
/// edit | cat` HUNG FOREVER and had to be killed. `Caps` answers "may I emit
/// colour", and `CLICOLOR_FORCE` exists precisely to say "colour even when
/// piped" — the opposite of "a human is at the keyboard". Conflating them let
/// the event loop start against a stdin that never delivers a key.
///
/// Both streams are checked: stdout because the alternate screen is written
/// there, stdin because the loop blocks reading keys from it. Either one being
/// redirected means nobody is driving this.
pub fn is_interactive(caps: &Caps) -> bool {
    use std::io::IsTerminal;
    is_interactive_with(
        caps,
        std::io::stdout().is_terminal(),
        std::io::stdin().is_terminal(),
    )
}

/// The rule itself, with the stream facts injected.
///
/// Split out because the real `is_interactive` can only ever answer `false`
/// under a test harness — cargo pipes stdout — so the policy would otherwise be
/// untestable at exactly the point it just went wrong. Same move `config.rs`
/// makes by taking an explicit directory and `datetime.rs` by taking an
/// explicit `now`.
///
/// The `*caps != Caps::PLAIN` term survives the `CLICOLOR_FORCE` lesson because
/// it is not a second answer to "is a human there": `TERM=dumb` and a pre-VT
/// Windows console under `NO_COLOR` are both real ttys that cannot be painted
/// on, and only `Caps::detect` — which runs the Windows VT probe a bare
/// `is_terminal()` knows nothing about — can tell. It narrows the two stream
/// facts; it never stands in for them.
pub fn is_interactive_with(caps: &Caps, stdout_tty: bool, stdin_tty: bool) -> bool {
    stdout_tty && stdin_tty && *caps != Caps::PLAIN
}

/// The bytes that hand the terminal back: leave the alternate screen and show
/// the cursor again.
///
/// Written through an explicit writer rather than straight to stdout so the
/// restore path is assertable. It has to be — the failure it prevents (a shell
/// left with no echo and no cursor after a panic) cannot be discovered by
/// running the test suite, only by a user hitting it.
pub fn write_restore(w: &mut impl Write) -> io::Result<()> {
    // Written literally rather than through `execute!` so the test can name the
    // exact sequences. These are the standard xterm codes crossterm emits for
    // `LeaveAlternateScreen` and `cursor::Show`.
    w.write_all(b"\x1b[?1049l\x1b[?25h")?;
    w.flush()
}

/// Set when the terminal is in the alternate screen — raw mode or not, since
/// `serve::WatchScreen` arms this same flag for `watch`'s alt-screen-only
/// session (#206) — so the panic hook knows whether it has anything to undo.
/// Swapped to false by whoever restores first, so the guard and the hook
/// cannot both emit the sequence.
pub(crate) static IN_RAW_MODE: AtomicBool = AtomicBool::new(false);

/// Restore the terminal if — and only if — this is the first claim on it.
///
/// This is the body of the panic hook, extracted so it can be tested without
/// installing a process-global hook (`set_hook` is shared state that cargo's
/// parallel test threads would race on). Returns whether it did the work.
///
/// The double-restore it prevents is real: the hook fires, then unwinding runs
/// the guard's `Drop`, and a second `\x1b[?1049l` on a terminal that is no
/// longer in the alt screen scrolls the user's scrollback away.
pub fn restore_once(flag: &AtomicBool, w: &mut impl Write) -> bool {
    if flag.swap(false, Ordering::SeqCst) {
        let _ = write_restore(w);
        true
    } else {
        false
    }
}

/// Restores the terminal when it goes out of scope — including while a panic
/// unwinds, and including on the error paths where an early `return` would
/// otherwise skip a hand-written cleanup call.
///
/// The guard alone is NOT enough, which is why [`install_panic_hook`] exists
/// too: Rust runs the panic hook (which prints the message) *before* unwinding
/// starts, so a guard-only design prints the panic into the alt screen and then
/// wipes it off the user's display. The hook restores first so the message
/// lands on the normal screen; the guard covers every non-panic exit.
pub struct Restore<W: Write> {
    out: W,
    /// Whether a real console needs `disable_raw_mode` as well. False in tests,
    /// which drive the guard with an in-memory writer and no console at all.
    raw: bool,
}

impl<W: Write> Restore<W> {
    pub fn new(out: W, raw: bool) -> Self {
        Restore { out, raw }
    }
}

impl<W: Write> Drop for Restore<W> {
    fn drop(&mut self) {
        // Copied out because the closure and `self.out` both borrow `self`.
        let raw = self.raw;
        restore_terminal(&IN_RAW_MODE, &mut self.out, || {
            if raw {
                let _ = ratatui::crossterm::terminal::disable_raw_mode();
            }
        });
    }
}

/// The whole restore: the escape sequences AND the console mode, behind the one
/// latch, so the two callers cannot each do half of it.
///
/// They used to. `Drop` read `restore_once(..) && self.raw` and the hook threw
/// the answer away, so whichever ran second had already lost the latch and
/// `disable_raw_mode` never fired at all — the hook always runs first, because
/// Rust prints the panic message before it unwinds. The escape codes hid it:
/// the alt screen was left and the cursor came back, so the terminal *looked*
/// restored while still swallowing every keystroke (DESIGN.md D26).
///
/// `disable_raw` is injected rather than called directly because a test process
/// has no console to take out of raw mode — the same seam `is_interactive_with`
/// uses for the stream facts, and the only way to prove the hook side performs
/// this step instead of silently dropping it again.
fn restore_terminal(flag: &AtomicBool, w: &mut impl Write, disable_raw: impl FnOnce()) -> bool {
    if restore_once(flag, w) {
        disable_raw();
        true
    } else {
        // Lost the latch: somebody else already handed the terminal back, and
        // this process may no longer own a console to reconfigure.
        false
    }
}

/// Chain a terminal restore in front of the existing panic hook.
///
/// Untestable by construction — `set_hook` is process-global — so the logic it
/// installs lives in [`panic_restore`], which is tested directly. The closure
/// here is the plumbing only.
///
/// `pub(crate)`: `serve::WatchScreen::enter` installs the same hook rather
/// than growing a second, less-tested copy of it for `watch`'s alt screen.
pub(crate) fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        panic_restore(&mut io::stdout(), || {
            let _ = ratatui::crossterm::terminal::disable_raw_mode();
        });
        prev(info);
    }));
}

/// The body of the panic hook, extracted so it can be driven with an in-memory
/// writer and a console step the test can count.
///
/// Unconditionally asking to leave raw mode is safe: `IN_RAW_MODE` is armed at
/// exactly one place, after both `enable_raw_mode` and `EnterAlternateScreen`
/// have succeeded, so winning the latch means raw mode really is on. A panic
/// raised outside `with_terminal` loses the latch and touches nothing.
fn panic_restore(w: &mut impl Write, disable_raw: impl FnOnce()) -> bool {
    restore_terminal(&IN_RAW_MODE, w, disable_raw)
}

/// Best-effort install of a background thread that restores the terminal
/// before the process dies of SIGTERM, SIGHUP or SIGQUIT — the paths a daily
/// tmux user actually hits from *outside* the app: `timeout 30 tasqx
/// dashboard` in a hotkey wrapper, `pkill tasqx` after an agent run, a
/// systemd/supervisor stop, `kill %1` from the shell. Installed once per
/// process the first time `with_terminal` runs, not once per call: nothing
/// stops a process from calling it more than once, and a fresh listener
/// thread per call would leak.
///
/// This closes the gap D26's "On terminal safety" note left open on purpose:
/// the panic hook and the `Restore` guard cover a panic and the three
/// key-driven exits (`q`, `esc`, `ctrl-c` — raw mode disables `ISIG`, so a
/// terminal-generated Ctrl-C reaches the app as an ordinary `KeyEvent`, never
/// as a signal). Neither one runs for a signal delivered from outside the
/// process: with no handler installed, the default disposition for these
/// three is to terminate immediately, before any Rust code — `Drop` included
/// — gets a chance to run.
///
/// Unix only. SIGTERM/SIGHUP/SIGQUIT are POSIX signals with no Windows
/// equivalent; the nearest analogues there (console close/logoff/shutdown,
/// via `SetConsoleCtrlHandler`) are a different mechanism this module does
/// not wire up.
#[cfg(unix)]
fn install_signal_teardown() {
    use signal_hook::consts::{SIGHUP, SIGQUIT, SIGTERM};

    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        spawn_signal_listener(&[SIGTERM, SIGHUP, SIGQUIT], |sig| {
            restore_terminal(&IN_RAW_MODE, &mut io::stdout(), || {
                let _ = ratatui::crossterm::terminal::disable_raw_mode();
            });
            // Reset to the default disposition and re-raise, so the process
            // still dies of the exact signal it was sent — a shell or
            // supervisor reading the exit status (`$?`, `WIFSIGNALED`) sees
            // the same thing it would have without any handler installed.
            // `signal_hook`'s own `Signals::forever` docs use this identical
            // pattern to let SIGTSTP take effect after cleanup.
            let _ = signal_hook::low_level::emulate_default_handler(sig);
        });
    });
}

#[cfg(not(unix))]
fn install_signal_teardown() {}

/// Spawn a background thread that blocks for the first of `sigs` to arrive,
/// then runs `on_signal` with the signal number that fired.
///
/// Split out of [`install_signal_teardown`] so the real `signal_hook` wiring —
/// register, block, dispatch — can be driven by a test with a signal that is
/// safe to raise against the test binary itself (`SIGUSR1`), instead of one
/// whose whole point is to end the process. `emulate_default_handler` really
/// does that, which is why it lives in the caller and not here — the same
/// reason `set_hook` stays out of the tested `panic_restore`.
///
/// Returns whether registration succeeded, so a caller that could not get a
/// listener at least knows it is back to the pre-fix behaviour rather than
/// silently believing it is covered.
#[cfg(unix)]
fn spawn_signal_listener(sigs: &[i32], on_signal: impl FnOnce(i32) + Send + 'static) -> bool {
    let mut signals = match signal_hook::iterator::Signals::new(sigs) {
        Ok(s) => s,
        Err(_) => return false,
    };
    std::thread::spawn(move || {
        if let Some(sig) = signals.forever().next() {
            on_signal(sig);
        }
    });
    true
}

/// Map a tasqx role style onto a ratatui style at the terminal's real depth.
///
/// Quantization goes through `Rgb::to_xterm256` / `Rgb::to_ansi16`, the same
/// functions the SGR printer uses. A private nearest-color search here would let
/// the settings screen and `tasqx list` render "nord accent" as two different
/// colors on a 256-color terminal — and the live theme preview exists precisely
/// to show the user the colors they are about to commit to.
/// The index of the first list entry that fits on screen — the scroll window,
/// shared by every screen here that draws a marked list taller than its area.
///
/// A pure function of the cursor, the length of the list and the number of body
/// rows, which is what lets each screen's `App` stay terminal-free while still
/// scrolling. An `App` cannot hold a scroll offset without being told the
/// terminal's height, and the moment it is told that it stops being a state
/// machine a test can drive with nothing but key presses.
///
/// # The failure this closes
///
/// `pick` pushed every match into one `Paragraph` starting at index 0 while its
/// `step` clamped the cursor to the number of MATCHES, not to what fits. On a
/// 24-row terminal that is about 20 visible rows, and `@working` routinely holds
/// more: pressing Down past row 20 moved a cursor nobody could see, no row on
/// screen was marked at all, and `⏎` started a task that had never been drawn.
///
/// `settings` had the identical bug and did not get the identical fix, which is
/// why this function now lives here instead of in `pick`: one rule in one place
/// cannot be applied to one screen and forgotten on the other. There the units
/// are drawn LINES rather than list entries, because an open picker inserts a
/// line per candidate under one row — see `settings::render`.
///
/// # Why centred, and not "scroll only when the cursor would fall off"
///
/// The minimal rule (`start = cursor + 1 - height` once the cursor passes the
/// bottom) is also pure, and it pins the highlight to the last visible row for
/// the whole rest of the list: moving UP then scrolls the list under a cursor
/// that never moves, which reads as the screen ignoring the key. Centring keeps
/// the highlight in the middle of the window while scrolling in either
/// direction, with context above and below it, and degrades to "no scrolling at
/// all" whenever the list fits — which is the common case and the one the
/// existing render tests pin.
///
/// The invariant, asserted exhaustively by `the_cursor_is_always_inside_the_
/// viewport`: for `height >= 1` and a non-empty list, `start <= cursor` and
/// `cursor - start < height`. The marker is therefore on screen for every
/// (cursor, length, height) any of these screens can be in.
pub fn first_visible(cursor: usize, len: usize, height: usize) -> usize {
    // `min` against the tail: without it the last screenful would scroll past
    // the end of the list and draw blank rows below the final entry.
    len.saturating_sub(height)
        .min(cursor.saturating_sub(height / 2))
}

/// Draw `spans` as one row of `area` at (`x`, `y`), clipped to the area's
/// right edge; a position outside the area draws nothing.
pub(crate) fn line_at(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    y: u16,
    x: u16,
    spans: Vec<ratatui::text::Span<'static>>,
) {
    if y >= area.bottom() || x >= area.right() {
        return;
    }
    let rect = ratatui::layout::Rect {
        x,
        y,
        width: area.right() - x,
        height: 1,
    };
    frame.render_widget(
        ratatui::widgets::Paragraph::new(ratatui::text::Line::from(spans)),
        rect,
    );
}

/// The smallest window a full-screen view lays itself out in (owner ruling
/// 2026-12-20): below it every screen draws [`too_small`]'s two lines instead
/// of a layout too cramped to read. The supported size is 60x20; between the
/// two a screen draws, tighter.
pub(crate) const FLOOR: (u16, u16) = (40, 12);

/// Whether a `width` x `height` window is under `floor`, where a screen draws
/// only [`too_small`]'s message.
pub(crate) fn under_floor(width: u16, height: u16, floor: (u16, u16)) -> bool {
    width < floor.0 || height < floor.1
}

/// Whether the frame just drawn, of `area`, was the warning: what the loops
/// gate their keys on, taken from the drawn frame (`CompletedFrame::area`)
/// and never from a size read before the draw.
pub(crate) fn drew_warning(area: ratatui::layout::Rect) -> bool {
    under_floor(area.width, area.height, FLOOR)
}

/// The keys a screen under its floor answers: `q`, `esc` and `ctrl-c`, which
/// leave it, and nothing else. Its message names `q`; every other key would
/// act on rows the reader cannot see (a hidden `s` in `pick` started a task),
/// so the loops drop them until the window is big enough to show them.
pub(crate) fn leaves(key: &ratatui::crossterm::event::KeyEvent) -> bool {
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    key.kind == KeyEventKind::Press
        && (matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
}

/// When the frame is under `floor`, draw the clean "window too small" message
/// in `warn`, centred, each line cut to the width, and say so; the caller then
/// draws nothing else, and its loop answers only [`leaves`].
pub(crate) fn too_small(
    frame: &mut ratatui::Frame,
    floor: (u16, u16),
    warn: ratatui::style::Style,
    unicode: bool,
) -> bool {
    let area = frame.area();
    if !under_floor(area.width, area.height, floor) {
        return false;
    }
    draw_too_small(frame, floor, warn, unicode);
    true
}

/// [`too_small`]'s message, drawn unconditionally: for the dashboard, whose
/// own layout decides when it cannot draw. Three lines, the last the way
/// out, each cut to the width (to nothing at all in a one-cell window).
pub(crate) fn draw_too_small(
    frame: &mut ratatui::Frame,
    floor: (u16, u16),
    warn: ratatui::style::Style,
    unicode: bool,
) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let size = format!(
        "{}x{} · needs {}x{}",
        area.width, area.height, floor.0, floor.1
    );
    let lines = ["window too small", size.as_str(), "q to close"];
    let lines = &lines[..lines.len().min(area.height as usize)];
    let top = area.y + (area.height - lines.len() as u16) / 2;
    for (i, text) in lines.iter().enumerate() {
        let cut = crate::render::truncate(text, area.width as usize, unicode);
        let w = (crate::render::width(&cut) as u16).min(area.width);
        line_at(
            frame,
            area,
            top + i as u16,
            area.x + (area.width - w) / 2,
            vec![ratatui::text::Span::styled(cut, warn)],
        );
    }
}

/// The ground a full-screen view paints under its words, from the theme's
/// `surface.*` roles (D301), resolved once per frame for the terminal's
/// depth. Under a theme that paints no ground (`nord` and the other upstream
/// palettes) `canvas` and `selected` are empty styles, so every call below
/// draws nothing and the screen is what it was before slate.
/// `surface.context`, the band under a selected row's facts, has no screen
/// yet: the line it paints comes with the dashboard's wave-2 layout.
pub(crate) struct Surface {
    /// The whole frame: body text on the theme's ground.
    pub canvas: ratatui::style::Style,
    /// The selected row's band. Its foreground replaces every colour on the
    /// row, so a state word stays readable on the mint.
    pub selected: ratatui::style::Style,
    /// The key strip and a hint's words.
    pub keys: ratatui::style::Style,
    /// A key in the strip.
    pub key: ratatui::style::Style,
}

impl Surface {
    pub(crate) fn of(theme: &crate::theme::Theme, caps: &Caps) -> Self {
        let role = |r: &str| rt_style(theme.role(r), caps);
        // A key is read on the strip: unless a theme file gave it a ground
        // of its own, it takes the strip's as the strip is drawn, the
        // terminal's own included when the strip's pair folds into one, so
        // the strip stays one bar.
        let keys = role("surface.keys");
        let mut key = role("surface.key");
        if theme.role("surface.key").bg.is_none() {
            key.bg = keys.bg;
        }
        Surface {
            canvas: role("surface.canvas"),
            selected: role("surface.selected"),
            keys,
            key,
        }
    }

    /// Paint the whole frame with the canvas: the first thing a screen draws,
    /// so every word drawn after it with a foreground alone lands on it.
    pub(crate) fn paint_canvas(&self, frame: &mut ratatui::Frame) {
        let area = frame.area();
        ground(frame, area, self.canvas);
    }

    /// Paint `rect` with the canvas again, for a box drawn after a `Clear`
    /// reset its cells to the terminal's own ground.
    pub(crate) fn paint_canvas_at(&self, frame: &mut ratatui::Frame, rect: ratatui::layout::Rect) {
        ground(frame, rect, self.canvas);
    }

    /// Paint one row of the key strip before its hints are drawn over it:
    /// the strip's background across the whole width, so the hints, drawn in
    /// `key` and `keys`, sit on one bar.
    pub(crate) fn paint_strip(&self, frame: &mut ratatui::Frame, row: ratatui::layout::Rect) {
        ground(frame, row, self.keys);
    }

    /// Lay the selected band over a row already drawn: its background across
    /// `row`, and its foreground and bold over every word on it.
    pub(crate) fn paint_selected(&self, frame: &mut ratatui::Frame, row: ratatui::layout::Rect) {
        let row = row.intersection(frame.area());
        frame.buffer_mut().set_style(row, self.selected);
    }
}

/// Paint `rect` with `style` when it carries a background, and leave it alone
/// when it does not: a theme that paints no ground must not leave a
/// foreground or a dim on cells that hold nothing, or its captures change
/// for no visible reason.
fn ground(frame: &mut ratatui::Frame, rect: ratatui::layout::Rect, style: ratatui::style::Style) {
    if style.bg.is_none() {
        return;
    }
    let rect = rect.intersection(frame.area());
    frame.buffer_mut().set_style(rect, style);
}

/// `spans` as the selected band in a list that hands back lines rather than
/// drawing them (the dashboard's panels): each span takes the band's colours
/// and bold, and the line is padded to `width` cells so the band runs the
/// width of its panel. A band with no background (a theme that paints no
/// ground) changes nothing and pads nothing.
pub(crate) fn band(
    spans: Vec<ratatui::text::Span<'static>>,
    style: ratatui::style::Style,
    width: usize,
) -> Vec<ratatui::text::Span<'static>> {
    if style.bg.is_none() {
        return spans;
    }
    let used: usize = spans.iter().map(|s| crate::render::width(&s.content)).sum();
    let mut out: Vec<_> = spans
        .into_iter()
        .map(|s| {
            let st = s.style.patch(style);
            s.style(st)
        })
        .collect();
    if used < width {
        out.push(ratatui::text::Span::styled(" ".repeat(width - used), style));
    }
    out
}

pub fn rt_style(s: crate::theme::Style, caps: &Caps) -> ratatui::style::Style {
    let mut out = ratatui::style::Style::default();
    if !caps.ansi {
        return out;
    }
    // The same indices `Style::paint` sends: a role's words judged on the
    // ground they are read on (D301). NO_COLOR: emphasis survives, colour
    // does not.
    let (fg, bg) = match caps.depth {
        ColorDepth::Truecolor => {
            let rgb = |c: crate::theme::Rgb| Color::Rgb(c.r, c.g, c.b);
            (s.fg.map(rgb), s.bg.map(rgb))
        }
        ColorDepth::Ansi256 | ColorDepth::Ansi16 => (
            s.fg_index(caps.depth).map(Color::Indexed),
            s.bg.and_then(|c| c.index(caps.depth)).map(Color::Indexed),
        ),
        ColorDepth::None => (None, None),
    };
    // A pair the terminal's palette folds into one colour is drawn in the
    // terminal's own colours, bold, as `Style::paint` prints it (D301). The
    // reset is explicit, so a band laid over a painted row clears the
    // canvas's colours rather than keeping them under its bold.
    let collapsed = s.collapses(caps.depth);
    if collapsed {
        out = out.fg(Color::Reset).bg(Color::Reset);
    } else {
        if let Some(c) = fg {
            out = out.fg(c);
        }
        if let Some(c) = bg {
            out = out.bg(c);
        }
    }
    if s.bold_at(caps.depth) || collapsed {
        out = out.add_modifier(Modifier::BOLD);
    }
    // Dim is a colour substitute, so `NO_COLOR` drops it with the colour, as
    // `Style::paint` does (§8's degradation table, #234 item 7). It used to
    // survive here, so under `NO_COLOR` a `mono` screen dimmed what `list`
    // printed plain (D124).
    if s.dim && caps.depth != ColorDepth::None {
        out = out.add_modifier(Modifier::DIM);
    }
    if s.underline {
        out = out.add_modifier(Modifier::UNDERLINED);
    }
    out
}

/// A terminal a screen's loop draws on. Every loop is written against this
/// rather than the real `CrosstermBackend<Stdout>`, so the dashboard can run
/// `pick` and the notes browser on its own terminal (D58: one `with_terminal`
/// per session) and a test can run the same loops on a recording backend.
pub(crate) trait Term: ratatui::backend::Backend<Error = io::Error> {}
impl<B: ratatui::backend::Backend<Error = io::Error>> Term for B {}

/// Where a screen's events come from, and the clock they are measured on.
///
/// `Crossterm` is the terminal; a test hands in a script. The clock belongs
/// here too because the dashboard's auto-refresh is decided by time since the
/// last read (#33), and a script that says "a key every second" has to say
/// what a second is.
pub(crate) trait Input {
    /// The next event, waiting at most `timeout` (forever on `None`); `None`
    /// back when the wait ran out first.
    fn next(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> io::Result<Option<ratatui::crossterm::event::Event>>;

    /// The instant now, on this input's clock.
    fn now(&self) -> std::time::Instant;
}

/// The real terminal's events, on the real clock.
pub(crate) struct Crossterm;

impl Input for Crossterm {
    fn next(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> io::Result<Option<ratatui::crossterm::event::Event>> {
        use ratatui::crossterm::event;
        match timeout {
            Some(t) if !event::poll(t)? => Ok(None),
            _ => event::read().map(Some),
        }
    }

    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
}

/// Enter the alt screen, run `body` against a real terminal, and restore on
/// every exit path.
///
/// This is the untestable part of the module, and it is kept to exactly this: no
/// decisions, no state, no rendering. Everything it calls — the gate, the state
/// machine, the renderer, the restore sequence — is tested elsewhere.
pub fn with_terminal<T>(
    body: impl FnOnce(
        &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<BasicSgr<io::Stdout>>>,
    ) -> io::Result<T>,
) -> io::Result<T> {
    use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen};

    install_panic_hook();
    install_signal_teardown();
    enable_raw_mode()?;
    // Arming happens only once the alt screen is actually entered, so a failure
    // here cannot leave a guard that emits a leave-alt-screen for a screen we
    // never entered — that sequence on a normal screen eats scrollback.
    if let Err(e) = ratatui::crossterm::execute!(
        io::stdout(),
        EnterAlternateScreen,
        ratatui::crossterm::cursor::Hide
    ) {
        let _ = disable_raw_mode();
        return Err(e);
    }
    IN_RAW_MODE.store(true, Ordering::SeqCst);
    // From here every exit — `?`, an early return inside `body`, or a panic
    // unwinding through this frame — runs the guard's Drop.
    let guard = Restore::new(io::stdout(), true);
    // The rewrite is for a 16-colour terminal only: at every other depth the
    // bytes go straight through. `Caps::detect` is what every screen's
    // context was built from.
    let out_stream = if crate::theme::Caps::detect().depth == ColorDepth::Ansi16 {
        BasicSgr::new(io::stdout())
    } else {
        BasicSgr::off(io::stdout())
    };
    let backend = ratatui::backend::CrosstermBackend::new(out_stream);
    let out = ratatui::Terminal::new(backend).and_then(|mut t| body(&mut t));
    drop(guard);
    out
}

/// The terminal's writer, sending the 16 basic colours as the basic SGR codes.
///
/// crossterm writes every indexed colour as `38;5;n` or `48;5;n`, the 16
/// basic ones included. A terminal that speaks only the basic codes (30–37,
/// 90–97, 40–47, 100–107) drops those, and on a 16-colour terminal that is
/// every colour a screen draws, the ground slate paints among them (D301).
/// Indices 0 to 15 mean the same colours in both forms, so the rewrite is
/// safe at every depth; nothing else is touched. A sequence split across two
/// writes is held until its final byte arrives. Plain text, which crossterm
/// writes one cell at a time, goes straight through without a copy, and a
/// writer that is `off` (any other depth) passes every byte as it is.
pub(crate) struct BasicSgr<W: io::Write> {
    inner: W,
    on: bool,
    /// An escape sequence begun and not yet ended.
    pending: Vec<u8>,
}

impl<W: io::Write> BasicSgr<W> {
    pub(crate) fn new(inner: W) -> Self {
        BasicSgr {
            inner,
            on: true,
            pending: Vec::new(),
        }
    }

    /// A writer for a terminal with more than 16 colours: no rewrite.
    pub(crate) fn off(inner: W) -> Self {
        BasicSgr {
            on: false,
            ..BasicSgr::new(inner)
        }
    }

    #[cfg(test)]
    pub(crate) fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: io::Write> io::Write for BasicSgr<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.on || (self.pending.is_empty() && !buf.contains(&0x1b)) {
            self.inner.write_all(buf)?;
            return Ok(buf.len());
        }
        // `plain` is where the run of bytes passed on as they are begins.
        let mut plain = 0;
        for (i, &b) in buf.iter().enumerate() {
            if self.pending.is_empty() {
                if b == 0x1b {
                    self.inner.write_all(&buf[plain..i])?;
                    self.pending.push(b);
                }
                continue;
            }
            self.pending.push(b);
            let csi = self.pending[1] == b'[';
            if !csi || (self.pending.len() > 2 && !(b.is_ascii_digit() || b == b';')) {
                // Not a CSI, or one with more than SGR's digits: its end, or
                // something this does not read, either way passed on whole.
                if csi && b == b'm' && indexed(&self.pending) {
                    self.inner.write_all(&basic_sgr(&self.pending))?;
                } else {
                    self.inner.write_all(&self.pending)?;
                }
                self.pending.clear();
                plain = i + 1;
            }
        }
        if self.pending.is_empty() {
            self.inner.write_all(&buf[plain..])?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Whether an SGR sequence names an indexed colour, the only kind
/// [`basic_sgr`] rewrites.
fn indexed(seq: &[u8]) -> bool {
    seq.windows(5).any(|w| w == b"38;5;" || w == b"48;5;")
}

/// `ESC [ … m` with each `38;5;n` and `48;5;n` below 16 as its basic code.
fn basic_sgr(seq: &[u8]) -> Vec<u8> {
    let params = String::from_utf8_lossy(&seq[2..seq.len() - 1]).into_owned();
    let parts: Vec<&str> = params.split(';').collect();
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut i = 0;
    while i < parts.len() {
        let colour = matches!(parts[i], "38" | "48");
        match (colour, parts.get(i + 1).copied()) {
            (true, Some("5")) => {
                let n = parts.get(i + 2).and_then(|n| n.parse::<u8>().ok());
                match n {
                    Some(n) if n < 16 => {
                        let base = if parts[i] == "38" { 30 } else { 40 };
                        out.push(if n < 8 { base + n } else { base + 60 + n - 8 }.to_string());
                    }
                    _ => out.extend(
                        parts[i..(i + 3).min(parts.len())]
                            .iter()
                            .map(|p| p.to_string()),
                    ),
                }
                i += 3;
            }
            // A truecolor colour is five parameters; its channels are numbers
            // this must not read as codes of their own.
            (true, Some("2")) => {
                out.extend(
                    parts[i..(i + 5).min(parts.len())]
                        .iter()
                        .map(|p| p.to_string()),
                );
                i += 5;
            }
            _ => {
                out.push(parts[i].to_string());
                i += 1;
            }
        }
    }
    let mut v = b"\x1b[".to_vec();
    v.extend(out.join(";").into_bytes());
    v.push(b'm');
    v
}

// ============================================================================
// The printed renderers, drawn inside a screen (D124)
// ============================================================================

/// A line the terminal renderers painted (`render::row_line_at`,
/// `render::task_detail`, `render::table_summary`), as the ratatui spans that
/// draw the same cells in the same styles.
///
/// This is how `pick` shows `list`'s rows and `show`'s card without a second
/// renderer for either: the text, the widths, the glyphs and the roles all come
/// from the function the printed command calls, so the screen and the table
/// cannot drift. `watch` made the same choice for the same reason (D102).
///
/// It reads exactly the vocabulary [`crate::theme::Style::paint`] writes, and
/// nothing else: `ESC[…m` with `0`, `1`, `2`, `4`, `38;2;r;g;b`, `38;5;n` and
/// `30–37`/`90–97`. Any other escape is dropped whole — a CSI to its final
/// byte, an OSC to its terminator, a charset switch with its designator — and
/// so is any other control character. The text reaching this has already been
/// through `render::san`; a sequence that is not one of the painter's own is
/// not one this should honour, nor draw as stray letters. `every_role_crosses_into_the_screen_as_the_style_it_was_painted`
/// holds the two ends together over every role of every built-in theme at every
/// depth.
pub(crate) fn painted_line(s: &str) -> ratatui::text::Line<'static> {
    use ratatui::style::Style as RtStyle;
    use ratatui::text::{Line, Span};

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut style = RtStyle::default();
    let mut text = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            if !c.is_control() {
                text.push(c);
            }
            continue;
        }
        match chars.next() {
            // CSI: parameter and intermediate bytes, then one final byte in
            // `@`..`~`. Only a final `m` with plain digits is the painter's.
            Some('[') => {}
            // OSC (a window title, a hyperlink): everything up to BEL or ST.
            Some(']') => {
                while let Some(o) = chars.next() {
                    if o == '\x07' || (o == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
                continue;
            }
            // Any other escape: its one following byte, and a charset
            // designation's one more (`ESC ( B`).
            Some('(' | ')' | '*' | '+') => {
                chars.next();
                continue;
            }
            _ => continue,
        }
        let mut params = String::new();
        let mut end = None;
        for p in chars.by_ref() {
            if ('@'..='~').contains(&p) {
                end = Some(p);
                break;
            }
            params.push(p);
        }
        if end != Some('m') || !params.chars().all(|p| p.is_ascii_digit() || p == ';') {
            continue;
        }
        if !text.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut text), style));
        }
        let codes: Vec<u16> = params.split(';').map(|p| p.parse().unwrap_or(0)).collect();
        let mut i = 0;
        while i < codes.len() {
            match codes[i] {
                0 => style = RtStyle::default(),
                1 => style = style.add_modifier(Modifier::BOLD),
                2 => style = style.add_modifier(Modifier::DIM),
                4 => style = style.add_modifier(Modifier::UNDERLINED),
                n @ 30..=37 => style = style.fg(Color::Indexed((n - 30) as u8)),
                n @ 90..=97 => style = style.fg(Color::Indexed((n - 90 + 8) as u8)),
                38 if codes.get(i + 1) == Some(&2) && i + 4 < codes.len() => {
                    let c = |k: usize| codes[k] as u8;
                    style = style.fg(Color::Rgb(c(i + 2), c(i + 3), c(i + 4)));
                    i += 4;
                }
                38 if codes.get(i + 1) == Some(&5) => {
                    style = style.fg(Color::Indexed(codes.get(i + 2).copied().unwrap_or(0) as u8));
                    i += 2;
                }
                39 => style = style.fg(Color::Reset),
                49 => style = style.bg(Color::Reset),
                n @ 40..=47 => style = style.bg(Color::Indexed((n - 40) as u8)),
                n @ 100..=107 => style = style.bg(Color::Indexed((n - 100 + 8) as u8)),
                48 if codes.get(i + 1) == Some(&2) && i + 4 < codes.len() => {
                    let c = |k: usize| codes[k] as u8;
                    style = style.bg(Color::Rgb(c(i + 2), c(i + 3), c(i + 4)));
                    i += 4;
                }
                48 if codes.get(i + 1) == Some(&5) => {
                    style = style.bg(Color::Indexed(codes.get(i + 2).copied().unwrap_or(0) as u8));
                    i += 2;
                }
                _ => {}
            }
            i += 1;
        }
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, style));
    }
    Line::from(spans)
}

/// `spans` cut to `width` cells, the cut marked with an ellipsis in the style of
/// the span it falls in, so a line wider than the frame is never stopped
/// mid-word by the frame's own clip (rule 2). A line that fits is untouched.
pub(crate) fn fit_spans(
    spans: Vec<ratatui::text::Span<'static>>,
    width: usize,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::text::Span;
    use unicode_truncate::UnicodeTruncateStr;
    // Measured and cut over the WHOLE line, never span by span: a cluster
    // may straddle two spans (a ZWJ family split at a joiner, a heart whose
    // VS16 opens the next span), and only the joined text has its real width
    // and its real grapheme boundaries. Everything is in cells (#36).
    let line: String = spans.iter().map(|s| s.content.as_ref()).collect();
    if crate::render::width(&line) <= width {
        return spans;
    }
    // The mark is reserved across the whole line and clipped to the cells
    // there are: an ASCII `...` in a four-cell row leaves one, in a one-cell
    // window none.
    let dots = if unicode { "…" } else { "..." };
    let (mark, mark_w) = dots.unicode_truncate(width);
    let (kept, _) = line.unicode_truncate(width - mark_w);
    // The span the first dropped grapheme starts in carries the mark, in its
    // style; padding before the edge is trimmed so the mark follows the text.
    let edge = kept.len();
    let cut = kept.trim_end().len();
    let mut out = Vec::new();
    let mut start = 0;
    for s in spans {
        let end = start + s.content.len();
        let text = &s.content[..cut.clamp(start, end) - start];
        if (start..end).contains(&edge) {
            out.push(Span::styled(format!("{text}{mark}"), s.style));
            break;
        }
        if !text.is_empty() {
            out.push(Span::styled(text.to_string(), s.style));
        }
        start = end;
    }
    out
}

/// A search on a screen's header line: `filter   / query▏   N of M match`,
/// the same on every screen that has one (`pick`, the memory browser).
pub(crate) struct SearchLine<'a> {
    /// The question the list answers (`pick`'s filter); empty when the
    /// screen has none.
    pub filter: &'a str,
    pub query: &'a str,
    /// Whether the query is being typed, which is what draws the caret.
    pub searching: bool,
    pub kept: usize,
    pub total: usize,
}

/// The spans of a [`SearchLine`] in `room` cells, fitted the way `list`'s
/// summary is: the count is a number and never gives way (rule 2), the
/// filter drops first when the line is too long, and then the query loses
/// its HEAD, keeping the end the reader is typing at. One function for both
/// screens (D124): they had two, and the memory browser's still cut the count.
pub(crate) fn search_spans(
    line: &SearchLine,
    room: usize,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use crate::render::width;
    use ratatui::text::Span;
    let count = format!("{} of {} match", line.kept, line.total);
    let caret = match (line.searching, unicode) {
        (false, _) => "",
        (true, true) => "▏",
        (true, false) => "_",
    };
    let room = room.saturating_sub(3 + width(&count));
    let query_w = 2 + width(line.query) + width(caret);
    let mut spans = Vec::new();
    if !line.filter.is_empty() && width(line.filter) + 3 + query_w <= room {
        spans.push(Span::styled(line.filter.to_string(), muted));
        spans.push(Span::raw("   "));
    }
    spans.push(Span::styled(
        "/ ",
        if line.searching { accent } else { muted },
    ));
    let query_room = room.saturating_sub(2 + width(caret));
    spans.push(Span::raw(crate::render::tail_fit(
        line.query, query_room, unicode,
    )));
    if line.searching {
        spans.push(Span::styled(caret, accent));
    }
    spans.push(Span::raw("   "));
    spans.push(Span::styled(count, muted));
    spans
}

/// A screen's bottom row: a cell of margin, the hints `keys` can fit, and —
/// when `position` (first line shown, lines shown, lines in all) says there is
/// more than one screenful — where the reader is, right-aligned. The position
/// is a number, so it is measured FIRST and the hints give way to it; the two
/// screens that scroll a body (`pick`'s card, the memory browser's doc) share
/// this rather than each appending it after the hints had taken the row.
pub(crate) fn key_bar(
    keys: &[Key],
    width: u16,
    position: Option<(usize, usize, usize)>,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::text::Span;
    let pos = match position {
        Some((scroll, rows, total)) if total > rows => {
            let dash = if unicode { "–" } else { "-" };
            let to = (scroll + rows).min(total);
            format!("{}{dash}{to} of {total} ", scroll + 1)
        }
        _ => String::new(),
    };
    let pos_w = crate::render::width(&pos);
    let room = (width as usize).saturating_sub(1 + pos_w);
    let mut spans = vec![Span::raw(" ")];
    spans.extend(footer_spans(keys, room as u16, accent, muted, unicode));
    if !pos.is_empty() {
        let used: usize = spans.iter().map(|s| crate::render::width(&s.content)).sum();
        let gap = (width as usize).saturating_sub(used + pos_w);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(pos, muted));
    }
    spans
}

// ============================================================================
// The key bar: one table drives the footer and the help (D62)
// ============================================================================

/// One binding, in the ONE table a screen's help and its footer both read.
///
/// They used to be two. The overlay iterated `KEYS`; the footer built from a
/// `hints` literal of its own, under a doc comment asserting the two "cannot
/// drift". They had: `w`, `R`, `g`/`G` and `S-tab` were advertised nowhere but
/// behind `?`, so the burndown window was a control the screen never mentioned
/// and a reader who did not open the help had no way to learn it was there
/// (D62). A second list of strings is a second path to the data, and this is
/// that rule from `CLAUDE.md` applied to the key vocabulary.
pub struct Key {
    /// The binding as a reader types it, e.g. `"j / k"`. Parsed by the tests
    /// that bind this table to `on_key`, so the shape is load-bearing: tokens
    /// split on `/`, and anything that is not a single character or one of the
    /// named non-`Char` keys makes them fail loudly rather than skip it.
    pub keys: &'static str,
    /// The overlay's line — a sentence, because the overlay has the room.
    pub help: &'static str,
    /// How the footer spells this binding, or `None` for one it deliberately
    /// withholds.
    ///
    /// `ctrl-c` is the only `None`, because `q` already answers "how do I
    /// leave" — an omission this table states rather than one the footer
    /// arrives at by drifting.
    pub footer: Option<Hint>,
}

/// A binding as the footer draws it: shorter than the overlay's spelling, and
/// ranked, because a 56-column footer cannot hold eleven of them.
pub struct Hint {
    /// The keys the footer prints, which is not always the overlay's spelling.
    /// `tab / S-tab` prints as `tab` and `q / esc` as `q` — the second half of
    /// each is a variant of the first. `j / k` prints as `j/k` and `g / G` as
    /// `g/G`, because there the second half is the other direction and a
    /// footer naming one of a pair is a footer that has hidden the other.
    pub keys: &'static str,
    /// The word beside the keys. One word: the footer is a reminder, and the
    /// sentence lives in `Key::help`.
    pub word: &'static str,
    /// Which hints survive a narrow footer — low numbers first. `?`, `q` and
    /// `p` are ranked ahead of everything because they are the three a reader
    /// cannot do without, which is the judgement the deleted `Rung::Xs` arm
    /// used to carry as a literal.
    pub rank: u8,
}

/// The footer's spans: as many of `keys` as the width affords, lowest rank
/// first, drawn in table order.
///
/// The width decides, not the rung. A rung match here would be the second list
/// again in a different costume — and it made the wide footer a fixed eight
/// even on a 200-column terminal with room for every one of them. What the rank
/// buys is that the *narrow* end keeps `?`, `q` and `p`: the three a reader
/// cannot do without, chosen by the table rather than by a literal beside it.
///
/// A hint is taken whole or not at all. A footer cut mid-word reads as a broken
/// screen, which is why this measures before it pushes rather than truncating
/// afterwards — the idiom `build_bar` established for the status line.
pub(crate) fn footer_spans(
    keys: &[Key],
    width: u16,
    accent: ratatui::style::Style,
    muted: ratatui::style::Style,
    unicode: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::text::Span;

    // A hint's keys may be arrows; a terminal without Unicode gets words, as
    // every other glyph on these screens degrades.
    let spell = |k: &str| -> String {
        if unicode {
            k.to_string()
        } else {
            k.replace("↑↓", "up/dn")
                .replace('↑', "up")
                .replace('↓', "dn")
        }
    };

    let mut ranked: Vec<(usize, &Hint)> = keys
        .iter()
        .enumerate()
        .filter_map(|(i, k)| k.footer.as_ref().map(|h| (i, h)))
        .collect();
    ranked.sort_by_key(|(_, h)| h.rank);

    let mut budget = width as usize;
    let mut taken: Vec<(usize, &Hint)> = Vec::new();
    for (i, h) in ranked {
        // The keys, a space, the word, and the three cells of gutter that
        // separate this hint from the next one.
        let need = crate::render::width(&spell(h.keys)) + 1 + crate::render::width(h.word) + 3;
        if need > budget {
            continue;
        }
        budget -= need;
        taken.push((i, h));
    }
    taken.sort_by_key(|(i, _)| *i);

    let mut spans = Vec::new();
    for (_, h) in taken {
        spans.push(Span::styled(spell(h.keys), accent));
        spans.push(Span::styled(format!(" {}   ", h.word), muted));
    }
    spans
}

/// What the screen loops run on in a test: a backend that records every byte
/// a session writes (so a test can say no screen left the alternate screen),
/// and a script of events on a clock of its own.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
    use ratatui::buffer::Cell;
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::{Position, Size};

    /// The slate ground a screen drawn in truecolor must show (D301): every
    /// cell on the canvas, the band or the strip and none on the terminal's
    /// own; the selected band, dark-on-mint and bold, across `band` cells of
    /// row `selected`; and the key strip's ground across the whole of row
    /// `strip`. Returns the screen's text, for a failure message.
    pub(crate) fn assert_slate_ground(
        buf: &ratatui::buffer::Buffer,
        selected: u16,
        band: std::ops::Range<u16>,
        strip: u16,
    ) {
        use ratatui::style::{Color, Modifier};
        let canvas = Color::Rgb(0x10, 0x1b, 0x22);
        let mint = Color::Rgb(0x9c, 0xe7, 0xd4);
        let keys = Color::Rgb(0x1d, 0x2c, 0x37);
        // The selected task's context line (`surface.context`, D312).
        let context = Color::Rgb(0x1a, 0x35, 0x3d);
        let area = buf.area();
        let text: String = (0..area.height)
            .map(|y| {
                let row: String = (0..area.width).map(|x| buf[(x, y)].symbol()).collect();
                row + "\n"
            })
            .collect();
        for y in 0..area.height {
            for x in 0..area.width {
                let bg = buf[(x, y)].bg;
                assert!(
                    [canvas, mint, keys, context].contains(&bg),
                    "({x},{y}) is on {bg:?}, not the slate ground:\n{text}"
                );
            }
        }
        for x in band {
            let c = &buf[(x, selected)];
            assert_eq!(c.bg, mint, "({x},{selected}) is not on the band:\n{text}");
            assert_eq!(c.fg, Color::Rgb(0x0c, 0x24, 0x24), "({x},{selected})");
            assert!(c.modifier.contains(Modifier::BOLD), "({x},{selected})");
        }
        for x in 0..area.width {
            assert_eq!(
                buf[(x, strip)].bg,
                keys,
                "({x},{strip}) is off the strip:\n{text}"
            );
        }
    }

    /// `CrosstermBackend` over a byte buffer, at a fixed size: the bytes are
    /// the ones a real terminal would have been sent.
    pub(crate) struct Recording {
        inner: CrosstermBackend<super::BasicSgr<Tape>>,
        tape: Tape,
        size: Size,
        /// Size queries answered so far, and the size reported from query
        /// `n` on: a window resized between two reads of its size.
        queries: std::cell::Cell<usize>,
        later: Option<(usize, Size)>,
    }

    /// The bytes written, shared with the backend that writes them.
    #[derive(Clone, Default)]
    struct Tape(Rc<RefCell<Vec<u8>>>);

    impl io::Write for Tape {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Recording {
        pub(crate) fn new(width: u16, height: u16) -> Self {
            let tape = Tape::default();
            Recording {
                inner: CrosstermBackend::new(super::BasicSgr::new(tape.clone())),
                tape,
                size: Size::new(width, height),
                queries: std::cell::Cell::new(0),
                later: None,
            }
        }

        /// From the `n`th size query on (1-based, counting the one
        /// `Terminal::new` makes), report `width` x `height` instead.
        pub(crate) fn resized_at_query(mut self, n: usize, width: u16, height: u16) -> Self {
            self.later = Some((n, Size::new(width, height)));
            self
        }

        fn current(&self) -> Size {
            match self.later {
                Some((n, later)) if self.queries.get() >= n => later,
                _ => self.size,
            }
        }

        pub(crate) fn bytes(&self) -> Vec<u8> {
            self.tape.0.borrow().clone()
        }
    }

    impl Backend for Recording {
        type Error = io::Error;
        fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a Cell)>,
        {
            self.inner.draw(content)
        }
        fn hide_cursor(&mut self) -> io::Result<()> {
            self.inner.hide_cursor()
        }
        fn show_cursor(&mut self) -> io::Result<()> {
            self.inner.show_cursor()
        }
        fn get_cursor_position(&mut self) -> io::Result<Position> {
            Ok(Position::ORIGIN)
        }
        fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
            self.inner.set_cursor_position(position)
        }
        fn clear(&mut self) -> io::Result<()> {
            self.inner.clear()
        }
        fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
            self.inner.clear_region(clear_type)
        }
        fn size(&self) -> io::Result<Size> {
            self.queries.set(self.queries.get() + 1);
            Ok(self.current())
        }
        fn window_size(&mut self) -> io::Result<WindowSize> {
            Ok(WindowSize {
                columns_rows: self.current(),
                pixels: Size::new(0, 0),
            })
        }
        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    /// Events after a delay each, on a clock that only the script moves. A
    /// wait shorter than the next delay runs out (`None`) and moves the clock
    /// by the wait; the end of the script is an error, so a loop that never
    /// leaves fails the test instead of hanging it.
    pub(crate) struct Script {
        events: VecDeque<(Duration, Event)>,
        start: Instant,
        at: Duration,
    }

    impl Script {
        pub(crate) fn new() -> Self {
            Script {
                events: VecDeque::new(),
                start: Instant::now(),
                at: Duration::ZERO,
            }
        }

        /// `key` pressed `after` the previous event.
        pub(crate) fn key(mut self, after: Duration, key: KeyCode) -> Self {
            self.events
                .push_back((after, Event::Key(KeyEvent::new(key, KeyModifiers::NONE))));
            self
        }

        /// `c` typed with no delay.
        pub(crate) fn ch(self, c: char) -> Self {
            self.key(Duration::ZERO, KeyCode::Char(c))
        }

        /// Events the loop never read.
        pub(crate) fn remaining(&self) -> usize {
            self.events.len()
        }
    }

    impl super::Input for Script {
        fn next(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
            let Some((delay, _)) = self.events.front_mut() else {
                return Err(io::Error::other("the script ran out of events"));
            };
            match timeout {
                Some(t) if t < *delay => {
                    *delay -= t;
                    self.at += t;
                    Ok(None)
                }
                _ => {
                    let (delay, event) = self.events.pop_front().expect("checked above");
                    self.at += delay;
                    Ok(Some(event))
                }
            }
        }

        fn now(&self) -> Instant {
            self.start + self.at
        }
    }

    /// The presses a key table names: each ` / `-separated token of
    /// [`super::Key::keys`] as the event a reader types. A token this cannot
    /// read fails the test loudly rather than being skipped, so a table can
    /// never advertise a key no test presses.
    pub(crate) fn presses(table: &[super::Key]) -> Vec<(String, KeyEvent)> {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let mut out = Vec::new();
        for k in table {
            for tok in k.keys.split(" / ").map(str::trim) {
                let ev = match tok {
                    "1-6" => {
                        out.extend(('1'..='6').map(|c| (c.to_string(), plain(KeyCode::Char(c)))));
                        continue;
                    }
                    "enter" => plain(KeyCode::Enter),
                    "esc" => plain(KeyCode::Esc),
                    "tab" => plain(KeyCode::Tab),
                    "S-tab" => plain(KeyCode::BackTab),
                    "space" => plain(KeyCode::Char(' ')),
                    "up" => plain(KeyCode::Up),
                    "down" => plain(KeyCode::Down),
                    "pgdn" => plain(KeyCode::PageDown),
                    "pgup" => plain(KeyCode::PageUp),
                    "left" => plain(KeyCode::Left),
                    "right" => plain(KeyCode::Right),
                    "home" => plain(KeyCode::Home),
                    "end" => plain(KeyCode::End),
                    "del" => plain(KeyCode::Delete),
                    "backspace" => plain(KeyCode::Backspace),
                    t if t.starts_with("ctrl-") && t.chars().count() == 6 => {
                        ctrl(t.chars().last().unwrap())
                    }
                    t if t.chars().count() == 1 => plain(KeyCode::Char(t.chars().next().unwrap())),
                    t => panic!("the key table names {t:?}, which this test cannot press"),
                };
                out.push((tok.to_string(), ev));
            }
        }
        out
    }

    /// What a state answers besides the keys its table names.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Input {
        /// Nothing: every other key must do nothing.
        Keys,
        /// Typed text: a printable key may type, but a special key or a
        /// ctrl-letter the table leaves out must still do nothing.
        Text,
        /// Every key: a question that any key answers.
        Any,
    }

    /// A key table and its screen's handler agree (D62, D302): every key the
    /// table names does something, and every key it leaves out does nothing:
    /// every printable key (unless the state types text), every ctrl-letter,
    /// and enter, esc, tab, S-tab, backspace, delete, the arrows, home, end and
    /// the page keys. A state that any key answers (`Input::Any`) is checked
    /// one way only. `moved` presses one key on a freshly prepared screen and
    /// says whether anything a reader could notice changed: an action, the
    /// state, the status line, the help.
    pub(crate) fn assert_table_agrees(
        state: &str,
        table: &[super::Key],
        input: Input,
        moved: &dyn Fn(KeyEvent) -> bool,
    ) {
        let named = presses(table);
        assert!(!named.is_empty(), "{state}: the table names no key");
        for (tok, ev) in &named {
            assert!(
                moved(*ev),
                "{state}: the table names `{tok}`, which does nothing"
            );
        }
        if input == Input::Any {
            return;
        }
        let named: Vec<KeyEvent> = named.into_iter().map(|(_, ev)| ev).collect();
        let plain = (' '..='~').map(KeyCode::Char).chain([
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
        ]);
        // Typed text is the one thing a search or a form may answer unnamed.
        let typed = |code: &KeyCode| input == Input::Text && matches!(code, KeyCode::Char(_));
        let others = plain
            .filter(|code| !typed(code))
            .map(|code| KeyEvent::new(code, KeyModifiers::NONE))
            .chain(('a'..='z').map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
        // A handler that ignores ctrl on a letter gives ctrl-x the meaning of
        // x. When the table names x, that meaning is already in the help.
        // Not ctrl-c: that leaves every screen, whatever `c` does there.
        let plain_named = |ev: &KeyEvent| {
            ev.modifiers.contains(KeyModifiers::CONTROL)
                && ev.code != KeyCode::Char('c')
                && named.contains(&KeyEvent::new(ev.code, KeyModifiers::NONE))
        };
        let unnamed: Vec<String> = others
            .filter(|ev| !named.contains(ev) && !plain_named(ev) && moved(*ev))
            .map(|ev| {
                let ctrl = if ev.modifiers.contains(KeyModifiers::CONTROL) {
                    "ctrl-"
                } else {
                    ""
                };
                format!("{ctrl}{:?}", ev.code)
            })
            .collect();
        assert!(
            unnamed.is_empty(),
            "{state}: these keys do something, but the table never names them: {unnamed:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ColorDepth, Rgb, Style};

    /// The viewport invariant, exhaustively: whatever the cursor, the length of
    /// the list and the number of body rows, the highlighted entry is inside the
    /// window that gets drawn.
    ///
    /// Asserted over every combination rather than at a few sizes, because the
    /// bug it replaces was invisible at every size the screens' other render
    /// tests use — each fixture fits its own body — and appeared only when the
    /// list outgrew the area. The two halves are what "on screen" means:
    /// `start <= cursor` (the marker is not above the window) and
    /// `cursor - start < height` (not below it).
    ///
    /// It lives here rather than beside one screen because the function does:
    /// `pick` and `settings` had the same bug, and only one of them got the fix.
    #[test]
    fn the_cursor_is_always_inside_the_viewport() {
        for len in 1..40usize {
            for height in 1..24usize {
                for cursor in 0..len {
                    let start = first_visible(cursor, len, height);
                    assert!(
                        start <= cursor,
                        "len {len} height {height} cursor {cursor}: window starts at {start}, \
                         below the cursor — the marker is off the top"
                    );
                    assert!(
                        cursor - start < height,
                        "len {len} height {height} cursor {cursor}: window starts at {start}, \
                         so the cursor is {} rows past the bottom",
                        cursor - start - height + 1
                    );
                    // And the window may not run off the end of the list, which
                    // would draw blank rows under the last entry.
                    assert!(
                        start + height <= len || start == 0,
                        "len {len} height {height} cursor {cursor}: window {start}..{} overruns",
                        start + height
                    );
                }
            }
        }
    }

    /// `painted_line` is the seam between the printed renderers and the
    /// screen that shows them (D124). It must read back every style the
    /// painter writes, as the style `rt_style` would have drawn directly, or
    /// `pick` would draw `list`'s rows in colours `list` never prints.
    ///
    /// The one deliberate difference is `dim` under `NO_COLOR`: the painter
    /// drops it there (#234 item 7, §8's degradation table), and the seam
    /// follows the painter, because the printed output is the reference.
    #[test]
    fn every_role_crosses_into_the_screen_as_the_style_it_was_painted() {
        use ratatui::text::Span;
        let depths = [
            ColorDepth::Truecolor,
            ColorDepth::Ansi256,
            ColorDepth::Ansi16,
            ColorDepth::None,
        ];
        for name in crate::theme::BUILTINS {
            let th = crate::theme::load(name, None);
            let mut styles: Vec<(String, Style)> = th
                .role_names()
                .into_iter()
                .map(|r| (r.clone(), th.role(&r)))
                .collect();
            for t in [0.0, 0.5, 1.0] {
                styles.push((format!("ramp {t}"), th.ramp_style(t)));
                styles.push((format!("ramp {t} bold"), th.ramp_style(t).bold()));
            }
            for depth in depths {
                let c = caps(depth, true);
                for (role, style) in &styles {
                    let mut painted = *style;
                    if depth == ColorDepth::None {
                        painted.dim = false;
                    }
                    let want = rt_style(painted, &c);
                    let got = painted_line(&style.paint("cell", &c));
                    assert_eq!(
                        got.spans,
                        vec![Span::styled("cell", want)],
                        "{name} {role} at {depth:?}"
                    );
                }
            }
        }
    }

    /// Text is kept and styles end where the painter resets them; a byte that
    /// is not the painter's own is never drawn.
    #[test]
    fn a_painted_line_keeps_its_text_and_drops_foreign_escapes() {
        let c = caps(ColorDepth::Truecolor, true);
        let accent = Style::fg(Rgb::new(1, 2, 3)).bold();
        let line = painted_line(&format!("a {} b\x1b[2Jc\x07", accent.paint("x", &c)));
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "a x bc");
        assert_eq!(line.spans[1].style.fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(line.spans[2].style, ratatui::style::Style::default());
    }

    /// Any escape that is not the painter's own SGR is dropped whole, not
    /// just its ESC byte: an OSC title, a private CSI, a charset switch.
    #[test]
    fn a_foreign_escape_is_dropped_whole() {
        let line = painted_line("a\x1b]0;evil\x07b\x1b[?25hc\x1b(Bd\x1b]2;t\x1b\\e");
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "abcde");
    }

    /// `NO_COLOR` keeps bold and underline and drops everything else, dim
    /// included (§8, #234 item 7) — on a screen as on the printed path, so a
    /// `mono` screen does not dim what `list` prints plain.
    #[test]
    fn no_color_drops_dim_on_a_screen_too() {
        let s = Style {
            dim: true,
            ..Style::fg(Rgb::new(1, 2, 3)).bold()
        };
        let none = rt_style(s, &caps(ColorDepth::None, true));
        assert!(!none.add_modifier.contains(Modifier::DIM), "{none:?}");
        assert!(none.add_modifier.contains(Modifier::BOLD));
    }

    fn slate() -> crate::theme::Theme {
        crate::theme::builtin("slate").unwrap()
    }

    fn draw_with(
        th: &crate::theme::Theme,
        f: impl FnOnce(&Surface, &mut ratatui::Frame),
    ) -> ratatui::buffer::Buffer {
        use ratatui::backend::TestBackend;
        let mut term = ratatui::Terminal::new(TestBackend::new(12, 3)).unwrap();
        let s = Surface::of(th, &caps(ColorDepth::Truecolor, true));
        term.draw(|frame| f(&s, frame)).unwrap();
        term.backend().buffer().clone()
    }

    /// The canvas reaches every cell, and a word drawn after it with a
    /// foreground alone keeps the canvas under it.
    #[test]
    fn the_canvas_paints_every_cell_and_a_word_keeps_it() {
        use ratatui::text::Span;
        let buf = draw_with(&slate(), |s, f| {
            s.paint_canvas(f);
            let a = f.area();
            let accent = ratatui::style::Style::default().fg(Color::Rgb(1, 2, 3));
            line_at(f, a, 1, 0, vec![Span::styled("word", accent)]);
        });
        let ground = Color::Rgb(0x10, 0x1b, 0x22);
        for y in 0..3 {
            for x in 0..12 {
                assert_eq!(buf[(x, y)].bg, ground, "({x},{y})");
            }
        }
        assert_eq!(buf[(0, 1)].fg, Color::Rgb(1, 2, 3));
        assert_eq!(buf[(5, 1)].fg, Color::Rgb(0xeb, 0xef, 0xf0), "body text");
    }

    /// The selected band runs the row's whole width and puts its own
    /// foreground and bold over every word on it: the overdue colour does not
    /// survive on the mint.
    #[test]
    fn the_selected_band_overrides_every_colour_on_its_row() {
        use ratatui::text::Span;
        let buf = draw_with(&slate(), |s, f| {
            s.paint_canvas(f);
            let a = f.area();
            let hot = ratatui::style::Style::default().fg(Color::Rgb(0xff, 0xb4, 0x9a));
            line_at(f, a, 1, 0, vec![Span::raw("> "), Span::styled("late", hot)]);
            s.paint_selected(
                f,
                ratatui::layout::Rect {
                    y: 1,
                    height: 1,
                    ..a
                },
            );
        });
        for x in 0..12 {
            assert_eq!(buf[(x, 1)].bg, Color::Rgb(0x9c, 0xe7, 0xd4), "x {x}");
            assert_eq!(buf[(x, 1)].fg, Color::Rgb(0x0c, 0x24, 0x24), "x {x}");
            assert!(buf[(x, 1)].modifier.contains(Modifier::BOLD), "x {x}");
        }
        assert_eq!(buf[(0, 0)].bg, Color::Rgb(0x10, 0x1b, 0x22));
    }

    /// A theme that paints no ground draws exactly what it drew before: no
    /// background, and no style at all on cells that hold nothing.
    #[test]
    fn a_theme_on_the_terminals_ground_paints_nothing() {
        use ratatui::text::Span;
        let nord = crate::theme::builtin("nord").unwrap();
        let buf = draw_with(&nord, |s, f| {
            s.paint_canvas(f);
            let a = f.area();
            s.paint_strip(
                f,
                ratatui::layout::Rect {
                    y: 2,
                    height: 1,
                    ..a
                },
            );
            line_at(f, a, 1, 0, vec![Span::raw("row")]);
            s.paint_selected(
                f,
                ratatui::layout::Rect {
                    y: 1,
                    height: 1,
                    ..a
                },
            );
        });
        let blank = ratatui::buffer::Cell::default().style();
        for y in 0..3 {
            for x in 0..12 {
                assert_eq!(buf[(x, y)].style(), blank, "({x},{y})");
            }
        }
        let spans = vec![Span::raw("a")];
        let s = Surface::of(&nord, &caps(ColorDepth::Truecolor, true));
        assert_eq!(band(spans.clone(), s.selected, 10), spans);
    }

    /// `band` patches each span and pads to the width, for a panel that
    /// returns lines rather than drawing them.
    #[test]
    fn a_band_patches_each_span_and_runs_the_width() {
        use ratatui::text::Span;
        let s = Surface::of(&slate(), &caps(ColorDepth::Truecolor, true));
        let warn = ratatui::style::Style::default().fg(Color::Rgb(0xf4, 0xcf, 0x82));
        let got = band(
            vec![Span::raw("> "), Span::styled("blocked", warn)],
            s.selected,
            12,
        );
        let text: String = got.iter().map(|sp| sp.content.as_ref()).collect();
        assert_eq!(text, "> blocked   ");
        for sp in &got {
            assert_eq!(sp.style.fg, Some(Color::Rgb(0x0c, 0x24, 0x24)), "{sp:?}");
            assert_eq!(sp.style.bg, Some(Color::Rgb(0x9c, 0xe7, 0xd4)), "{sp:?}");
        }
    }

    /// At 256 and 16 colours the mint band and its dark words are still two
    /// colours, and so is every other pair a screen paints, the key on its
    /// strip included: a pair that folds into one colour is drawn in the
    /// terminal's own, bold, never invisible.
    #[test]
    fn every_slate_surface_pair_stays_two_colours_or_drops_to_bold() {
        for name in ["slate", "slate-light"] {
            let th = crate::theme::builtin(name).unwrap();
            for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
                let s = Surface::of(&th, &caps(depth, true));
                let pairs = [
                    ("canvas", s.canvas),
                    ("selected", s.selected),
                    ("keys", s.keys),
                    ("key", s.key),
                ];
                for (role, st) in pairs {
                    match (st.fg, st.bg) {
                        (Some(Color::Reset), Some(Color::Reset)) => assert!(
                            st.add_modifier.contains(Modifier::BOLD),
                            "{name} {role} {depth:?} collapsed without emphasis"
                        ),
                        (Some(fg), Some(bg)) => assert_ne!(fg, bg, "{name} {role} {depth:?}"),
                        other => panic!("{name} {role} {depth:?}: half a pair {other:?}"),
                    }
                }
            }
        }
    }

    fn slate_with(roles: &str) -> crate::theme::Theme {
        let src = format!("extends = \"slate\"\n[roles]\n{roles}");
        crate::theme::merge(&slate(), &crate::theme::parse_user_theme(&src).unwrap())
    }

    /// A selected pair that is one colour (a user file that set the band's
    /// words to its own ground) is drawn in the terminal's own colours, bold,
    /// on both paths: laid over a painted row, and patched into a panel's
    /// line. The band used to keep the canvas's colours under its bold, and
    /// `band` dropped it whole, bold included.
    #[test]
    fn a_collapsed_band_resets_to_the_terminals_colours_and_stays_bold() {
        use ratatui::text::Span;
        let th = slate_with("surface.selected = { fg = \"#9ce7d4\" }\n");
        let buf = draw_with(&th, |s, f| {
            s.paint_canvas(f);
            let a = f.area();
            line_at(f, a, 1, 0, vec![Span::raw("row")]);
            s.paint_selected(
                f,
                ratatui::layout::Rect {
                    y: 1,
                    height: 1,
                    ..a
                },
            );
        });
        for x in 0..12 {
            let c = &buf[(x, 1)];
            assert_eq!((c.fg, c.bg), (Color::Reset, Color::Reset), "x {x}");
            assert!(c.modifier.contains(Modifier::BOLD), "x {x}");
        }
        assert_eq!(buf[(0, 0)].bg, Color::Rgb(0x10, 0x1b, 0x22));

        let s = Surface::of(&th, &caps(ColorDepth::Truecolor, true));
        let got = band(vec![Span::raw("a")], s.selected, 4);
        let text: String = got.iter().map(|sp| sp.content.as_ref()).collect();
        assert_eq!(text, "a   ");
        for sp in &got {
            assert_eq!(sp.style.fg, Some(Color::Reset), "{sp:?}");
            assert_eq!(sp.style.bg, Some(Color::Reset), "{sp:?}");
            assert!(sp.style.add_modifier.contains(Modifier::BOLD), "{sp:?}");
        }
    }

    /// A key is read on the strip: a user file that moves only the strip's
    /// ground moves the keys' ground with it, so the strip stays one bar. A
    /// key ground the file names itself is kept.
    #[test]
    fn a_key_sits_on_the_strips_ground_unless_it_names_its_own() {
        let tc = caps(ColorDepth::Truecolor, true);
        let s = Surface::of(&slate_with("surface.keys = { bg = \"#000000\" }\n"), &tc);
        assert_eq!(s.key.bg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(s.key.fg, Some(Color::Rgb(0x80, 0xe3, 0xce)));
        let s = Surface::of(
            &slate_with(
                "surface.keys = { bg = \"#000000\" }\nsurface.key = { bg = \"#222222\" }\n",
            ),
            &tc,
        );
        assert_eq!(s.key.bg, Some(Color::Rgb(0x22, 0x22, 0x22)));
    }

    /// A collapsed pair printed by the shared renderer (`Style::paint`, read
    /// back by `painted_line`, as pick draws `list`'s rows) resets the ground
    /// under it, as `rt_style` does: bold alone kept the canvas's colours.
    #[test]
    fn a_collapsed_printed_span_resets_the_ground_it_lands_on() {
        let th = slate_with("surface.selected = { fg = \"#9ce7d4\" }\n");
        let printed = th
            .role("surface.selected")
            .paint("row", &caps(ColorDepth::Truecolor, true));
        let line = painted_line(&printed);
        let st = line.spans[0].style;
        assert_eq!(
            (st.fg, st.bg),
            (Some(Color::Reset), Some(Color::Reset)),
            "{printed:?}"
        );
        assert!(st.add_modifier.contains(Modifier::BOLD));
        let buf = draw_with(&th, |s, f| {
            s.paint_canvas(f);
            let a = f.area();
            line_at(f, a, 1, 0, line.spans.clone());
        });
        assert_eq!(buf[(0, 1)].bg, Color::Reset);
        assert_eq!(buf[(5, 1)].bg, Color::Rgb(0x10, 0x1b, 0x22));
    }

    /// A key inherits the strip as the strip is drawn: when the strip's pair
    /// folds into one colour and falls back to the terminal's, the keys fall
    /// back with it rather than repainting the strip's raw colour.
    #[test]
    fn a_key_follows_a_strip_that_falls_back_to_the_terminals_colours() {
        let tc = caps(ColorDepth::Truecolor, true);
        let s = Surface::of(&slate_with("surface.keys = { fg = \"#1d2c37\" }\n"), &tc);
        assert_eq!(s.keys.bg, Some(Color::Reset));
        assert_eq!(s.key.bg, Some(Color::Reset));
    }

    /// The writer touches nothing when the terminal is not a 16-colour one:
    /// at 256 colours `38;5;3` is sent as written.
    #[test]
    fn a_basic_sgr_writer_that_is_off_passes_every_byte_through() {
        use std::io::Write;
        let mut w = BasicSgr::off(Vec::new());
        w.write_all(b"a\x1b[38;5;3mb").unwrap();
        assert_eq!(w.into_inner(), b"a\x1b[38;5;3mb");
    }

    /// A 16-colour terminal is sent basic SGR (30–37, 90–97, 40–47,
    /// 100–107), never the indexed `38;5;n` crossterm writes for every
    /// colour: a terminal that speaks only the basic codes drops those, and
    /// with them the ground slate paints.
    #[test]
    fn a_16_colour_frame_reaches_the_terminal_as_basic_sgr() {
        use ratatui::text::Span;
        let th = slate();
        let c = caps(ColorDepth::Ansi16, true);
        let mut term = ratatui::Terminal::new(testing::Recording::new(12, 3)).unwrap();
        term.draw(|f| {
            let s = Surface::of(&th, &c);
            s.paint_canvas(f);
            let a = f.area();
            let hot = rt_style(th.role("overdue"), &c);
            line_at(f, a, 1, 0, vec![Span::styled("late", hot)]);
        })
        .unwrap();
        let bytes = String::from_utf8_lossy(&term.backend().bytes()).into_owned();
        assert!(
            !bytes.contains("38;5;") && !bytes.contains("48;5;"),
            "indexed colour reached a 16-colour terminal: {bytes:?}"
        );
        let basic_bg = (40..48)
            .chain(100..108)
            .any(|n| bytes.contains(&format!("[{n}m")) || bytes.contains(&format!(";{n}m")));
        assert!(
            basic_bg,
            "the canvas was not sent as a basic background: {bytes:?}"
        );
    }

    /// The rewrite holds across writes that split a sequence, and leaves the
    /// 256-colour and truecolor forms and plain text alone.
    #[test]
    fn basic_sgr_rewrites_only_the_sixteen_indexed_colours() {
        use std::io::Write;
        let mut w = BasicSgr::new(Vec::new());
        for part in [
            "a\x1b[38;5;",
            "3;48;5;12mb",
            "\x1b[38;5;200m\x1b[48;2;1;2;3m",
            "\x1b[48;5;8m\x1b[",
            "1mc",
        ] {
            w.write_all(part.as_bytes()).unwrap();
        }
        w.flush().unwrap();
        assert_eq!(
            String::from_utf8(w.into_inner()).unwrap(),
            "a\x1b[33;104mb\x1b[38;5;200m\x1b[48;2;1;2;3m\x1b[100m\x1b[1mc"
        );
    }

    fn caps(depth: ColorDepth, ansi: bool) -> Caps {
        Caps {
            depth,
            ansi,
            unicode: true,
        }
    }

    /// `IN_RAW_MODE` is a process-global, so the two tests that drive it have to
    /// be serialised or cargo's parallel test threads interleave one test's
    /// arming with the other's assertion. Same reason `config.rs` takes an
    /// explicit directory instead of setting `$TASQX_CONFIG_DIR`.
    static RAW_FLAG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The refusal that stops `tasqx config edit` writing `\x1b[?1049h` into a
    /// pipe or a redirect. A TUI that starts anyway produces a file full of
    /// escape codes and a command that appears to hang, which is the single most
    /// common way an interactive subcommand breaks a script.
    #[test]
    fn a_plain_capability_level_refuses_the_alt_screen() {
        let real = |c: &Caps| is_interactive_with(c, true, true);
        assert!(
            !real(&Caps::PLAIN),
            "piped/dumb must never open the alt screen"
        );
        let truecolor = caps(ColorDepth::Truecolor, true);
        let ansi16 = caps(ColorDepth::Ansi16, true);
        // NO_COLOR is still a terminal: emphasis-only, but interactive.
        let nocolor = caps(ColorDepth::None, true);
        assert!(real(&truecolor));
        assert!(real(&ansi16));
        assert!(real(&nocolor));
    }

    /// Interactivity is a question about the STREAMS, and asking `Caps` instead
    /// was a real bug, not a theoretical one: `CLICOLOR_FORCE=1 tasqx config
    /// edit | cat` HUNG FOREVER and had to be killed. `Caps::detect` reports a
    /// TTY when colour is forced — that flag exists to say "colour even when
    /// piped", which is the opposite of "a human is at the keyboard" — so the
    /// event loop started against a stdin that never delivered a key.
    ///
    /// Both streams matter: stdout carries the alternate screen, stdin feeds the
    /// loop. Either one redirected means nobody is driving this.
    #[test]
    fn a_redirected_stream_refuses_even_when_colour_is_forced() {
        let forced = caps(ColorDepth::Truecolor, true);
        assert!(
            !is_interactive_with(&forced, false, true),
            "piped stdout must refuse"
        );
        assert!(
            !is_interactive_with(&forced, true, false),
            "redirected stdin must refuse"
        );
        assert!(!is_interactive_with(&forced, false, false));
        assert!(
            is_interactive_with(&forced, true, true),
            "a real terminal still works"
        );
    }

    /// The bytes that give the user their shell back. Pinned literally because
    /// the failure — no cursor, no echo — is invisible to CI and only ever
    /// discovered by a person whose terminal is already ruined.
    #[test]
    fn the_restore_sequence_leaves_the_alt_screen_and_shows_the_cursor() {
        let mut buf: Vec<u8> = Vec::new();
        write_restore(&mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert!(
            s.contains("\x1b[?1049l"),
            "must leave the alternate screen: {s:?}"
        );
        assert!(s.contains("\x1b[?25h"), "must show the cursor again: {s:?}");
    }

    /// Exactly one restore. The hook fires first, then unwinding drops the
    /// guard; if both emitted the sequence the second `\x1b[?1049l` would land
    /// on a terminal already back on the normal screen and eat the scrollback.
    #[test]
    fn the_restore_runs_once_even_when_two_paths_claim_it() {
        let flag = AtomicBool::new(true);
        let mut first: Vec<u8> = Vec::new();
        let mut second: Vec<u8> = Vec::new();

        assert!(
            restore_once(&flag, &mut first),
            "the first claim does the work"
        );
        assert!(
            !restore_once(&flag, &mut second),
            "the second claim is a no-op"
        );
        assert!(!first.is_empty());
        assert!(
            second.is_empty(),
            "a second restore must emit nothing: {second:?}"
        );
    }

    /// A guard that never armed must not emit anything. Restoring a terminal
    /// that was never put into the alt screen writes `\x1b[?1049l` to whatever
    /// stdout happens to be — including a pipe.
    #[test]
    fn a_guard_over_an_unarmed_terminal_writes_nothing() {
        let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        IN_RAW_MODE.store(false, Ordering::SeqCst);
        let mut sink: Vec<u8> = Vec::new();
        drop(Restore::new(&mut sink, false));
        assert!(sink.is_empty(), "unarmed guard emitted {sink:?}");
    }

    /// The classic way a TUI ruins someone's day: a panic inside the alt screen
    /// with raw mode on. `Drop` runs while the panic unwinds, so the guard is
    /// what covers the panic path (the hook covers *ordering* against the panic
    /// message, which `set_hook` being process-global keeps out of this test —
    /// its body is `restore_once`, covered above).
    ///
    /// Serialised against the other `IN_RAW_MODE` test by `RAW_FLAG_LOCK`,
    /// because the flag is a process-global that cargo's parallel test threads
    /// would otherwise interleave. `catch_unwind` stops the unwind inside the
    /// closure, so this frame never unwinds and the lock is never poisoned.
    #[test]
    fn a_panic_inside_the_alt_screen_still_restores_the_terminal() {
        let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // A writer the panicking scope can own and the test can read after.
        let sink = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl Write for Shared {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        IN_RAW_MODE.store(true, Ordering::SeqCst);
        let inner = sink.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = Restore::new(Shared(inner), false);
            panic!("render blew up");
        }));

        assert!(
            result.is_err(),
            "the panic must still propagate, not be swallowed"
        );
        let out = String::from_utf8(sink.lock().unwrap().clone()).unwrap();
        assert!(
            out.contains("\x1b[?1049l") && out.contains("\x1b[?25h"),
            "the terminal was not restored while unwinding: {out:?}"
        );
        assert!(
            !IN_RAW_MODE.load(Ordering::SeqCst),
            "the flag must be cleared by the restore"
        );
    }

    /// The gap D26's "On terminal safety" note left open on purpose: a panic
    /// and the three key-driven exits (`q`, `esc`, `ctrl-c`) are covered, but
    /// nothing reached the restore path when the process was asked to
    /// terminate from *outside* it — a real SIGTERM, SIGHUP or SIGQUIT sent by
    /// `kill`, `timeout`'s deadline, or a supervisor stop.
    ///
    /// Driven with `SIGUSR1` rather than one of the three production signals,
    /// so the test binary survives the assertion instead of dying with it —
    /// `install_signal_teardown` itself, which really does end the process via
    /// `emulate_default_handler`, is exercised only by construction, the same
    /// way `install_panic_hook`'s `set_hook` call is (see its doc comment).
    /// `spawn_signal_listener` is the real `signal_hook` wiring in both cases;
    /// only the signal and the final disposition differ.
    #[cfg(unix)]
    #[test]
    fn a_real_signal_reaches_the_restore_before_the_process_would_die() {
        let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        IN_RAW_MODE.store(true, Ordering::SeqCst);

        let sink: std::sync::Arc<std::sync::Mutex<Vec<u8>>> = Default::default();
        let disabled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (tx, rx) = std::sync::mpsc::channel();

        let sink2 = sink.clone();
        let disabled2 = disabled.clone();
        let installed = spawn_signal_listener(&[signal_hook::consts::SIGUSR1], move |sig| {
            let mut w = sink2.lock().unwrap_or_else(|e| e.into_inner());
            restore_terminal(&IN_RAW_MODE, &mut *w, || {
                disabled2.fetch_add(1, Ordering::SeqCst);
            });
            let _ = tx.send(sig);
        });
        assert!(
            installed,
            "SIGUSR1 registration must succeed on a real unix process"
        );

        signal_hook::low_level::raise(signal_hook::consts::SIGUSR1)
            .expect("raising a signal against our own process must succeed");

        let seen = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the listener thread must receive the signal and call back");
        assert_eq!(seen, signal_hook::consts::SIGUSR1);

        let out = String::from_utf8(sink.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .expect("restore bytes are valid UTF-8");
        assert!(
            out.contains("\x1b[?1049l") && out.contains("\x1b[?25h"),
            "a signal delivered from outside the process must still restore \
             the terminal: {out:?}"
        );
        assert_eq!(
            disabled.load(Ordering::SeqCst),
            1,
            "the signal path must take the console out of raw mode too, not \
             just emit the escape sequences"
        );
        assert!(
            !IN_RAW_MODE.load(Ordering::SeqCst),
            "the flag must be cleared by the restore"
        );
    }

    /// The half of the restore no escape sequence can do. `\x1b[?1049l` leaves
    /// the alt screen and `\x1b[?25h` shows the cursor, but raw mode is a
    /// termios (or Windows console-mode) setting, and process exit does not put
    /// it back — so the hook has to call `disable_raw_mode` itself.
    ///
    /// It used to not: the hook discarded `restore_once`'s answer, and because
    /// Rust runs the hook *before* unwinding, the hook won the latch and the
    /// guard's `Drop` then short-circuited on `restore_once(..) && self.raw`.
    /// Nothing anywhere called `disable_raw_mode`, and `tasqx config edit`
    /// panicking left the user in the shell DESIGN.md D26 names: no echo, no
    /// line editing, Ctrl-C dead.
    ///
    /// The console step is injected because a test process has no console to put
    /// into raw mode — the same seam `is_interactive_with` uses for the stream
    /// facts, for the same reason.
    #[test]
    fn the_panic_hook_takes_the_console_out_of_raw_mode() {
        let _lock = RAW_FLAG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        IN_RAW_MODE.store(true, Ordering::SeqCst);
        let disabled = std::cell::Cell::new(0usize);
        let mut sink: Vec<u8> = Vec::new();

        assert!(
            panic_restore(&mut sink, || disabled.set(disabled.get() + 1)),
            "the hook is the first claim on an armed terminal"
        );
        assert_eq!(
            disabled.get(),
            1,
            "the hook left the console in raw mode; escape codes cannot undo termios"
        );
        assert!(
            String::from_utf8(sink).unwrap().contains("\x1b[?1049l"),
            "the hook must also leave the alternate screen"
        );
        assert!(
            !IN_RAW_MODE.load(Ordering::SeqCst),
            "the hook must consume the latch so the guard does not restore twice"
        );
    }

    /// The loser of the latch must not touch the console mode. The hook is
    /// process-global: it fires for every panic, including ones raised long
    /// after `with_terminal` returned. Calling `disable_raw_mode` there would
    /// reach for a console this process is no longer driving.
    #[test]
    fn a_lost_restore_latch_leaves_the_console_mode_alone() {
        let flag = AtomicBool::new(false);
        let disabled = std::cell::Cell::new(0usize);
        let mut sink: Vec<u8> = Vec::new();

        let claimed = restore_terminal(&flag, &mut sink, || disabled.set(disabled.get() + 1));
        assert!(!claimed, "an unarmed restore must not claim the terminal");
        assert_eq!(
            disabled.get(),
            0,
            "an unarmed restore must not disable raw mode"
        );
        assert!(sink.is_empty(), "an unarmed restore emitted {sink:?}");
    }

    /// The TUI must render through the theme at the terminal's real depth, not
    /// pick colors of its own. A truecolor style quantized differently here than
    /// in `Style::paint` would make the live preview show colors the printed
    /// output never produces — which would make the preview actively misleading
    /// rather than merely decorative.
    #[test]
    fn styles_quantize_to_the_same_color_the_sgr_printer_picks() {
        let rgb = Rgb::new(0x88, 0xc0, 0xd0);
        let s = Style::fg(rgb).bold();

        let true_ = rt_style(s, &caps(ColorDepth::Truecolor, true));
        assert_eq!(true_.fg, Some(Color::Rgb(0x88, 0xc0, 0xd0)));
        assert!(true_.add_modifier.contains(Modifier::BOLD));

        // The indexed forms must agree with the printer's own quantization.
        let i256 = rt_style(s, &caps(ColorDepth::Ansi256, true));
        assert_eq!(i256.fg, Some(Color::Indexed(rgb.to_xterm256())));
        let i16 = rt_style(s, &caps(ColorDepth::Ansi16, true));
        assert_eq!(i16.fg, Some(Color::Indexed(rgb.to_ansi16())));
        assert!(
            rgb.to_ansi16() < 16,
            "an ANSI16 index must stay in the basic range"
        );

        // NO_COLOR drops color and keeps emphasis, exactly as `Style::paint` does.
        let none = rt_style(s, &caps(ColorDepth::None, true));
        assert_eq!(none.fg, None, "NO_COLOR must not colour the TUI");
        assert!(
            none.add_modifier.contains(Modifier::BOLD),
            "emphasis survives NO_COLOR"
        );
    }

    fn fitted(text: &str, width: usize) -> String {
        fit_spans(
            vec![ratatui::text::Span::raw(text.to_string())],
            width,
            true,
        )
        .iter()
        .map(|s| s.content.to_string())
        .collect()
    }

    /// #36: a cut is measured in display cells, not in characters. CJK and
    /// emoji are two cells each, a combining mark is none, and a cut that
    /// counted characters overflowed the budget and lost its ellipsis to the
    /// frame's own clip. Every case keeps the mark and stays inside the width.
    #[test]
    fn fit_spans_cuts_by_display_cells_and_keeps_the_ellipsis() {
        for (text, width) in [
            ("日本語 ", 4),
            ("日本 ", 4),
            ("日本  ", 4),
            ("🙂🙂 ", 4),
            ("🙂🙂🙂", 5),
            ("e\u{301}e\u{301}e\u{301}e\u{301} ", 4),
            ("ab日本 ", 5),
        ] {
            let out = fitted(text, width);
            assert!(
                out.ends_with('…'),
                "{text:?} cut to {width} cells must end in the mark, got {out:?}"
            );
            assert!(
                crate::render::width(&out) <= width,
                "{text:?} cut to {width} cells must fit them, got {out:?} ({} cells)",
                crate::render::width(&out)
            );
        }
    }

    fn fitted_spans(spans: &[&str], width: usize, unicode: bool) -> String {
        fit_spans(
            spans
                .iter()
                .map(|t| ratatui::text::Span::raw(t.to_string()))
                .collect(),
            width,
            unicode,
        )
        .iter()
        .map(|s| s.content.to_string())
        .collect()
    }

    /// Review round 1: the ASCII mark is three cells, and it was reserved
    /// only inside the span the edge fell in, so `"abc"` + `"  "` fitted to
    /// four came out `"abc..."`, six. The mark is reserved across the whole
    /// line and clipped to the width when even it does not fit.
    #[test]
    fn the_ascii_mark_is_reserved_across_the_line_and_clipped_to_tiny_widths() {
        assert_eq!(fitted_spans(&["abc", "  "], 4, false), "a...");
        assert_eq!(fitted_spans(&["ab", "cdef"], 5, false), "ab...");
        assert_eq!(fitted_spans(&["abcdef"], 2, false), "..");
        assert_eq!(fitted_spans(&["abcdef"], 1, false), ".");
        assert_eq!(fitted_spans(&["abcdef"], 0, false), "");
        assert_eq!(fitted_spans(&["abcdef"], 1, true), "…");
    }

    /// Exact output across span boundaries for marks that take no cell and
    /// clusters that take two: a combining accent stays on its letter, a ZWJ
    /// family is kept or dropped whole, and the mark lands inside the width.
    #[test]
    fn a_cut_across_spans_keeps_clusters_whole() {
        let e = "e\u{301}";
        assert_eq!(
            fitted_spans(&[&format!("{e}{e}"), &format!("{e}{e}{e}")], 4, true),
            format!("{e}{e}{e}…")
        );
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let fam_w = crate::render::width(family);
        let out = fitted_spans(&["ab", &format!("{family}{family}")], 2 + fam_w + 1, true);
        assert_eq!(out, format!("ab{family}…"));
        // One cell short of the family and its mark: the family is dropped
        // whole, never split at a joiner.
        let out = fitted_spans(&["ab", &format!("{family}{family}")], 2 + fam_w, true);
        assert_eq!(out, "ab…");
    }

    /// Round 2 of the review: a cluster can straddle two spans. Cut span by
    /// span, a ZWJ family split at its joiner was measured as two pieces and
    /// kept half, and a heart whose VS16 (which makes it two cells) opens
    /// the next span was counted one cell short, so the line overflowed.
    /// The cut now runs over the whole line's graphemes.
    #[test]
    fn a_cluster_split_across_two_spans_is_kept_or_dropped_whole() {
        let man = "\u{1F468}\u{200D}";
        let rest = "\u{1F469}\u{200D}\u{1F467}";
        let family = format!("{man}{rest}");
        let fam_w = crate::render::width(&family);
        let spans = [&*format!("ab{man}"), &*format!("{rest}cd")];
        assert_eq!(
            fitted_spans(&spans, 2 + fam_w + 2, true),
            format!("ab{family}cd")
        );
        assert_eq!(
            fitted_spans(&spans, 2 + fam_w + 1, true),
            format!("ab{family}…")
        );
        assert_eq!(fitted_spans(&spans, 2 + fam_w, true), "ab…");

        let heart = "\u{2764}\u{FE0F}";
        assert_eq!(crate::render::width(heart), 2);
        let spans = ["ab\u{2764}", "\u{FE0F}cd"];
        // Five cells counted span by span, six on screen: it must be cut.
        assert_eq!(fitted_spans(&spans, 5, true), format!("ab{heart}…"));
        assert_eq!(fitted_spans(&spans, 4, true), "ab…");
        assert_eq!(fitted_spans(&spans, 6, true), format!("ab{heart}cd"));
    }

    /// The warning at one and two columns: the size line is cut to the width
    /// rather than to a mark wider than it, and nothing underflows.
    #[test]
    fn the_warning_draws_in_a_one_or_two_column_window() {
        use ratatui::backend::TestBackend;
        for w in 1..=3u16 {
            for unicode in [false, true] {
                let mut term = ratatui::Terminal::new(TestBackend::new(w, 5)).unwrap();
                term.draw(|f| {
                    draw_too_small(f, FLOOR, ratatui::style::Style::default(), unicode);
                })
                .unwrap();
            }
        }
        assert_eq!(crate::render::truncate("window too small", 2, false), "..");
        assert_eq!(crate::render::truncate("window too small", 1, false), ".");
    }

    /// The zero-width case the other way round: four letters with a combining
    /// accent each are four cells, so they fit four cells untouched.
    #[test]
    fn fit_spans_leaves_a_line_that_fits_by_cells_alone() {
        let accented = "e\u{301}e\u{301}e\u{301}e\u{301}";
        assert_eq!(fitted(accented, 4), accented);
        assert_eq!(fitted("日本", 4), "日本");
    }
}
