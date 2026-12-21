# Install tasqx

tasqx is a single static binary with no runtime and no dynamic linking. Install
it with a package manager, an installer script, or build it from source.

## With a package manager

Updates then come from `brew upgrade tasqx` / `scoop update tasqx`, and brew
switches Tab completion on by itself. macOS and x86-64 Linux, with Homebrew
(the formula has no ARM Linux build, so on 64-bit ARM Linux use the installer
script below):

```console
brew install dimitritholen/tasqx/tasqx
```

Naming the formula in full taps the repository and trusts that one formula,
which Homebrew 6 requires of every third-party tap. If you tapped it with
`brew tap dimitritholen/tasqx` and want to install by the short name, trust it
first:

```console
brew trust --formula dimitritholen/tasqx/tasqx
```

Windows, with Scoop:

```console
scoop bucket add tasqx https://github.com/dimitritholen/scoop-tasqx
scoop install tasqx
```

## With the installer script

macOS, x86-64 Linux and 64-bit ARM Linux (`aarch64`):

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh
```

Windows (the first statement makes older PowerShell able to download at all):

```console
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; irm https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.ps1 | iex
```

Prebuilt archives for Linux, macOS and Windows are also on the project's GitHub
Releases page.

## Or build from source

```console
git clone https://github.com/dimitritholen/tasqx.git
cd tasqx
cargo install --path crates/tasqx-cli --force
```

Requires Rust 1.95 or newer. On Windows the MSVC toolchain is discovered
automatically — you do not need it on your PATH.

## The sync connectors

Each release archive, the Homebrew formula and the Scoop manifest also carry
`tasqx-remote-dir` and `tasqx-remote-r2`, the connectors [Syncing Between
Machines](Syncing-Between-Machines.md) uses. `brew install` and `scoop install`
put both on PATH for you; the curl/`irm` installers above only place `tasqx`
itself, so a connector from the archive needs copying onto PATH by hand, or
building it from source:
`cargo install --path crates/tasqx-remote-dir` and
`cargo install --path crates/tasqx-remote-r2`.

## Install fine print

Both installer scripts pick the newest release, resolve your target triple,
verify the archive against its published checksum, and put files only in the
install directory: `~/.local/bin`, or `%LOCALAPPDATA%\Programs\tasqx\bin` on
Windows. The Windows installer also adds that one directory to your user PATH,
a setting outside it, and `-Uninstall` takes it back out. Neither touches a
shell startup file unless you ask.

A pipe passes no arguments, so flags need the longer form:

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh -s -- --dry-run
```

```console
&([scriptblock]::Create((irm https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.ps1))) -DryRun
```

The rest are `--uninstall`/`-Uninstall` (which also takes out the completion
block an older tasqx added to your shell's startup file) and `--help`/`-Help`; every switch also has an environment variable
(`TASQX_UNINSTALL`, `TASQX_DRY_RUN`, …), `TASQX_VERSION` pins a tag, and
`TASQX_INSTALL` moves the destination.

Honesty about what that buys you:

- **The checksum is integrity, not provenance.** It catches a truncated
  transfer or a corrupt CDN object; it is served from the same host as the
  archive, so it proves nothing about who built it. Nothing here is signed.
- **The binaries are unsigned.** On macOS the curl route goes *around*
  Gatekeeper rather than passing it — that is why the install just works.
- **The Linux build links your system glibc** (SQLite is bundled; there is no
  other runtime). The floor is whatever GitHub's current `ubuntu-latest`
  provides. There is no musl build — an older distro builds from source.

All of it applies to the package-manager routes too: the Homebrew formula and
the Scoop manifest are generated per release from the same published checksums
and point at the same unsigned archives.

## The desktop app

Tasqx Desktop shows the same tasks in a window. It needs the CLI from this page.
[Desktop app](Desktop-App.md) has the installer for each system, and how to get
past the warning about an unsigned file.
