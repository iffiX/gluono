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
| macOS and Windows have no tier. | launchd and the `Run` key are part of every release of the system. |
| On Linux the service runs while the account has a session. Gluono never runs `loginctl enable-linger`, and the install script names no such step. | A service that outlives every session of its account opens the question of who uses it. With systemd 249 and 259 and `KillUserProcesses=no`, the user manager stops within 20 s after the last process of the last session ends. A process left behind, as in tmux, keeps it running. |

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
| `gluono_<version>_windows_x86_64.msi` | an MSI for the whole machine of `gluono_gui.exe`, `gluono.exe` and `gluonow.exe`, with a Start menu entry | Windows |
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
| msi | Windows, with the MSVC tools and WiX 3.14.1, which the bundler downloads | `build_windows.sh` |
| `SHA256SUMS` | any, over the packages and the two scripts | `build_checksums.sh` |

| Rule | Reason |
| --- | --- |
| `gluono` is built first and placed as Tauri's external binary `gluono/gui/binaries/gluono-<target>`. The bundler puts it beside `gluono_gui`: `/usr/bin` on Linux, `Contents/MacOS` on macOS, the install folder on Windows. | `gluono gui` and `gluono_gui` start each other from their own folder ([window_program.md](../ui/window_program.md)). |
| On Windows `build_windowless.sh` links `gluono` a second time for the Windows subsystem, as `gluonow.exe`, and the MSI takes both as external binaries. No other system builds it. | One source and one `main.rs` make both programs, and the `Run` value and the window program start the service with no console ([window_program.md](../ui/window_program.md)). A second binary target would be built on every system, where it does nothing. |
| The Linux desktop packages are built on Ubuntu 22.04. | A program linked against a newer glibc does not start on an older one, and 22.04 is the oldest system Gluono supports. |
| The tar's `gluono` is linked statically against musl. | It starts on any distribution, Alpine among them. |
| A package's `gluono` and `gluono_gui` are compiled with `GLUONO_GOOGLE_CLIENT_ID` and `GLUONO_GOOGLE_CLIENT_SECRET` in the environment, the client of Google's app, which `constants.rs` reads at compile time. `build_linux.sh` and `build_static.sh` pass them into the container by their names alone. A build without them makes a program whose Google Drive storages refuse with `drive_client_missing`. | Google refuses a refresh without the client secret ([storage.md](../storage/storage.md), "The Google Drive kind"), and a file of the repository reaches every clone. A value given by name is on no command line. |
| Every release build passes `--remap-path-prefix` for the checkout and `CARGO_HOME`. | The source paths of the dependencies otherwise stay in the program and name the build machine's folders. |
| The macOS programs and `Gluono.app` are signed ad hoc (`signingIdentity` `-`), with no certificate. | Apple silicon refuses to start native code with no signature at all. |
| The MSI and the programs in it are not signed. | A release has no code-signing certificate. The install scripts download each package with no browser, so Windows shows no SmartScreen prompt, and check it against `SHA256SUMS`. |
| The deb and the rpm depend on `git`, `git-lfs`, the web view and the AppIndicator library. | The package manager installs them in the same transaction as Gluono, under the one `sudo`. |
| The deb and the rpm depend on `ca-certificates`, the package of the system's root certificates, by that name in both formats. | The service verifies GitHub and every S3 storage over HTTPS with the system's root certificates, and the window's HTTP client reads them when it is built: with none, the window exits at its start. A minimal Debian or Ubuntu has no `ca-certificates`. |
| The MSI installs for the whole machine, in `C:\Program Files\Gluono`, after one administrator confirmation. | As the deb, the rpm and the dmg: the programs once, and each account's own setup by `gluono init`. |
| The MSI comes from Tauri's `msi` target with a WiX source of Gluono's own, `windows_msi.wxs`: the bundler's `main.wxs` with no desktop shortcut, no uninstall shortcut, no launch box on the last page and no start of the window after the install, the Start menu entry in the Start menu itself, the install folder in the system `Path`, and the actions of `windows_programs.ps1` ([A running Gluono at an upgrade and a removal](#a-running-gluono-at-an-upgrade-and-a-removal)). | The bundler's template has no setting that drops the desktop shortcut. A move of `tauri-cli` compares the new bundler's `main.wxs` with the pinned one's and carries each change into `windows_msi.wxs`. |
| `AskGluonoPrograms` is a deferred action that runs as the system after `RemoveExistingProducts`, at an install, an upgrade and a removal. It sends a request to quit to every program of every account that runs from the install folder. It ends each one still running after 10 s, and looks again until none runs. After 20 rounds it fails the install. It finds the programs through `Win32_Process`. | Windows refuses to replace a running program's file, and msiexec then leaves the new file for the next restart and exits 3010. Restart Manager, which msiexec runs at `InstallValidate`, logs that it shut down every program that held a file, and the service under the login task runs on (on the runner and in the VM). |
| `build_windows.sh` writes `windows_programs.ps1`, as UTF-8 in base64, into the property `GluonoProgramsScript` of a copy of `windows_msi.wxs`. Each action decodes and runs it with the install folder and its step. | A custom action of an install runs before the install's files are in place. A script kept as a file of its own stays readable, and a test parses it. |
| The packages take the icon from `images/icons/` and from nowhere else, by the rule of its [README](../../../../images/icons/README.md). `icons.sh` scales the sizes from 32 px up out of `gluono_1024.png` into `gluono/gui/icons/`, gitignored, with `cargo tauri icon` of the pinned `tauri-cli`. | One tool on the three build machines, and one file to replace. |
| The licence is `license` of `[workspace.package]`, MIT, and the bundler writes it into the rpm's field. `LICENSE` goes to `/usr/share/doc/gluono/copyright` in the deb, `/usr/share/licenses/gluono/LICENSE` in the rpm, `Gluono.app/Contents/Resources/LICENSE` on macOS, and the install folder on Windows. | One field names the licence, and each format's own place holds its text. Tauri's `licenseFile` adds a page to agree to in the MSI and an agreement to the disk image, which stops `hdiutil attach` in a script. |

The icon sizes of each package, named in `icon` of `tauri_bundle.json`
and of `tauri_bundle_macos.json`:

| Package | Sizes | From |
| --- | --- | --- |
| deb, rpm | 16, 32, 48, 64, 128, 256 and 512 px in the hicolor folders | `gluono_16.png`, `gluono/gui/icons/`, and `gluono.png` for 512 |
| dmg | the icns entries 16, 32, 128, 256 and 512, and 32, 128, 256 and 512 at twice the size | `gluono_16.png`, `gluono/gui/icons/`, `gluono.png` for 512, and `gluono_1024.png` unchanged for 512 at twice the size |
| msi | the programs, the MSI's entry among the machine's programs, and the Start menu entry | `gluono.ico` |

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
| `--yes` | Runs `gluono init --yes` after the install, passed to `gluono deinit`, and answers the uninstall's question. |
| `--uninstall` | `gluono deinit --dry-run`, one question, `gluono deinit --yes`, then the package's removal. The removal first sends a request to quit to every account's programs ([A running Gluono at an upgrade and a removal](#a-running-gluono-at-an-upgrade-and-a-removal)). |

An install runs in this order:

1. The script reads the system and the architecture. A system or an architecture with no package is refused in one line, before anything is downloaded.
1. On Linux it reads whether a desktop exists. `DISPLAY`, `WAYLAND_DISPLAY` or `XDG_CURRENT_DESKTOP` is set, or `/usr/share/xsessions` or `/usr/share/wayland-sessions` holds a session file.
1. It picks the package. On an x86_64 Linux with a desktop, `ID` or `ID_LIKE` of `/etc/os-release` naming `debian` or `ubuntu` takes the deb. `ID` `fedora` takes the rpm. Any other Linux takes the tar, macOS the dmg, and Windows the MSI.
1. For the deb, the rpm and the dmg it runs `sudo -v` once, and keeps the ticket fresh while it runs.
1. It downloads `SHA256SUMS` and the one package, and stops when the package's sha256 differs from its line.
1. It installs the package, then runs `gluono init` with no terminal on its standard input, or `gluono init --yes` with `--yes`. With no terminal, `gluono init` asks nothing and changes nothing: an account that is set up gets its service started, whose start writes Gluono's file of an older version again, and for an account that is not, the init's one line `Git of this account does not use Gluono.` is the script's last line ([git_setup.md](git_setup.md), "Init and deinit").
1. Before the files change, every account's window and service get a request to quit. After the install each one that ran runs again, as the next section's table says. `gluono init` starts this account's new service. `install.sh` starts the service after `gluono init` in two cases. The service ran under the service manager before the install, or `gluono init` left a registration in an account that is not set up. It runs `systemctl --user start`, `systemctl --user restart` for the tar, or `launchctl kickstart`. `install.ps1` starts `gluonow.exe serve` in one case: `gluono init` left a `Run` value in an account that is not set up, and no service of the account runs. On Windows `install.ps1` checks that the installed `gluono.exe --version` names the MSI's version and stops with one line when it does not.

| Rule | Reason |
| --- | --- |
| The install asks no question about this account's git, with a terminal or without one. The person is asked where they use Gluono: by the window, and by a `gluono` command on a terminal ([git_setup.md](git_setup.md), "The init a command requires"). | A package's install can run with nobody at the keyboard, and it runs once for every account of the machine. The window and a command on a terminal have the person in front of them. |
| `--yes` sets the account up during the install. | `--yes` is the person's answer given ahead, and a machine set up by a script needs no window. |
| `gluono init` reads `/dev/null` under `install.sh`, and an empty pipe under `install.ps1`. | Under `curl ... \| sh`, standard input is the script itself, and an init with no terminal asks nothing. |
| A package with a changed byte stops the script before it installs anything. | The package comes over the network and runs with administrator rights. |
| A deb install whose output names stale package lists runs `apt-get update` once, then the install again. | A machine whose lists are old, or a container with none, finds no version of `git-lfs`. |
| After the deb or the rpm, `git` and `git-lfs` are marked as installed by the person: `apt-mark manual`, `dnf mark user`. | dnf removes a package's dependencies with the package, and `apt-get autoremove` removes them later. git stays after an uninstall, as `gluono deinit` leaves it. |
| The uninstall removes the package when `gluono deinit` exits non-zero. | The person asked for the removal, and `gluono deinit` has printed what it could not undo. |
| The uninstall runs `deinit`, or `uninstall` when the installed `gluono` has no `deinit`, as `gluono deinit --help` tells. | A Gluono older than 0.1.1 names the subcommand `uninstall`, and the script of a newer release removes it. |
| The MSI adds the install folder to the system `Path`, and its removal takes it out. `install.ps1` writes no `Path` of the account, and reads the stored `Path` again into its own window. | `gluono` runs in every account's new terminal, and in the window of the install. |
| `install.ps1` runs msiexec with `-Verb RunAs`, one confirmation, and `gluono init` as the account after it. On a standard account the confirmation asks for an administrator's name and password. | The MSI writes for the whole machine, and git setup and the service are the account's own. |
| msiexec's exit 3010 or 1641, a file left for the next restart, stops `install.ps1` with one line, as every exit but 0 does. Its log is `gluono_msiexec.log` in the account's temporary folder. | A file left for the next restart is an old program still in place. |
| When the MSI's product code is the one installed, `install.ps1` passes `REINSTALL=ALL REINSTALLMODE=amus`. | Each build has a product code of its own, and a second build replaces the first. The installed build's own MSI changes nothing unless it is told to install its files again. |
| When the version of the deb or the rpm is the one installed, `install.sh` installs its files again: `apt-get install --reinstall`, `dnf reinstall`. The tar's `gluono` and the dmg's `Gluono.app` are copied over the installed ones at every install. | A second build of a version replaces the first, as on Windows. `apt-get install` and `dnf install` of the installed version change nothing and exit 0. |

## A running Gluono at an upgrade and a removal

Before an install over an installed Gluono, or its removal, changes a
file, every Gluono program of every account gets a request to quit. Each
program still running 10 s later is ended. After an install, each service
and each window that ran starts again, as the new program, in its own
account's session. A removal starts nothing.

| | Windows | Linux, deb and rpm | Linux, tar | macOS |
| --- | --- | --- | --- | --- |
| What sends the request | The MSI's action `AskGluonoPrograms`, as the system, after `RemoveExistingProducts` and before a file of this version changes. | The package's script `linux_package_quit.sh`, as root: the deb's `preinst` and `prerm`, the rpm's `%pre`, and the rpm's `%preun` of a removal. | `install.sh`, as the account, for its own service with no service manager. | `install.sh`, as root, before it replaces `Gluono.app`. |
| The request | The word `upgrade`, or `quit` at a removal, written into the pipe `\\.\pipe\gluono_quit_<pid>` of each `gluono_gui.exe`, `gluonow.exe` and `gluono.exe` of the install folder. | `SIGTERM` to each `gluono`. Each `gluono_gui` gets `SIGUSR2` at an install and `SIGTERM` at a removal. | `SIGTERM` to the account's `gluono serve`. | As on Linux, to the programs of `Gluono.app`. |
| Who else can send it | The system, an elevated administrator and the program's own account: the pipe's default access list lets every other account read alone. | Root and the program's own account: the kernel's rule for a signal. | The same. | The same. |
| A program still running after 10 s | Ended with `TerminateProcess`, then looked for again, 20 rounds. | Ended with `SIGKILL`. Each account's systemd manager then stops `gluono.service`. | Ended with `SIGKILL`. | Ended with `SIGKILL`. Each of those accounts' agent is booted out of launchd. |
| What records the return | One scheduled task `gluono_return_<SID>` per account whose window or service ran, registered by the same action. It starts `gluono_gui.exe --return`, or `gluonow.exe serve` when no window ran, with the account's interactive token at the limited level and no time limit. | `/run/gluono`, root's alone: a file `service_<uid>` per account whose `gluono.service` ran, and a file `window_<uid>` per account whose window ran, holding that window's display variables. | The script's own variables. | The script's own variables. |
| The service again | The MSI's action `ReturnGluonoPrograms` runs as the system before `InstallFinalize`. It starts the task of each account with a desktop session. It gives each service 20 s to listen, then deletes every task. | The package's `postinst` or `%post`, `linux_package_return.sh`: `systemctl --user -M <account>@ start gluono.service` for each recorded account whose systemd manager runs. | `systemctl --user restart`. With no service manager, `gluono init` of an account that is set up, else `gluono serve` started apart from the script. | `launchctl bootstrap gui/<uid>` of each recorded account's agent. |
| The window again | The task's `gluono_gui.exe --return`, in the account's desktop session. The window starts the service, as it does at any start. | `systemd-run --user -M <account>@` of `gluono_gui --return`, with the recorded display variables. | None: the tar has no window. | `launchctl asuser <uid> sudo -u <account> open -a Gluono.app --args --return`. |
| An account with no session | No desktop session: its task is not started, and its `Run` value starts its service at its next log on. | No systemd manager: nothing starts, and the service starts at the account's next log on, or its next `gluono init`. | None: the account runs the script. | No GUI session: `launchctl` starts nothing, and the agent starts at the account's next log on. |
| A failed install | The rollback restores the old version, and `ForgetGluonoReturns` deletes the tasks. The programs asked stay ended, and nothing opens. | The programs asked stay ended, and nothing opens. The record stays in `/run/gluono` until the next install's `postinst` or `%post`, the removal or a restart. | The programs asked stay ended. | The programs asked stay ended, and nothing opens. |
| The package opened by hand | The MSI opened in Explorer runs the same actions. | The deb or the rpm in a software centre, `apt` or `dnf` runs the same scripts. | Not a package. | `Gluono.app` dragged into Applications runs no script: nothing gets a request, and nothing starts again. |
| A removal | `AskGluonoPrograms` at the step `quit` deletes every task first. `ReturnGluonoPrograms` does not run. | The `prerm` or `%preun` of a removal deletes `/run/gluono`. No `postinst` runs. | `gluono deinit` stops the service. | The removal sends `SIGTERM` and starts nothing. |
| From Gluono 0.1.x | The old MSI's removal runs before `AskGluonoPrograms` and ends every program. Nothing comes back but this account's service, which `gluono init` of `install.ps1` starts. | Through `install.sh`, as from this version. The deb through `apt` by hand: the old `prerm` ends every program first, and nothing comes back. | As from this version. | As from this version. A window of 0.1.x comes back shown. |

| Rule | Reason |
| --- | --- |
| A window that gets the request of an install writes `window_hidden` in its state root when it is hidden, and removes it when it is shown. It then ends as the tray's **Quit** ends it. `gluono_gui --return` deletes the file and starts hidden when it was there and the tray is up. Any other start deletes the file. A removal's request writes nothing. | The window alone reads whether it is hidden, and a file in its own account needs no right of another account. A file a failed upgrade leaves hides no window a person starts. |
| The window follows the requests from its start, before its web view starts. A request that comes meanwhile waits for the window. | A web view can take many seconds to start. `SIGUSR2` ends a program that does not follow it, and a missing pipe gets no request. |
| A service that gets the request stops as at `SIGTERM`. It takes no new connection, lets running requests end within 30 s, and exits 0 ([lfs.md](../repository/lfs.md), "Starting and stopping"). A push, a pull or a clone that runs through the service at the request fails: its next request finds no service. The person runs it again. | An install ends within a bound time, whatever a transfer does. |
| An upgrade never runs `gluono init` for another account, and starts only what ran. | An account's git setup is the account's own ([git_setup.md](git_setup.md), "Init and deinit"). |
| On Windows the request is a pipe. | Windows has no signal another process can send to a program with no console. |
| On Windows the return is a scheduled task per account, deleted once its service listens. | An install runs as the system, and the Task Scheduler starts a program as another account, in that account's session, with its limited token. A task with no trigger never starts by itself. |
| On Windows each version's `AskGluonoPrograms` also runs in its own removal by a later version, at the step `upgrade`. | Windows Installer runs the old version's removal at `RemoveExistingProducts`, right after `InstallInitialize`, and the old files are removed there. It refuses `RemoveExistingProducts` after a deferred action, with error 2613. |
| On Linux the window and the service come back through the account's systemd manager alone. | The manager runs in the account's session, as the account. Root reaches no other part of that session. |
| While the rpm database lists two `gluono` packages, the rpm's `%post` starts nothing itself. A unit of the system's manager starts the programs when the database lists one, at most an hour later. | rpm runs the old package's `%preun` after the new package's `%post`, and the `%preun` of 0.1.x ends every program. Tauri's rpm has no `%posttrans`. One `dnf upgrade` of many packages can run for many minutes. |
| `install.sh` runs the new deb's `preinst` before `apt-get`, as an upgrade, when a deb is installed. | dpkg runs the old package's `prerm` before the new `preinst`, and the `prerm` of 0.1.x ends every program before the new script records them. |
| On macOS `install.sh` sends the requests and starts the programs again. | The disk image runs no script of its own. |
| The tar's service under systemd runs on while its file is replaced, and is restarted after. | The tar is one account's file, replaced by a rename. The running program keeps the old file until the restart, and no other account runs it. |

## What an install writes

| System | Package | Writes | Administrator |
| --- | --- | --- | --- |
| Debian, Ubuntu | deb, through `apt-get install` | `/usr/bin/gluono`, `/usr/bin/gluono_gui`, `/usr/share/applications/Gluono.desktop`, `/usr/share/icons/hicolor/<size>/apps/gluono_gui.png` for each size of the icon table, `/usr/lib/Gluono/`, and the dependencies | `sudo`, once |
| Fedora | rpm, through `dnf install` | the same | `sudo`, once |
| any Linux | tar | `~/.local/bin/gluono` | none |
| macOS | dmg | `/Applications/Gluono.app`, and the link `/usr/local/bin/gluono` to `Gluono.app/Contents/MacOS/gluono` | `sudo`, once |
| Windows | MSI, through `msiexec /i` | `C:\Program Files\Gluono\gluono_gui.exe`, `gluono.exe`, `gluonow.exe` and `LICENSE`, the Start menu entry `Gluono` of every account, the key `HKLM\Software\gluono\Gluono`, the MSI's entry among the machine's programs, the folder in the system `Path` | one confirmation |

An init, with `--yes` or at the person's answer later, then writes what
[files.md](files.md), [git_setup.md](git_setup.md) and
[window_program.md](../ui/window_program.md) name: `config.json`, `secrets.json`, `gluono.gitconfig`, the include, and
the service's registration. On macOS the program's path in the
registration and in git's helper is the link `/usr/local/bin/gluono`.
`gluono gui` resolves the link to find `gluono_gui` in `Gluono.app`.

| Rule | Reason |
| --- | --- |
| The deb, the rpm, the dmg and the MSI are installed once per machine, and each further account runs `gluono init`, with no administrator. The tar installs for one account, and each account runs the install script. | `gluono init` writes the account's own files alone. Each account's service takes its own port, and its `gluono.gitconfig` rewrites 23245 to it ([git_setup.md](git_setup.md)). In a container with the deb installed by one account, a second account with no `sudo` ran `gluono init`, and its service answered on 23247. |

## What an uninstall leaves

`--uninstall` removes everything the package wrote, and what `gluono
deinit` removes: the include, `gluono.gitconfig` and the registration.
It leaves:

- `config.json` and `secrets.json` in the configuration root.
- The state root with the service's log, and the cache root with the window's web view data in `webview/`.
- `git`, `git-lfs` and every other dependency the package manager installed.
- On Windows, each account's `%LOCALAPPDATA%\Gluono`, which holds its state and cache roots.
- Every other account's git setup and registration, on Windows its `Run` and `StartupApproved` values. They point at a program that no longer exists, as after a package removed by hand. Windows then finds no program at that account's log on and starts nothing.

A package removed by hand, with `apt-get remove` or the Windows list of
programs, leaves git setup and the registration in place. They point at a
program that no longer exists.

## The workflow

`.github/workflows/release.yml` has two paths:

| Path | Trigger | Runs |
| --- | --- | --- |
| Manual | `workflow_dispatch` on any branch | every build, `SHA256SUMS`, and `packaging/ci/install_check.sh` on macOS and `install_check.ps1` on Windows. `release_notes.sh` reads the notes of the repository's newest tag `v*`, when one exists. The files are the run's artifacts for 7 days. |
| Tag | a pushed tag `v<version>` | the same, then the job `publish`. It checks the tag against the version of `Cargo.toml`. `packaging/build/release_notes.sh` fetches the annotated tag, since a checkout of a tag leaves a lightweight one, and prints its message. It fails when the tag is not annotated or its message is empty. `gh release create` then publishes every file, with that message passed as a file with `--notes-file`. |

| Rule | Reason |
| --- | --- |
| The workflow starts on `workflow_dispatch` and on a tag alone. The job `publish` runs only when `github.event_name` is `push` and the ref is a tag `v*`. | A branch push and a manual run never publish. |
| `publish` alone has `contents: write`. | Every build job reads the repository and nothing more. |
| `publish` needs `install_check`. | A release whose install scripts fail on Windows or macOS is never published. |
| The repository's secrets `GLUONO_GOOGLE_CLIENT_ID` and `GLUONO_GOOGLE_CLIENT_SECRET` are the environment of the steps that build a package's programs (the deb and the rpm, the tar on each architecture, the dmg, the MSI) and of no other step. The second builds of macOS and Windows have no client, and `ci.yml` has none. Nothing echoes them, and GitHub masks them in a log. | A package needs the client, and a step without it cannot show it. The second builds are compared by their bytes alone. |
| The Linux desktop job's cached target folder leaves out `gluono`, `gluono_gui` and the files of the crates `gluono` and `gluono_gui` under `deps/`. | Those files hold the client, and a cache is read by later runs of other branches. cargo builds the crates again, since a cached file it needs is missing. |
| `packaging/ci/client_check.sh` tells whether a program has the client, from its answer to `gluono storage sign-in` of a storage that does not exist: `drive_client_missing` for none, `storage_unknown` with it, and it prints neither value and reaches no network. Every package is checked: the deb's and the rpm's `gluono`, unpacked from each package by `dpkg-deb -x` and `rpm2cpio`, and the tar's on both architectures, each on a scratch `--dev` root, and the dmg's and the MSI's, installed: `install_check.sh` runs it, and `install_check.ps1` reads the same answer, on the release's installed `gluono` after the upgrade over itself. | `gluono storage sign-in` checks the client before it reads the configuration. |
| A tagged run sets `GLUONO_GOOGLE_CLIENT_REQUIRED=true` for the client checks, and a program without the client fails them, so `publish` does not run. A manual run passes without the client, and the check's line in the log says the run had no secrets. | A release with no client offers a Google Drive kind that cannot sign in. A manual run checks every other part of a release before the secrets exist. |
| A pull request runs `ci.yml` alone, with no secret. A fork has no secret of this repository: its manual run of `release.yml` builds packages with no client and passes, and its tagged run fails at the client checks. | GitHub gives a fork's workflows no secret of the repository it came from. |
| The second build of macOS and of Windows, which `install_check` installs before the release's files, is a job of its own beside the first build. It is built with `CARGO_PROFILE_RELEASE_LTO=off` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`, and on macOS with another `-C metadata`. | The check needs another build of the same version whose programs differ by their bytes, and nothing it compares depends on the optimisation. Built beside the first, it adds no time to a run. |
| The Linux desktop job keeps the image of its build machine and the target folder, with the cargo home in it, in the Actions cache. The image's key is the hash of `rust-toolchain.toml`, `linux.Dockerfile` and `tauri_cli.sh`, the target folder's that hash and `Cargo.lock`'s. | The image's tools and the compiled dependencies are the same from one run to the next. A run with no cache builds both from nothing. |
| A workflow's `name` is its file's name, lower case with under_score: `release.yml` is `release`. A job's `name` is lower case, a proper noun too: `macos disk image`, `windows msi`. A step's name is a sentence. | The name in the Actions list is the file a person opens, and every job's name is written one way. |

## Where each part is checked

| Part | Check |
| --- | --- |
| Each package on a fresh Linux | `packaging/lab/package_check.sh`: Ubuntu 22.04 and 26.04 and Debian 12 with the deb, Ubuntu 22.04 with the deb and systemd, Fedora with the rpm, Ubuntu 22.04 and Alpine with the tar. A changed byte refused, install, a push and a clone, an install over another build of the same version (the installed programs match the package's by checksum, and the service is a new process), uninstall, the files left. With the deb and the rpm, two windows run on Xvfb before each upgrade and the uninstall: the account's, shown, and a second account's, hidden. Each ends before the new `gluono_gui` is in place. On the systems with systemd, each window and service runs again after an upgrade, shown or hidden as it was, and none after the uninstall. On the others none runs after the install. The Debian and Ubuntu images of the deb have no `ca-certificates` before the install, so the deb brings it. |
| What an upgrade and a removal do to running programs | `packaging/lab/upgrade_check.sh`: Ubuntu 22.04 with the deb and Fedora with the rpm, booted with systemd, with two accounts and a virtual display. The steps: an upgrade from an older release, and the package installed again by `apt-get` or `dnf` with nobody at the screen. Then two accounts' windows, shown and hidden. Then a transfer of 20 MB and one of 150 MB, through a loopback slowed to 40 Mbit/s. Then the removal. After each: every program's account, file, session and window, and the time each program took to quit. |
| Two machines with installed programs | `packaging/lab/service_check.sh <NNN> <old\|new> <release directory>`: the service suite against what `install.sh` installed. |
| macOS and Windows | `install_check.sh` and `install_check.ps1` in the manual run of `release.yml`. On macOS: a changed byte refused, an install of the release 0.1.1, and a second build of the same source over it. Then the release's build over that with the window hidden, and an upgrade over itself. The window runs at each upgrade. It ends before the new `gluono_gui` is in place, and runs again with `--return`, shown or hidden as it was. The service is a new process, and its `gluono` holds the Google client. Then the uninstall. On Windows: the MSI's tables hold no launch box and no start of the window after the install, and order its actions. A changed byte refused. An install of the release 0.1.1, and the release over it with the window running. The system `Path` entry, the Start menu entry and no desktop shortcut. An upgrade over itself with the service alone, and the Google client of the installed `gluono`. An upgrade from a second build of the same source, with the service, the window and a second account's service running. An upgrade back with the window hidden, and the uninstall. After each upgrade the window and the service that ran run again, and the second account's service does not. No task of the return is left. |
| The tar on both architectures | `release.yml` starts the program on Ubuntu 22.04 and Alpine, and `client_check.sh` checks its Google client. |
| The deb and the rpm | `release.yml` checks the Google client of the `gluono` unpacked from each package, with `client_check.sh`. |
