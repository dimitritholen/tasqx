# Desktop app

Tasqx Desktop shows the same tasks in a window. It has no store of its own: it
talks to a running [daemon](The-Daemon.md).

[Install the CLI](Getting-Started.md) first, then keep this running in a terminal:

```console
tasqx daemon
```

Without a daemon the app shows Offline, and the address it tried.

## Get the installer

The installers are on the
[Releases page](https://github.com/dimitritholen/tasqx/releases). Each name
starts with `tasqx-desktop-` and the version. Take the one for your system:

| System | The name ends in | How to install |
|---|---|---|
| Windows (x64) | `windows-x64-setup.exe` | Open it. Installs for you alone |
| Windows (x64), for every user | `windows-x64.msi` | Open it. Asks for administrator rights |
| macOS (Apple silicon) | `macos-arm64.dmg` | Open it and drag the app to Applications |
| Debian, Ubuntu (x64) | `linux-x64.deb` | `sudo apt install ./<file>` |
| Fedora (x64) | `linux-x64.rpm` | `sudo dnf install ./<file>` |
| openSUSE (x64) | `linux-x64.rpm` | `sudo zypper install --allow-unsigned-rpm ./<file>` |
| Ubuntu 26.04 or newer (x64), without installing | `linux-x64.AppImage` | `chmod +x <file>`, then run it |

There is no build for Intel Macs, ARM Windows or ARM Linux. Releases before
v0.17.0 have no installers. On a newer release they arrive some time after the
command-line files. Use them once the "Tasqx Desktop" section of the release
notes lists them. While it says that they are not confirmed yet, take the release
before it, or come back later.

## On Linux

On Linux we started the v0.17.0 packages on Debian 12 and 13, Ubuntu 22.04,
24.04 and 26.04, Fedora 41 and 43, openSUSE Leap 16.0 and openSUSE Tumbleweed.
Other versions may work. The AppImage carries the libraries of the system it was built
on and needs glibc 2.43, so it does not start on Debian 13, Ubuntu 24.04 or
Fedora 43. Take the `.deb` or `.rpm` there. If it stops with a FUSE error, start
it with `APPIMAGE_EXTRACT_AND_RUN=1 ./<file>`; it then unpacks itself first.

## The first start

Nobody has signed these files, so your system warns about them:

- **Windows** (SmartScreen) says "Windows protected your PC". Choose
  **More info**, then **Run anyway**. On a PC your employer manages, that choice
  can be missing.
- **macOS** (Gatekeeper) refuses the first start, because Apple has not checked
  the app. Close that message, open System Settings, Privacy & Security, scroll
  down and choose **Open Anyway**. macOS may ask once more, and for your
  password. You do this once per version.

Each file has a `.sha256` beside it. As with the CLI, it shows that the download
is whole, not who built it.

## Updates

The app never updates itself. Settings has **Check for a newer release**, off
until you turn it on, which links the release page. To update, install the new
file over the old one.
