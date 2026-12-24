//! Guards for the published guide: `scripts/docs-publish.sh` and the workflow
//! that runs it (DESIGN.md D335).
//!
//! The guide asks no server for anything, and a link preview needs an address.
//! So the tags for it are in the published copy and nowhere else.

use tasqx_scratch as _;

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn the_workflow_publishes_through_the_script() {
    let yml = fs::read_to_string(root().join(".github/workflows/docs.yml")).expect("docs.yml");
    assert!(yml.contains("tasqx docs --out guide.html"));
    assert!(yml.contains("bash scripts/docs-publish.sh guide.html site https://"));
    assert!(
        yml.contains("- 'scripts/docs-publish.sh'"),
        "a change to the script publishes"
    );
}

/// The script runs on the Linux runner alone, and `bash` on Windows may be
/// another system's.
#[cfg(unix)]
mod script {
    use std::process::{Command, Output};

    use super::*;

    /// Run the script in `dir` over a guide with this text.
    fn publish(dir: &Path, guide: &str) -> Output {
        fs::write(dir.join("guide.html"), guide).expect("the guide is written");
        let script = root().join("scripts/docs-publish.sh");
        Command::new("bash")
            .arg(script)
            .args(["guide.html", "site", "https://example.dev/tasqx/"])
            .current_dir(dir)
            .output()
            .expect("bash runs")
    }

    #[test]
    fn the_published_copy_gets_the_preview_and_nothing_else_changes() {
        let dir = tempfile::tempdir().expect("a scratch dir");
        let guide = "<head>\n<title>a & b</title>\n</head>\n<body>\\n</body>\n";
        let out = publish(dir.path(), guide);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let site = dir.path().join("site");
        let html = fs::read_to_string(site.join("index.html")).expect("a page");
        let (added, kept): (Vec<&str>, Vec<&str>) =
            html.lines().partition(|l| l.starts_with("<meta "));
        assert_eq!(kept, guide.lines().collect::<Vec<_>>());
        let image =
            "<meta property=\"og:image\" content=\"https://example.dev/tasqx/social-preview.png\">";
        assert!(added.contains(&image), "{added:?}");
        assert!(site.join(".nojekyll").exists());
    }

    /// The size the tags name is the one in the PNG's own header.
    #[test]
    fn the_picture_is_published_with_its_real_size() {
        let dir = tempfile::tempdir().expect("a scratch dir");
        assert!(publish(dir.path(), "</head>\n").status.success());
        let site = dir.path().join("site");
        let html = fs::read_to_string(site.join("index.html")).expect("a page");
        let picture = fs::read(site.join("social-preview.png")).expect("a picture");
        let number =
            |at: usize| u32::from_be_bytes(picture[at..at + 4].try_into().expect("4 bytes"));
        for (side, at) in [("width", 16), ("height", 20)] {
            let tag = format!("og:image:{side}\" content=\"{}\"", number(at));
            assert!(html.contains(&tag), "no {tag} in {html}");
        }
    }

    #[test]
    fn a_file_that_is_no_guide_is_refused() {
        let dir = tempfile::tempdir().expect("a scratch dir");
        let out = publish(dir.path(), "<p>no head</p>\n");
        assert_eq!(out.status.code(), Some(1));
        assert!(!dir.path().join("site/index.html").exists());
    }
}
