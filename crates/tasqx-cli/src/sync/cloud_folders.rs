//! The OneDrive, Dropbox and iCloud Drive folders on this machine (D352).
//!
//! Each is looked for where its client says it is: an environment variable the
//! client sets, the client's own config file, or the one place it always uses.
//! Nothing searches the disk. The most this lists is one folder,
//! `~/Library/CloudStorage`, where macOS keeps one entry per account.
//!
//! Every place comes from [`Machine`], the home folder included, and none from
//! the system's own calls: a test that hands over a scratch home cannot reach
//! the real one.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Whose conventions a machine follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Os {
    Windows,
    Mac,
    Linux,
}

/// Where to look: the system, and its environment.
pub(super) struct Machine<'a> {
    pub(super) os: Os,
    pub(super) env: &'a dyn Fn(&str) -> Option<OsString>,
}

/// A folder that a cloud client keeps in step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CloudFolder {
    pub(super) name: &'static str,
    pub(super) path: PathBuf,
}

const ONEDRIVE_PERSONAL: &str = "OneDrive (personal)";
const ONEDRIVE_BUSINESS: &str = "OneDrive (business)";
const DROPBOX: &str = "Dropbox";
const DROPBOX_BUSINESS: &str = "Dropbox (business)";
const ICLOUD: &str = "iCloud Drive";

impl Machine<'_> {
    /// The system this tasqx was built for.
    pub(super) fn this_os() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }

    /// The absolute path a variable holds. One that is empty or relative names
    /// no place.
    fn dir(&self, key: &str) -> Option<PathBuf> {
        (self.env)(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    pub(super) fn home(&self) -> Option<PathBuf> {
        self.dir(match self.os {
            Os::Windows => "USERPROFILE",
            Os::Mac | Os::Linux => "HOME",
        })
    }

    /// The cloud folders that exist here, each once, in the order they are
    /// offered.
    pub(super) fn cloud_folders(&self) -> Vec<CloudFolder> {
        let home = self.home();
        let mut found = self.onedrive(home.as_deref());
        found.extend(self.dropbox(home.as_deref()));
        found.extend(self.icloud(home.as_deref()));
        existing_once(found)
    }

    fn onedrive(&self, home: Option<&Path>) -> Vec<CloudFolder> {
        let mut found = Vec::new();
        match self.os {
            Os::Windows => {
                // The client sets one for each kind of account, and `OneDrive`
                // for the one that signed in last.
                found.extend(named(ONEDRIVE_PERSONAL, self.dir("OneDriveConsumer")));
                found.extend(named(ONEDRIVE_BUSINESS, self.dir("OneDriveCommercial")));
                found.extend(self.dir("OneDrive").map(onedrive_at));
            }
            Os::Mac => found.extend(cloud_storage(home, "OneDrive").into_iter().map(onedrive_at)),
            // Microsoft has no client for Linux; `onedrive` is the usual one.
            Os::Linux => found.extend(self.linux_onedrive(home).map(onedrive_at)),
        }
        found.extend(home.map(|h| onedrive_at(h.join("OneDrive"))));
        found
    }

    /// `sync_dir` in the config file of the `onedrive` client for Linux.
    fn linux_onedrive(&self, home: Option<&Path>) -> Option<PathBuf> {
        let home = home?;
        let config = self
            .dir("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home.join(".config"));
        let bytes = read_config(&config.join("onedrive").join("config"))?;
        let text = String::from_utf8(bytes).ok()?;
        let value = text.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "sync_dir").then(|| value.trim().trim_matches('"').to_string())
        })?;
        expand_home(&value, Some(home)).filter(|p| p.is_absolute())
    }

    fn dropbox(&self, home: Option<&Path>) -> Vec<CloudFolder> {
        let places = match self.os {
            Os::Windows => ["APPDATA", "LOCALAPPDATA"]
                .into_iter()
                .filter_map(|key| self.dir(key))
                .map(|dir| dir.join("Dropbox"))
                .collect(),
            Os::Mac | Os::Linux => Vec::from_iter(home.map(|h| h.join(".dropbox"))),
        };
        let mut found: Vec<CloudFolder> = places
            .iter()
            .flat_map(|dir| dropbox_info(&dir.join("info.json")))
            .collect();
        if self.os == Os::Mac {
            let stored = cloud_storage(home, "Dropbox").into_iter();
            found.extend(stored.filter_map(|p| named(DROPBOX, Some(p))));
        }
        found.extend(named(DROPBOX, home.map(|h| h.join("Dropbox"))));
        found
    }

    fn icloud(&self, home: Option<&Path>) -> Option<CloudFolder> {
        let inside = match self.os {
            Os::Windows => "iCloudDrive",
            Os::Mac => "Library/Mobile Documents/com~apple~CloudDocs",
            // Apple has no client for Linux.
            Os::Linux => return None,
        };
        named(ICLOUD, home.map(|h| h.join(inside)))
    }
}

/// `text` as a path, with a leading `~` read as the home folder.
pub(super) fn expand_home(text: &str, home: Option<&Path>) -> Option<PathBuf> {
    match text.strip_prefix('~') {
        Some("") => home.map(Path::to_path_buf),
        Some(rest) if rest.starts_with(['/', '\\']) => home.map(|h| h.join(&rest[1..])),
        _ => Some(PathBuf::from(text)),
    }
}

fn named(name: &'static str, path: Option<PathBuf>) -> Option<CloudFolder> {
    path.map(|path| CloudFolder { name, path })
}

/// The OneDrive folder at `path`, its kind read from its name: a business
/// account's is `OneDrive - <organisation>`, on macOS `OneDrive-<organisation>`.
fn onedrive_at(path: PathBuf) -> CloudFolder {
    let folder = path.file_name().unwrap_or_default().to_string_lossy();
    let business = folder.starts_with("OneDrive - ")
        || (folder.starts_with("OneDrive-") && folder != "OneDrive-Personal");
    let name = if business {
        ONEDRIVE_BUSINESS
    } else {
        ONEDRIVE_PERSONAL
    };
    CloudFolder { name, path }
}

/// The accounts of one client in `~/Library/CloudStorage`, by name. OneDrive's
/// shared libraries stand there too and are a team's, so they are left out.
fn cloud_storage(home: Option<&Path>, client: &str) -> Vec<PathBuf> {
    let Some(home) = home else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(home.join("Library").join("CloudStorage")) else {
        return Vec::new();
    };
    let ours = |name: &str| {
        name.strip_prefix(client).is_some_and(|rest| {
            (rest.is_empty() || rest.starts_with('-')) && !rest.starts_with("-SharedLibraries")
        })
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(ours))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// A client's config file. `None` when it is no file, or longer than any client
/// writes: setup asks a question next, and is not to wait for a broken one.
fn read_config(file: &Path) -> Option<Vec<u8>> {
    const LONGEST: u64 = 256 * 1024;
    // Before it is opened: opening a pipe waits for whoever writes to it.
    if !std::fs::metadata(file).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let opened = std::fs::File::open(file).ok()?;
    opened.take(LONGEST + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LONGEST).then_some(bytes)
}

/// The folders in Dropbox's own `info.json`, one per account.
fn dropbox_info(file: &Path) -> Vec<CloudFolder> {
    let read = || -> Option<Value> { serde_json::from_slice(&read_config(file)?).ok() };
    let Some(info) = read() else {
        return Vec::new();
    };
    [("personal", DROPBOX), ("business", DROPBOX_BUSINESS)]
        .into_iter()
        .filter_map(|(account, name)| {
            let path = PathBuf::from(info.get(account)?.get("path")?.as_str()?);
            named(name, Some(path).filter(|p| p.is_absolute()))
        })
        .collect()
}

/// Those that are folders, each once: two clients' words for one folder, or a
/// link to it, is one choice. The first name wins.
fn existing_once(found: Vec<CloudFolder>) -> Vec<CloudFolder> {
    let mut seen: Vec<PathBuf> = Vec::new();
    found
        .into_iter()
        .filter(|folder| {
            let Ok(real) = folder.path.canonicalize() else {
                return false;
            };
            let new = real.is_dir() && !seen.contains(&real);
            seen.push(real);
            new
        })
        .collect()
}

#[cfg(test)]
mod tests;
