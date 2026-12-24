# Packaging

Packaging is how a release of Gluono is built and installed. A release is a
set of files on GitHub Releases: one package per system, two install
scripts and `SHA256SUMS`. The scripts under `packaging/build/` make the
packages, `packaging/install/` holds the install scripts, and
`.github/workflows/release.yml` runs both.

## The Linux systems

The Linux systems Gluono supports form tiers. A tier is set by what the
window needs and by the service manager.

| Tier | Systems | Package | What works |
| --- | --- | --- | --- |
| Supported, tested at every release | x86_64 desktops with systemd: Ubuntu 22.04 and newer, Debian 12 and newer, the current Fedora | deb, rpm | The window, the tray, the service started at login |
| Supported, no window | Any distribution with systemd, x86_64 and aarch64 | tar | The command line, the service started at login |
| Works, no start at login | A system with no systemd: Alpine, a container, an old WSL | tar | The command line and the service. The install starts the service once, and after a restart the person runs `gluono serve`. |
| Not supported | A desktop older than Ubuntu 22.04 or Debian 12, and the RHEL family's desktops | none | |

| Rule | Reason |
| --- | --- |
| The floor of the window is WebKitGTK 4.1. It arrives with Ubuntu 22.04 and Debian 12. | The window links WebKitGTK 4.1, and an older system has 4.0 alone. |
| The RHEL family takes the tar. | Rocky Linux 9 has no WebKitGTK 4.1, EPEL and CRB included. AlmaLinux 10 has it in EPEL alone, beside the AppIndicator library. With EPEL and CRB on, the rpm installs there and its libraries resolve (2026-12-24). |
| A system with no systemd is a tier of its own, whatever its age. | The large distributions moved to systemd by 2015. A system without it is a choice, as Alpine's, or a container. |
| macOS and Windows have no tier. | launchd and the Task Scheduler are part of every release of the system. |
| On Linux the service runs while the account has a session. Gluono never runs `loginctl enable-linger`, and the install script names no such step. | A service that outlives every session of its account opens the question of who uses it (iffi, 2026-12-24). With systemd 249 and 259 and `KillUserProcesses=no`, the user manager stops within 20 s after the last process of the last session ends. A process left behind, as in tmux, keeps it running. |

## The files of a release

Every name holds the version of `[workspace.package]` in the workspace's
`Cargo.toml`, the one place it is written. `packaging/build/release_version.sh`
prints it, and `gluono --version` reads the same field at compile time.

| File | Holds | For |
| --- | --- | --- |
| `gluono_<version>_linux_x86_64.deb` | `gluono_gui`, `gluono`, the desktop entry, the icon | Debian and Ubuntu with a desktop |
| `gluono_<version>_linux_x86_64.rpm` | the same | Fedora with a desktop |
| `gluono_<version>_linux_x86_64.tar.gz`, `gluono_<version>_linux_aarch64.tar.gz` | `gluono` alone, linked statically against musl | a Linux machine with no desktop, any distribution |
| `gluono_<version>_macos_universal.dmg` | `Gluono.app`, with `gluono_gui` and `gluono` in `Contents/MacOS`, each for Apple silicon and Intel | macOS |
| `gluono_<version>_windows_x86_64_setup.exe` | an NSIS installer of `gluono_gui.exe` and `gluono.exe` with a Start menu entry | Windows |
| `install.sh`, `install.ps1` | the install scripts | |
| `SHA256SUMS` | one line `<sha256>  <name>` for every other file | |

## How each package is built

The window's packages come from Tauri's bundler, the command line
`tauri-cli` at the version `packaging/build/tauri_cli.sh` pins. Its
settings are `packaging/build/tauri_bundle.json`, merged over
`gluono/gui/tauri.conf.json` with `--config` at a package build alone. A plain
`cargo build` of `gluono_gui` then builds without `gluono` beside it.

| Package | Built on | Script |
| --- | --- | --- |
| deb, rpm | Ubuntu 22.04 in a container of `linux.Dockerfile` | `build_linux.sh` |
| tar | `rust:<version>-alpine` in a container, on an x86_64 and an aarch64 machine | `build_static.sh` |
| dmg | macOS, both architectures joined with `lipo` | `build_macos.sh` |
| setup.exe | Windows, with the MSVC tools | `build_windows.sh` |
| `SHA256SUMS` | any, over the packages and the two scripts | `build_checksums.sh` |

| Rule | Reason |
| --- | --- |
| `gluono` is built first and placed as Tauri's external binary `gluono/gui/binaries/gluono-<target>`. The bundler puts it beside `gluono_gui`: `/usr/bin` on Linux, `Contents/MacOS` on macOS, the install folder on Windows. | `gluono gui` and `gluono_gui` start each other from their own folder ([window_program.md](window_program.md)). |
| The Linux desktop packages are built on Ubuntu 22.04. | A program linked against a newer glibc does not start on an older one, and 22.04 is the oldest system Gluono supports. |
| The tar's `gluono` is linked statically against musl. | It starts on any distribution, Alpine among them. |
| Every release build passes `--remap-path-prefix` for the checkout and `CARGO_HOME`. | The source paths of the dependencies otherwise stay in the program and name the build machine's folders. |
| The macOS programs and `Gluono.app` are signed ad hoc (`signingIdentity` `-`), with no certificate. | Apple silicon refuses to start native code with no signature at all. |
| The deb and the rpm depend on `git`, `git-lfs`, the web view and the AppIndicator library. | The package manager installs them in the same transaction as Gluono, under the one `sudo`. |
| The Windows installer runs for the account alone (`installMode` `currentUser`), with no administrator rights. Its hooks, `windows_hooks.nsh`, stop `gluono_gui.exe`, then `gluono.exe`, when they run from the install folder, and look again until neither runs, before they replace or delete them. They find them through `Win32_Process`. `install.ps1` stops them the same way before it starts the installer. | Windows refuses to replace a running program's file, and the silent installer then keeps the old file and exits 0 (2026-12-24, once in four upgrades in the VM). The installer is a 32-bit process, and `Get-Process` in it returns no path for a 64-bit process. |
| The packages take the icon from `images/icons/` and from nowhere else, by the rule of its [README](../../../images/icons/README.md). `icons.sh` scales the sizes from 32 px up out of `gluono_1024.png` into `gluono/gui/icons/`, gitignored, with `cargo tauri icon` of the pinned `tauri-cli`. | One tool on the three build machines, and one file to replace. |
| The licence is `license` of `[workspace.package]`, MIT, and the bundler writes it into the rpm's field. `LICENSE` goes to `/usr/share/doc/gluono/copyright` in the deb, `/usr/share/licenses/gluono/LICENSE` in the rpm, `Gluono.app/Contents/Resources/LICENSE` on macOS, and the install folder on Windows. | One field names the licence, and each format's own place holds its text. Tauri's `licenseFile` adds a page to agree to in the Windows installer and an agreement to the disk image, which stops `hdiutil attach` in a script. |

The icon sizes of each package, named in `icon` of `tauri_bundle.json`
and of `tauri_bundle_macos.json`:

| Package | Sizes | From |
| --- | --- | --- |
| deb, rpm | 16, 32, 48, 64, 128, 256 and 512 px in the hicolor folders | `gluono_16.png`, `gluono/gui/icons/`, and `gluono.png` for 512 |
| dmg | the icns entries 16, 32, 128, 256 and 512, and 32, 128, 256 and 512 at twice the size | `gluono_16.png`, `gluono/gui/icons/`, `gluono.png` for 512, and `gluono_1024.png` unchanged for 512 at twice the size |
| setup.exe | the program, the installer and the uninstaller | `gluono.ico` |

The first PNG of each list is `gluono.png`: Tauri embeds the first PNG
as the window's and the tray's icon on Linux and macOS.

## The install scripts

`install.sh` runs on Linux and macOS under `sh`, `install.ps1` on Windows
under PowerShell. Each is one command a person pastes:

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh
```

```powershell
irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
```

Options follow `sh -s --` for the first, and the script runs as a script
block for the second:

```powershell
& ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
```

| Variable or option | Effect |
| --- | --- |
| `GLUONO_VERSION` | The release to install, such as `0.1.0` or `v0.1.0`. The latest release when unset. |
| `GLUONO_ASSET_DIR` | A directory that holds `SHA256SUMS` and the packages. The script reads them from there and downloads nothing. |
| `--headless` | `install.sh` alone: the tar on a Linux machine with a desktop. |
| `--yes` | Passed to `gluono install` and `gluono uninstall`, and answers the uninstall's question. |
| `--uninstall` | `gluono uninstall --dry-run`, one question, `gluono uninstall --yes`, then the package's removal. |

An install runs in this order:

1. The script reads the system and the architecture. A system or an architecture with no package is refused in one line, before anything is downloaded.
1. On Linux it reads whether a desktop exists. `DISPLAY`, `WAYLAND_DISPLAY` or `XDG_CURRENT_DESKTOP` is set, or `/usr/share/xsessions` or `/usr/share/wayland-sessions` holds a session file.
1. It picks the package. On an x86_64 Linux with a desktop, `ID` or `ID_LIKE` of `/etc/os-release` naming `debian` or `ubuntu` takes the deb. `ID` `fedora` takes the rpm. Any other Linux takes the tar, macOS the dmg, and Windows the installer.
1. With no `--yes` and no terminal, it stops in one line that names `--yes`.
1. For the deb, the rpm and the dmg it runs `sudo -v` once, and keeps the ticket fresh while it runs.
1. It downloads `SHA256SUMS` and the one package, and stops when the package's sha256 differs from its line.
1. It installs the package, then runs `gluono install` on the terminal, or with `--yes`.
1. When the service ran before the install, `install.sh` restarts it: `systemctl --user restart` or `launchctl kickstart -k`. On Linux with no service manager, it stops the account's `gluono serve` of the installed program before the package, and `gluono install` starts the new one. On Windows `install.ps1` stops the `gluono.exe` and `gluono_gui.exe` of the install folder before the installer runs, checks that the installed `gluono.exe --version` names the installer's version, and stops with one line when it does not. `gluono install` starts the new service.

| Rule | Reason |
| --- | --- |
| `gluono install` reads its answer from `/dev/tty` under `install.sh`. | Under `curl ... \| sh`, standard input is the script itself. |
| A package with a changed byte stops the script before it installs anything. | The package comes over the network and runs with administrator rights. |
| A deb install whose output names stale package lists runs `apt-get update` once, then the install again. | A machine whose lists are old, or a container with none, finds no version of `git-lfs`. |
| After the deb or the rpm, `git` and `git-lfs` are marked as installed by the person: `apt-mark manual`, `dnf mark user`. | dnf removes a package's dependencies with the package, and `apt-get autoremove` removes them later. git stays after an uninstall, as `gluono uninstall` leaves it. |
| The uninstall removes the package when `gluono uninstall` exits non-zero. | The person asked for the removal, and `gluono uninstall` has printed what it could not undo. |
| `install.ps1` adds the install folder to the account's `Path`, and its uninstall removes it. | `gluono` then runs from any new terminal. |

## What an install writes

| System | Package | Writes | Administrator |
| --- | --- | --- | --- |
| Debian, Ubuntu | deb, through `apt-get install` | `/usr/bin/gluono`, `/usr/bin/gluono_gui`, `/usr/share/applications/Gluono.desktop`, `/usr/share/icons/hicolor/<size>/apps/gluono_gui.png` for each size of the icon table, `/usr/lib/Gluono/`, and the dependencies | `sudo`, once |
| Fedora | rpm, through `dnf install` | the same | `sudo`, once |
| any Linux | tar | `~/.local/bin/gluono` | none |
| macOS | dmg | `/Applications/Gluono.app`, and the link `/usr/local/bin/gluono` to `Gluono.app/Contents/MacOS/gluono` | `sudo`, once |
| Windows | setup.exe `/S` | `%LOCALAPPDATA%\Gluono\gluono_gui.exe`, `gluono.exe`, `uninstall.exe`, the Start menu entry and the desktop shortcut `Gluono`, the key `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Gluono`, the folder in the account's `Path` | none |

`gluono install` then writes what [files.md](files.md),
[git_setup.md](git_setup.md) and [window_program.md](window_program.md)
name: `config.json`, `secrets.json`, `gluono.gitconfig`, the include, and
the service's registration. On macOS the program's path in the
registration and in git's helper is the link `/usr/local/bin/gluono`.
`gluono gui` resolves the link to find `gluono_gui` in `Gluono.app`.

| Rule | Reason |
| --- | --- |
| The deb, the rpm and the dmg are installed once per machine, and each further account runs `gluono install`, with no administrator. The tar and the Windows installer install for one account, and each account runs the install script. | `gluono install` writes the account's own files alone. Each account's service takes its own port, and its `gluono.gitconfig` rewrites 23245 to it ([git_setup.md](git_setup.md)). In a container with the deb installed by one account, a second account with no `sudo` ran `gluono install`, and its service answered on 23247 (2026-12-23). |

## What an uninstall leaves

`--uninstall` removes everything the package wrote, and what `gluono
uninstall` removes: the include, `gluono.gitconfig` and the registration.
It leaves:

- `config.json` and `secrets.json` in the configuration root.
- The state root with the service's log, and the cache root with the window's web view data in `webview/`.
- `git`, `git-lfs` and every other dependency the package manager installed.
- On Windows, `%LOCALAPPDATA%\Gluono` itself, which holds the state and the cache roots.

A package removed by hand, with `apt-get remove` or the Windows list of
programs, leaves git setup and the registration in place. They point at a
program that no longer exists.

## The workflow

`.github/workflows/release.yml` has two paths:

| Path | Trigger | Runs |
| --- | --- | --- |
| Manual | `workflow_dispatch` on any branch | every build, `SHA256SUMS`, and `packaging/ci/install_check.sh` on macOS and `install_check.ps1` on Windows. The files are the run's artifacts for 7 days. |
| Tag | a pushed tag `v<version>` | the same, then the job `publish`. It checks the tag against the version of `Cargo.toml`. `gh release create` then publishes every file, with the annotated tag's message as the notes. |

| Rule | Reason |
| --- | --- |
| The workflow starts on `workflow_dispatch` and on a tag alone. The job `publish` runs only when `github.event_name` is `push` and the ref is a tag `v*`. | A branch push and a manual run never publish. |
| `publish` alone has `contents: write`. | Every build job reads the repository and nothing more. |
| `publish` needs `install_check`. | A release whose install scripts fail on Windows or macOS is never published. |
| A workflow's `name` is its file's name, lower case with under_score: `release.yml` is `release`. A job's `name` is lower case, and a proper noun keeps its capital: `macOS disk image`. A step's name is a sentence. | The name in the Actions list is the file a person opens. |

## Where each part is checked

| Part | Check |
| --- | --- |
| Each package on a fresh Linux | `packaging/lab/package_check.sh`: Ubuntu 22.04 and 26.04 with the deb, Fedora with the rpm, Ubuntu 22.04 and Alpine with the tar. A changed byte refused, install, a push and a clone, an upgrade over itself, uninstall, the files left. |
| Two machines with installed programs | `packaging/lab/service_check.sh <NNN> <old\|new> <release directory>`: the service suite against what `install.sh` installed. |
| macOS and Windows | `install_check.sh` and `install_check.ps1` in the manual run of `release.yml`. |
| The tar on both architectures | `release.yml` starts the program on Ubuntu 22.04 and Alpine. |
