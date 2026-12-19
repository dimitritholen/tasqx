# Documentation

## The guide link test skips maintainer docs and heading anchors
- Symptom: The test passes even when a link in `docs/maintainers/` or a heading fragment in a guide is broken.
- Cause: It scans only `docs/guides/*.md`, skips `#fragment` links and strips fragments before checking that each relative path exists.
- Fix: Resolve each changed relative path from the linking file's directory and check that the target exists. For each fragment, including same-page links, compare it with the heading permalink on the target page rendered by GitHub.
- Source: `crates/tasqx-cli/tests/readme.rs:712–753`, `every_guide_links_files_that_exist_and_names_tools_that_exist`, verified at `f4a6d49b` on 2026-12-19.
