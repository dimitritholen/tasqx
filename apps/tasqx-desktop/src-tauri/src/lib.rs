//! Tauri host for Tasqx Desktop.
//!
//! Thin by design (DESIGN.md D160): the host owns the OS seam — the daemon
//! socket on Unix, the named pipe on Windows — plus the one local file the
//! graph's saved views live in, opening a tasqx release page in the
//! browser, and the system's dialog for choosing a folder, and nothing else.
//! It never parses a frame, never knows a method name, and never applies a task rule.
//! Lines go out as the frontend wrote them and come back as the daemon sent
//! them, over the `tasqx://line` / `tasqx://closed` events.

use std::sync::Arc;

use tauri::Manager;

mod address;
mod browser;
mod closing;
mod connection;
mod daemon_commands;
mod events;
mod folder_picker;
mod graph_views;
mod navigation;
#[cfg(windows)]
mod pipe;
/// The one check of whose a pipe is, for the CLI and this host (D383).
#[cfg(windows)]
#[path = "../../../../crates/tasqx-core/src/daemon/pipe_owner.rs"]
mod pipe_owner;
mod stream;

use connection::Daemon;
pub use daemon_commands::ConnectInfo;
use navigation::app_navigation;

/// Built here and not from the config alone (`create: false`), so the webview
/// carries the navigation guard and keeps nothing that is typed.
fn main_window(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let dev = tauri::is_dev()
        .then(|| app.config().build.dev_url.clone())
        .flatten();
    let config = app
        .config()
        .app
        .windows
        .first()
        .ok_or("tauri.conf.json declares no window")?;
    tauri::WebviewWindowBuilder::from_config(app.handle(), config)?
        // WebView2 keeps what is typed in ordinary fields and offers it again.
        // It has a setting of its own for passwords, which is off.
        .general_autofill_enabled(false)
        .on_navigation(move |url| app_navigation(url, dev.as_ref()))
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .build()?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(Arc::new(Daemon::default()));
            app.manage(closing::CloseWatch::default());
            if cfg!(target_os = "macos") {
                closing::quit_asks_first(app.handle())?;
            }
            main_window(app)
        })
        .on_window_event(closing::on_window_event)
        .invoke_handler(tauri::generate_handler![
            daemon_commands::daemon_default_socket,
            daemon_commands::daemon_connect,
            daemon_commands::daemon_send,
            daemon_commands::daemon_reserve,
            daemon_commands::daemon_disconnect,
            graph_views::graph_views_read,
            graph_views::graph_views_change,
            graph_views::graph_views_quarantine,
            browser::open_release_page,
            browser::open_url,
            folder_picker::pick_folder,
            closing::close_asked
        ])
        .run(tauri::generate_context!())
        .expect("error while running tasqx desktop");
}
