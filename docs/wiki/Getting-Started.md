# Install tasqx

tasqx is one program, called `tasqx`. You use it in a terminal. It needs nothing
else on your computer.

Pick one of the ways below. Then [check that it works](#check-that-it-works).

## With a package manager

### Homebrew

For macOS and x86-64 Linux:

```console
brew install dimitritholen/tasqx/tasqx
```

`brew upgrade tasqx` updates it later. Homebrew also turns on Tab completion.
There is no Homebrew build for 64-bit ARM Linux. Use the installer script there.

Use the full name, as above. Homebrew 6 trusts only the formula you name in full.
If you ran `brew tap dimitritholen/tasqx` before and want to use the short name,
trust the formula first:

```console
brew trust --formula dimitritholen/tasqx/tasqx
```

### Scoop

For Windows:

```console
scoop bucket add tasqx https://github.com/dimitritholen/scoop-tasqx
scoop install tasqx
```

`scoop update tasqx` updates it later.

## With the installer script

For macOS, x86-64 Linux and 64-bit ARM Linux (`aarch64`):

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh
```

For Windows, in PowerShell:

```console
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; irm https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.ps1 | iex
```

The first part of that line lets an older PowerShell use a secure connection.

Run the same line again to update. You can also download an archive for your system
from the [releases page](https://github.com/dimitritholen/tasqx/releases) and put
`tasqx` on your PATH yourself.

## Or build from source

You need Rust 1.95 or newer, from `rustup.rs`. On Windows you also need the
MSVC build tools.

```console
git clone https://github.com/dimitritholen/tasqx.git
cd tasqx
cargo install --path crates/tasqx-cli --force
```

## Check that it works

Open a **new** terminal window and ask for the version:

```console
tasqx --version
```

It prints `tasqx`, a version number and the build it came from.

If the terminal does not know `tasqx`, the folder it is in is not on your PATH. The
script installs to `~/.local/bin`, or to `%LOCALAPPDATA%\Programs\tasqx\bin` on
Windows. On macOS and Linux the script prints the line to add when this is so.

Now do your [first tasks](First-Tasks.md). It takes a few minutes.

## The desktop app

Tasqx Desktop shows the same tasks in a window. It needs the `tasqx` program from
this page. [Desktop app](Desktop-App.md) lists the installer for each system, and
says what to do when your system warns about an unsigned file.

## The sync connectors

You only need this to [use the same tasks on two
machines](Syncing-Between-Machines.md). Sync uses a second small program:
`tasqx-remote-dir` for a shared folder, or `tasqx-remote-r2` for Cloudflare R2.

- **Homebrew and Scoop** install both.
- **The installer script** installs only `tasqx`. Take the connector from the
  release archive and put it on your PATH, or build it from the source folder:

```console
cargo install --path crates/tasqx-remote-dir
cargo install --path crates/tasqx-remote-r2
```

## Install fine print

### What the scripts do

Both scripts find the newest release and download the archive for your system. They
check it against the published checksum. Then they put `tasqx` in the install folder.

The Windows script also adds that folder to your user PATH. Neither script changes
your shell's startup file.

### Options

To pass an option you need a longer line. This one only prints what would happen:

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh -s -- --dry-run
```

```console
&([scriptblock]::Create((irm https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.ps1))) -DryRun
```

| macOS, Linux | Windows | What it does |
|---|---|---|
| `--dry-run` | `-DryRun` | Prints what would happen and changes nothing |
| `--uninstall` | `-Uninstall` | Removes the program. Your tasks stay |
| `--help` | `-Help` | Lists the options |

These environment variables work too:

| Variable | What it does |
|---|---|
| `TASQX_VERSION` | Installs this release, such as `v0.17.0`, instead of the newest |
| `TASQX_INSTALL` | Installs into this folder |
| `TASQX_DRY_RUN`, `TASQX_UNINSTALL`, `TASQX_HELP` | On Windows, the same as the options |

### What the checksum does not prove

- **It does not say who built the file.** The checksum shows that the download is
  complete. It comes from the same place as the archive.
- **The programs are not signed.** This is also true for Homebrew and Scoop, which
  download the same archives.
- **Linux needs a recent glibc.** The program uses the glibc of your system, and is
  built on a current Ubuntu. On an older distribution, or one with musl, build from
  source.
