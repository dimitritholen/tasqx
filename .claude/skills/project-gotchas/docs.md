# Documentation

## The guide link test skips maintainer docs and heading anchors
- Symptom: The test passes even when a link in `docs/maintainers/` or a heading fragment in a guide is broken.
- Cause: It scans only `docs/guides/*.md`, skips `#fragment` links and strips fragments before checking that each relative path exists.
- Fix: Resolve each changed relative path from the linking file's directory and check that the target exists. For each fragment, including same-page links, compare it with the heading permalink on the target page rendered by GitHub.
- Source: `crates/tasqx-cli/tests/readme.rs:712–753`, `every_guide_links_files_that_exist_and_names_tools_that_exist`, verified at `f4a6d49b` on 2026-12-19.

## A rebase can bring back the old text of a rule in `DESIGN.md`
- Symptom: after a clean local rebase or cherry-pick, a rule that a branch rewrote stands there twice, once old and once new. No test reports it.
- Cause: `DESIGN.md` and `CHANGELOG.md` merge with `union` (D315), which keeps the lines of both sides when one side changed text that the other side changed too.
- Fix: after a rebase over a commit that touches the same decision, read that decision again, or run `sed -n '/^### D393/,/^### /p' DESIGN.md | sort | uniq -d`. `git --attr-source=<empty tree> rebase` gives an ordinary conflict instead, but writes CRLF into files that `.gitattributes` keeps at LF: check those out again.
- Source: task #745, 2026-12-29.
