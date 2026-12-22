use std::collections::HashMap;

use super::super::tests::scratch;
use super::*;

/// A scratch home and nothing else: every place comes from `env`.
struct Fake {
    home: PathBuf,
    env: HashMap<&'static str, PathBuf>,
}

impl Fake {
    fn new(tag: &str) -> Fake {
        let home = scratch(tag);
        let env = HashMap::from([("HOME", home.clone()), ("USERPROFILE", home.clone())]);
        Fake { home, env }
    }

    fn dir(&self, inside: &str) -> PathBuf {
        let dir = self.home.join(inside);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(&self, inside: &str, text: &str) {
        let file = self.home.join(inside);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn found(&self, os: Os) -> Vec<(&'static str, PathBuf)> {
        let env = |key: &str| self.env.get(key).map(|p| p.clone().into_os_string());
        let found = Machine { os, env: &env }.cloud_folders();
        found.into_iter().map(|f| (f.name, f.path)).collect()
    }
}

#[test]
fn windows_finds_both_onedrives_dropbox_and_icloud() {
    let mut pc = Fake::new("cloud-win");
    let personal = pc.dir("OneDrive");
    let business = pc.dir("OneDrive - Contoso");
    let dropbox = pc.dir("elsewhere/My Dropbox");
    let icloud = pc.dir("iCloudDrive");
    pc.env.insert("OneDrive", business.clone());
    pc.env.insert("OneDriveConsumer", personal.clone());
    pc.env.insert("OneDriveCommercial", business.clone());
    pc.env.insert("LOCALAPPDATA", pc.home.join("Local"));
    let info = serde_json::json!({ "personal": { "path": dropbox } });
    pc.file("Local/Dropbox/info.json", &info.to_string());
    assert_eq!(
        pc.found(Os::Windows),
        [
            (ONEDRIVE_PERSONAL, personal),
            (ONEDRIVE_BUSINESS, business),
            (DROPBOX, dropbox),
            (ICLOUD, icloud),
        ]
    );
}

#[test]
fn windows_tells_the_kind_of_a_lone_onedrive_by_its_name() {
    let mut pc = Fake::new("cloud-lone");
    let business = pc.dir("OneDrive - Contoso");
    pc.env.insert("OneDrive", business.clone());
    assert_eq!(pc.found(Os::Windows), [(ONEDRIVE_BUSINESS, business)]);
}

#[test]
fn a_mac_finds_the_accounts_in_cloud_storage_and_icloud() {
    let mac = Fake::new("cloud-mac");
    let business = mac.dir("Library/CloudStorage/OneDrive-Contoso");
    let personal = mac.dir("Library/CloudStorage/OneDrive-Personal");
    mac.dir("Library/CloudStorage/OneDrive-SharedLibraries-Contoso");
    mac.dir("Library/CloudStorage/GoogleDrive-me");
    let dropbox = mac.dir("Library/CloudStorage/Dropbox");
    let info = serde_json::json!({ "personal": { "path": dropbox } });
    mac.file(".dropbox/info.json", &info.to_string());
    let icloud = mac.dir("Library/Mobile Documents/com~apple~CloudDocs");
    assert_eq!(
        mac.found(Os::Mac),
        [
            (ONEDRIVE_BUSINESS, business),
            (ONEDRIVE_PERSONAL, personal),
            (DROPBOX, dropbox),
            (ICLOUD, icloud),
        ]
    );
}

#[test]
fn linux_reads_the_onedrive_and_dropbox_config_and_has_no_icloud() {
    let pc = Fake::new("cloud-linux");
    let onedrive = pc.dir("cloud/one");
    let team = pc.dir("Dropbox (Contoso)");
    pc.file(
        ".config/onedrive/config",
        "# sync_dir = \"~/no\"\nsync_dir = \"~/cloud/one\"\n",
    );
    let info = serde_json::json!({ "business": { "path": team } });
    pc.file(".dropbox/info.json", &info.to_string());
    pc.dir("iCloudDrive");
    assert_eq!(
        pc.found(Os::Linux),
        [(ONEDRIVE_PERSONAL, onedrive), (DROPBOX_BUSINESS, team)]
    );
}

#[test]
fn what_is_not_there_or_cannot_be_read_is_not_offered() {
    let mut pc = Fake::new("cloud-none");
    pc.env.insert("OneDrive", pc.home.join("gone"));
    pc.env.insert("OneDriveConsumer", PathBuf::from("relative"));
    pc.env.insert("APPDATA", pc.home.join("Roaming"));
    pc.file("Roaming/Dropbox/info.json", "{ not json");
    pc.file("Dropbox", "a file, not a folder");
    pc.file(".dropbox/info.json", r#"{"personal":{"path":"relative"}}"#);
    for os in [Os::Windows, Os::Mac, Os::Linux] {
        assert_eq!(pc.found(os), [], "{os:?}");
    }
    pc.env.clear();
    assert_eq!(pc.found(Os::Windows), [], "no home at all");
}

#[test]
fn a_leading_tilde_is_the_home_folder() {
    let home = Path::new("/h");
    let read = |text| expand_home(text, Some(home));
    assert_eq!(read("~/a b"), Some(home.join("a b")));
    assert_eq!(read("~"), Some(home.to_path_buf()));
    assert_eq!(read("~other/a"), Some(PathBuf::from("~other/a")));
    assert_eq!(read("/x"), Some(PathBuf::from("/x")));
    assert_eq!(expand_home("~/a", None), None);
}

/// Both are read before the first question is shown.
#[test]
fn a_config_file_of_an_impossible_size_is_left_alone() {
    let mut pc = Fake::new("cloud-huge");
    let dropbox = pc.dir("elsewhere/Box");
    let onedrive = pc.dir("elsewhere/One");
    pc.env.insert("LOCALAPPDATA", pc.home.join("Local"));
    let info = serde_json::json!({ "personal": { "path": dropbox } }).to_string();
    let config = format!("sync_dir = \"{}\"\n", onedrive.display());
    for (blanks, found) in [(0, 1), (300 * 1024, 0)] {
        let blanks = " ".repeat(blanks);
        pc.file("Local/Dropbox/info.json", &(info.clone() + &blanks));
        pc.file(".config/onedrive/config", &(config.clone() + &blanks));
        assert_eq!(pc.found(Os::Windows).len(), found);
        assert_eq!(pc.found(Os::Linux).len(), found);
    }
}
