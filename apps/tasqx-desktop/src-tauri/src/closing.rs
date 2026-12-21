//! Closing the window (D336). The page is asked first, through Tauri's own
//! close-requested event: while it listens Tauri keeps the window open, and
//! the page destroys it when nothing would be lost. So a page that hangs would
//! keep its window for ever. This is the host's half: it notices that nothing
//! came back, and lets the next close through.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Manager, State, WebviewWindow, Window, WindowEvent};

/// How long a page may be silent before it no longer holds its window. Long
/// enough for one that is only busy: closing over it would lose what is typed.
const SILENCE: Duration = Duration::from_secs(3);

const QUIT: &str = "quit";

/// When the page was first asked to close and has not answered since.
#[derive(Default)]
pub(crate) struct CloseWatch(Mutex<Option<Instant>>);

impl CloseWatch {
    /// Asked again at `now`: whether the page has been silent for too long.
    fn gave_up(&self, now: Instant) -> bool {
        let mut since = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        now.duration_since(*since.get_or_insert(now)) >= SILENCE
    }

    fn answered(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// One close never forces the window: a page that is late still gets to ask.
/// The next one does, once the page has been silent since the first.
pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    if window.state::<CloseWatch>().gave_up(Instant::now()) {
        // Fails only when the event loop is gone, and the window with it.
        let _ = window.destroy();
    }
}

/// The page's question is on screen. It can be asked of a window that is
/// minimised or behind another one, from the taskbar: that has to be seen.
#[tauri::command]
pub(crate) fn close_asked(
    window: WebviewWindow,
    watch: State<'_, CloseWatch>,
) -> Result<(), String> {
    watch.answered();
    if window.is_minimized().map_err(|e| e.to_string())? {
        window.unminimize().map_err(|e| e.to_string())?;
    }
    window.set_focus().map_err(|e| e.to_string())
}

/// macOS only. The Quit item Tauri puts in the app menu ends the process
/// without asking any window, so ⌘Q would drop what is typed. This one closes
/// the windows as their own button does, and the app ends with the last one.
pub(crate) fn quit_asks_first(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::default(app)?;
    if let Some(first) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        // Quit is the last item of the app menu.
        let last = first.items()?.len().saturating_sub(1);
        first.remove_at(last)?;
        let label = format!("Quit {}", app.package_info().name);
        first.append(&MenuItem::with_id(
            app,
            QUIT,
            label,
            true,
            Some("CmdOrCtrl+Q"),
        )?)?;
    }
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        if event.id() == QUIT {
            for window in app.webview_windows().values() {
                let _ = window.close();
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_stays_silent_holds_the_window_until_the_next_close() {
        let (watch, start) = (CloseWatch::default(), Instant::now());
        assert!(!watch.gave_up(start), "the first close only asks");
        assert!(!watch.gave_up(start + SILENCE / 2), "it may just be busy");
        assert!(watch.gave_up(start + SILENCE));
    }

    #[test]
    fn a_page_that_answered_holds_the_window_however_long_the_reader_takes() {
        let (watch, start) = (CloseWatch::default(), Instant::now());
        assert!(!watch.gave_up(start));
        watch.answered();
        assert!(!watch.gave_up(start + 100 * SILENCE));
        assert!(watch.gave_up(start + 101 * SILENCE), "it hung since");
    }
}
