//! The system's dialog for choosing a folder (D357).

use std::path::PathBuf;

/// Ask for a folder in the system's own dialog: its path, or `None` when it
/// was closed. The page learns that path and nothing of what is in it: it has
/// no file access, and it is the daemon that reads the folder.
#[tauri::command]
pub(crate) async fn pick_folder(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let (send, mut receive) = tauri::async_runtime::channel(1);
    let parent = window.clone();
    // macOS and GTK make a dialog on the main thread only. It is waited for
    // here, off that thread, so the window goes on being drawn.
    window
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Choose a folder of markdown files")
                .set_parent(&parent)
                .pick_folder();
            // The receiver waits below for exactly this one.
            let _ = send.try_send(dialog);
        })
        .map_err(|e| e.to_string())?;
    let dialog = receive.recv().await.ok_or("the window is closing")?;
    let picked = dialog.await.map(|folder| folder.path().to_path_buf());
    picked.map(as_text).transpose()
}

/// A path as the page can send it on. One that is not Unicode would become
/// the name of another folder.
fn as_text(path: PathBuf) -> Result<String, String> {
    path.into_os_string()
        .into_string()
        .map_err(|_| "the name of that folder is not valid Unicode".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_answered_as_its_whole_path() {
        let path = std::env::temp_dir().join("notes and more");
        assert_eq!(as_text(path.clone()).as_deref(), Ok(path.to_str().unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_unicode_is_refused_and_not_changed() {
        use std::os::unix::ffi::OsStringExt;
        let path = PathBuf::from(std::ffi::OsString::from_vec(b"/notes/\xff".to_vec()));
        assert!(as_text(path).is_err());
    }
}
