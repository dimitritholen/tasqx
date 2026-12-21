//! The one-time hint that codex skipped its hook.

use crate::config;

use super::agent_args::CODEX_HOOK_COMMAND;

/// The file beside `config.toml` that serialises [`hint_once`] across
/// processes (#94). Empty; only its lock matters.
const HINT_LOCK: &str = ".codex-hook-hint.lock";

/// The one-time hint that codex skipped the hook (D256), remembered in the
/// `work.codex_hook_hint` setting.
pub(super) fn hint_once() {
    hint_once_in(config::config_dir().as_deref(), || {
        eprintln!(
            "tasqx: codex did not run its `{CODEX_HOOK_COMMAND}` hook, so tasqx found the \
             session from its rollout instead. Codex skips a hook until you trust it: run \
             /hooks in codex once and trust `{CODEX_HOOK_COMMAND}`. (Said once.)"
        );
    });
}

/// [`hint_once`] over the `config.toml` in `dir`, saying the hint with `say`.
///
/// The setting is read fresh, not through the process's one parse (D274,
/// #94): that parse is from before codex started, and another `tasqx work`
/// or a `tasqx config set` may have written it while codex ran.
///
/// The read, the saying and the write hold an exclusive lock on
/// [`HINT_LOCK`] beside the file, so two sessions ending together say it
/// once. The lock is only ever tried, never waited for: a session that finds
/// it held skips the hint, which the holder is saying, rather than hold up
/// the task release that follows. The OS drops the lock with the process. A
/// lock file that cannot be opened (a read-only directory, say) leaves the
/// hint unserialised, as it was.
fn hint_once_in(dir: Option<&std::path::Path>, say: impl FnOnce()) {
    let setting = config::find("work.codex_hook_hint").expect("work.codex_hook_hint is a setting");
    let lock = dir.and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(HINT_LOCK))
            .ok()
    });
    if let Some(file) = &lock {
        if let Err(std::fs::TryLockError::WouldBlock) = file.try_lock() {
            return;
        }
    }
    if dir
        .and_then(|dir| config::toml_value(Some(dir), setting))
        .as_deref()
        == Some("false")
    {
        return;
    }
    say();
    if let Err(e) = config::write_value(dir, setting, "false") {
        eprintln!("tasqx: note: could not remember the hint: {}", e.message);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A scratch directory of this test's own, empty.
    fn hint_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tasqx-hookhint-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// #94: the hint's setting is read after codex exits, which can be an hour
    /// after `build_ctx` parsed `config.toml` (D274). Another `tasqx work` may
    /// have said the hint and written `false` meanwhile, or the user may have
    /// run `tasqx config set`; the hint must not be said again. The file is
    /// written behind the process's parse, as another process writes it.
    #[test]
    fn the_codex_hook_hint_reads_the_setting_after_codex_exits() {
        let dir = hint_dir("fresh");
        let hint = config::find("work.codex_hook_hint").unwrap();
        // The process's parse of this file, taken before the file exists.
        let launch = config::ConfigFile::at(&dir);
        assert_eq!(launch.value(hint), None, "no file at launch");

        std::fs::write(dir.join("config.toml"), "[work]\ncodex_hook_hint = false\n").unwrap();
        let mut said = false;
        hint_once_in(Some(&dir), || said = true);
        assert!(
            !said,
            "a hint another process already said must not be said again"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #94 review: a session that finds the hint's lock held must not wait for
    /// it. The holder is another session writing the hint to its stderr, and
    /// this one has a task to release; it skips the hint, which the holder is
    /// saying anyway.
    #[test]
    fn a_held_hint_lock_does_not_delay_the_session_that_finds_it() {
        let dir = hint_dir("held");
        let held = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(HINT_LOCK))
            .unwrap();
        held.lock().unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let other = dir.clone();
        let session = std::thread::spawn(move || {
            let mut said = false;
            hint_once_in(Some(&other), || said = true);
            done.send(said).unwrap();
        });
        let said = finished.recv_timeout(std::time::Duration::from_secs(2));
        drop(held);
        session.join().unwrap();
        assert_eq!(
            said,
            Ok(false),
            "the session waited on the lock, or said the hint its holder is saying"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #94 review: two `tasqx work` sessions ending together both read the
    /// hint as due before either wrote `false`, and both said it. Each saying
    /// here takes long enough for every other caller to read the setting in
    /// the meantime; the hint must still be said once.
    #[test]
    fn two_sessions_ending_together_say_the_hint_once() {
        let dir = hint_dir("race");
        let said = std::sync::atomic::AtomicUsize::new(0);
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    start.wait();
                    hint_once_in(Some(&dir), || {
                        said.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    });
                });
            }
        });
        assert_eq!(
            said.into_inner(),
            1,
            "the hint is said once, however many sessions end"
        );
        let hint = config::find("work.codex_hook_hint").unwrap();
        assert_eq!(
            config::toml_value(Some(&dir), hint).as_deref(),
            Some("false")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
