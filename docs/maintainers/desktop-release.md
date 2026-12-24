# Building and signing Tasqx Desktop

Tasqx Desktop (`apps/tasqx-desktop`) ships **unsigned** for now
(D230). CI builds the unsigned bundles for macOS, Windows and Linux; signing is a
step a maintainer adds later with their own identities. This page covers both:
building a bundle yourself from a clean clone, and the signing inputs the build
reads when you have them.

## Installers on a release

A `v*` tag starts two workflows (D334). `release.yml` publishes the release with
the command-line files. `.github/workflows/desktop.yml` reads which commit the
tag names, once, builds and checks that commit on all three systems, and then:

1. **name and hash the installers** gives the bundles their release names and
   writes a `.sha256` beside each. It runs on every run that builds, so a pull
   request rehearses it; the result is the artifact `tasqx-desktop-installers`.
2. **attach the installers to the release** waits until `release.yml` has
   published, uploads the files and changes the "Tasqx Desktop" section of the
   notes. It is the one job whose token can write.

Both run `scripts/desktop-installers.sh`, which holds the list of files:

- `tasqx-desktop-<tag>-windows-x64-setup.exe` and `…-windows-x64.msi`
- `tasqx-desktop-<tag>-macos-arm64.dmg`
- `tasqx-desktop-<tag>-linux-x64.AppImage`, `.deb` and `.rpm`

**What you can rely on.** The job writes that the installers are ready only
right after it read that all six, with their checksums, are on the release and
match what was built, that the tag still names their commit, and that the notes
are as it found them. Before the first file changes, the notes say that the
installers are not confirmed yet. A run that fails or is cancelled can leave some files behind, under
those notes. The CLI's release goes out in every case. The section sits between
two HTML comments in the notes: edit around them, not between them.

**Do not edit a release while its Desktop run is going**, neither the notes nor
the files. GitHub cannot refuse a write because something changed a second
earlier, so your edit and the job's can overwrite each other. Edit after the run.

To repair a release, look at the Desktop run:

- **Only the attach job failed**: re-run that job. It uploads what is missing or
  wrong and leaves the rest. The built files are kept for seven days.
- **Anything else, or an older release**: run the workflow on `main` for the
  tag. v0.17.0 is the oldest one it can build. The files are built again, so
  they get other checksums than the ones they replace.

  ```console
  gh workflow run desktop.yml --ref main -f tag=v1.2.3
  ```

  Without `-f tag=…` a manual run builds, checks and names the installers and
  keeps them as artifacts. It publishes nothing, also when you start it on a tag. With a tag, on any other branch than `main`, it stops at
  once. One run per tag works at a time and one waits; a third replaces the one
  that waits.

**Never move a version tag.** The attach job checks that the tag still names the
commit it built, before the upload and again before the notes say ready, but
nothing can check it after that. When a tag is wrong, make a new version.

**Not covered.** `macos-latest` is Apple silicon, so there is no Intel Mac file.
Building with `--target universal-apple-darwin` would give one `.dmg` for both.
It costs a second compile of the app on the macOS runner and about twice the
download, and nothing on that runner proves that the Intel half starts. CI
installs and starts the `.msi`, the `setup.exe`, the `.dmg` and the `.deb`. The
`.AppImage` and `.rpm` are built and not started. The AppImage carries the
libraries of the runner, so it needs the glibc of `ubuntu-latest` or newer; when
that image moves, the system the guide and the notes name moves with it. Turning
on GitHub's immutable releases would stop the attach job, because a published
release then takes no more files.

## Getting the CI bundles

Every run of the **Desktop** workflow that builds uploads one artifact per
runner, with the bundles as Tauri names them: `tasqx-desktop-macos-latest`, `tasqx-desktop-windows-latest` and
`tasqx-desktop-ubuntu-latest`. It builds on pull requests and pushes to `main`
that touch `apps/tasqx-desktop`, `crates/tasqx-core`, `crates/tasqx-cli`,
`crates/tasqx-remote-dir`, a desktop script or the workflow, on every `v*` tag, and on demand:

```console
gh workflow run desktop.yml --ref main
gh run download <run-id> --dir desktop-bundles
```

Its three jobs, `desktop (ubuntu-latest)`, `desktop (windows-latest)` and
`desktop (macos-latest)`, are required checks on `main` (DESIGN.md D280). So the
workflow starts on every pull request: when the pull request touches none of
those paths, each job skips all its steps and passes in seconds, and nothing is
built or uploaded.

## Building locally

Every platform needs Node 22 with npm and stable Rust (`rustup`). Then, from the
repository root:

```console
cd apps/tasqx-desktop
npm ci
cd ../..
scripts/desktop-bundle.sh
```

`scripts/desktop-bundle.sh` is the same command CI runs. With no signing
variables set it builds unsigned and prints one `off` line per signing input.
Arguments after it go to `tauri build`, for example `--bundles dmg`. The
bundles land under `apps/tasqx-desktop/src-tauri/target/release/bundle/`.

### macOS

Prerequisite: the Xcode command line tools (`xcode-select --install`).

Output: `macos/Tasqx Desktop.app` and `dmg/Tasqx Desktop_<version>_<arch>.dmg`.

The unsigned bundle is ad-hoc signed (`bundle.macOS.signingIdentity` is `"-"`
in `tauri.conf.json`), so `codesign --verify --deep --strict` passes and the app
is sealed, but it has no Developer ID and Gatekeeper still refuses a copy that
came through a browser. Use **Open Anyway** under System Settings, Privacy &
Security, or clear the quarantine attribute on a build you trust:

```console
xattr -dr com.apple.quarantine "/Applications/Tasqx Desktop.app"
```

### Windows

Prerequisites: the Visual Studio C++ build tools (the "Desktop development with
C++" workload) and WebView2, which Windows 10 and 11 already have. Run the script
from Git Bash.

Output: an `.msi` under `msi/` and a `-setup.exe` under `nsis/`.

SmartScreen stops an unsigned installer: choose **More info**, then **Run
anyway**.

### Linux

Prerequisites (Debian/Ubuntu names, the same list CI installs):

```console
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Output: `deb/*.deb`, `rpm/*.rpm` and `appimage/*.AppImage`.

## Signing

The build signs each platform for which it finds an identity, and leaves the
rest unsigned. The inputs are environment variables locally and repository
secrets in CI; in a run for a tag, `desktop.yml` passes the secrets of the same
names through, and in any other it passes none. A tag run with no secrets set still
passes and uploads unsigned bundles.

| Variable / secret | What it holds |
|---|---|
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: <name> (<team id>)` |
| `APPLE_CERTIFICATE` | the Developer ID certificate and key as a `.p12`, base64-encoded (CI only; locally the identity is in your keychain) |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12` export password |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | notarization: your Apple ID, an app-specific password for it, your team id |
| `WINDOWS_CERTIFICATE` | the Authenticode certificate as a `.pfx`, base64-encoded (CI secret) |
| `WINDOWS_CERTIFICATE_PASSWORD` | the `.pfx` password (CI secret) |
| `WINDOWS_CERTIFICATE_THUMBPRINT` | locally: the thumbprint of that certificate in your user store (CI derives it) |

### macOS: sign and notarize

1. In the Apple Developer account, create a **Developer ID Application**
   certificate and install it in your login keychain.
2. Find the identity string: `security find-identity -v -p codesigning`.
3. Create an app-specific password at appleid.apple.com.
4. Build:

   ```console
   APPLE_SIGNING_IDENTITY="Developer ID Application: Jane Doe (ABCDE12345)" \
   APPLE_ID=jane@example.com APPLE_PASSWORD=<app-specific password> \
   APPLE_TEAM_ID=ABCDE12345 \
   scripts/desktop-bundle.sh
   ```

   Tauri signs the app, submits it to Apple's notary service, waits and staples
   the ticket.
5. Check it: `codesign --verify --deep --strict --verbose=2 "<bundle>/macos/Tasqx
   Desktop.app"` and `spctl -a -vv "<…>/Tasqx Desktop.app"`, which should say
   `source=Notarized Developer ID`.

For CI, export the certificate from Keychain Access as a `.p12`, then store
`base64 -i cert.p12` as `APPLE_CERTIFICATE` and its password as
`APPLE_CERTIFICATE_PASSWORD`, beside the four values above. Tauri imports the
`.p12` into a throwaway keychain itself.

### Windows: Authenticode

1. Import your `.pfx` into the current user's certificate store:
   `Import-PfxCertificate -FilePath cert.pfx -CertStoreLocation Cert:\CurrentUser\My -Password (Read-Host -AsSecureString)`
   prints its thumbprint.
2. Build from Git Bash:
   `WINDOWS_CERTIFICATE_THUMBPRINT=<thumbprint> scripts/desktop-bundle.sh`.
   It signs with SHA-256 and timestamps through DigiCert's server; set
   `WINDOWS_TIMESTAMP_URL` to use your CA's.
3. Check it: `Get-AuthenticodeSignature "<…>\msi\*.msi"` should say `Valid`.

For CI, store `[Convert]::ToBase64String([IO.File]::ReadAllBytes("cert.pfx"))`
as `WINDOWS_CERTIFICATE` and the password as `WINDOWS_CERTIFICATE_PASSWORD`. The
workflow imports it on the Windows runner and passes the thumbprint on.

### No updater keypair

The app has no updater and needs no updater key: it never downloads or
installs anything itself (D10). With **Check for a newer release** switched on
in Settings, it asks the GitHub releases API once at start-up and, when the
latest tag is newer than its own version, shows a notice linking the release
page. The check is off by default.

## Release checks

`scripts/desktop-release-check.sh` runs after a bundle build, locally or as the
workflow's last step. It checks that the workspace, the app and a tag agree on
one version; that this host's bundles exist and carry it (and on macOS that the
`.app` is sealed); runs the release smoke suite in
`apps/tasqx-desktop/src/test/integration`, which walks the app against a real
daemon on a disposable store; and then installs the bundle the way a user
would, launches it against a scratch daemon, checks that it connects, quits it,
uninstalls it and checks nothing is left behind. Data the launch creates under
your home directory is removed only if it was not there before, so your own
install is never touched. `--no-suite` skips the suite and `--no-launch` the
install step.

The install step differs per platform: macOS mounts the `.dmg` and copies the
app into a scratch directory; Linux installs the `.deb` with `sudo dpkg` and
launches under `Xvfb`; Windows installs the `.msi` with `msiexec`. On Windows
the connection is checked by the suite only, because a named pipe has no
`lsof` view.

`scripts/desktop-setup-check.sh` does the same for the Windows `setup.exe`:
install, start, uninstall, nothing left. Started means that the app's page
dialled the daemon's address. It installs for the current user, and refuses to
run where the app is already installed. `--start-only <tasqx-desktop.exe>` does
the start alone and installs nothing.

It uninstalls only when no process of the app or of its WebView2 runs any more,
and a failure lists the files, the registry entry and the processes that are
left. It starts a copy of `uninstall.exe` instead of the file itself. The
original starts such a copy too, but on a busy machine it can still be exiting
when the copy tries, once, to delete it, and then `uninstall.exe` stays behind
without an error.

## End-to-end tests

`apps/tasqx-desktop/e2e` drives the built frontend in Chromium with Playwright
against a real daemon (D304). Each spec file starts its own `tasqx daemon` on a
scratch store and socket, and its own `vite preview` of a fresh production
build bridged to that daemon only, so files run in parallel and never see each
other's data or your store. Seed data goes in through the CLI with
`--no-daemon` against the same scratch store, and tests read the result back
the same way.

```console
cargo build -p tasqx-cli -p tasqx-remote-dir
cd apps/tasqx-desktop
npx playwright install chromium   # once
npm run e2e
```

Selectors are roles, accessible names, labels and `data-testid`, never class
names or layout, so a restyle does not break a test. A test that fails on a
real bug is written for the behaviour the app should have. It first proves
its setup is healthy, then calls `test.fail(true, 'task #<id>: …')` just
before the assertion the bug breaks, so a broken setup still fails the run.
When the bug is fixed the test passes unexpectedly, which fails the run, and
the marker comes off. The suite runs without retries: a test that needs one is a
flake to fix. A failed CI run uploads its traces as the
`e2e-traces-<os>` artifact; open one with `npx playwright show-trace`.

`e2e/tauri` is a smoke test of the real app: tauri-driver launches the release
binary against a scratch daemon and checks that it goes live and shows the
daemon's task. On Windows it also closes the window: with nothing typed, over
typed text, and while the page hangs. It also gives the window its smallest
size and checks that the rail and the key strip cut nothing. The other checks run on Windows and Linux
only. tauri-driver has no macOS
backend, because WKWebView has no WebDriver, so there is no smoke on macOS and
the test skips there. To run it locally, build the binary with
`npx tauri build --no-bundle`, install `tauri-driver` with
`cargo install tauri-driver --locked`, then:

- **Windows**: put an `msedgedriver.exe` that matches the installed WebView2 on
  `PATH` (`msedgedriver-tool` downloads one), then `npm run e2e:tauri`.
- **Linux**: install `webkitgtk-webdriver` (`webkit2gtk-driver` before
  Ubuntu 26.04), then run it the way CI does, under the headless WebKitGTK
  setup of the release check:
  `WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 xvfb-run --auto-servernum --server-args='-screen 0 1280x1024x24 -nolisten tcp' dbus-run-session -- npm run e2e:tauri`.

`TASQX_DESKTOP_APP`, `TAURI_DRIVER` and `NATIVE_DRIVER` override the paths of the app,
tauri-driver and the native driver.

## Rolling back

The desktop app keeps no data of its own: tasks, memory and links live in the
tasqx store the daemon serves (D160). Going back a version is installing the
previous release's installer over the current one. Before trying a
new build on a store you care about, `tasqx export > backup.json` gives you a
copy, links included (D181), that `tasqx import backup.json` restores into a
fresh store.
