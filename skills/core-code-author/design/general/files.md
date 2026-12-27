# Files

Gluono's files are what it writes about itself on a machine. They sit
under three roots, and each root answers one question. Two of the files
make a machine a Gluono machine: the configuration document `config.json`
and the secrets file `secrets.json`. This page places every file, and
[misc/config.md](../../misc/config.md) defines what the two hold.

## The roots

Each root is one directory, placed on each system as follows:

| Root | Question | Linux | macOS | Windows |
| --- | --- | --- | --- | --- |
| configuration | What has the person set up on this machine? | `$XDG_CONFIG_HOME/gluono`, else `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| state | What happened? The logs. | `$XDG_STATE_HOME/gluono`, else `~/.local/state/gluono` | `~/Library/Logs/Gluono` | `%LOCALAPPDATA%\Gluono\state` |
| cache | What can be fetched again? | `$XDG_CACHE_HOME/gluono`, else `~/.cache/gluono` | `~/Library/Caches/Gluono` | `%LOCALAPPDATA%\Gluono\cache` |

| Rule | Reason |
| --- | --- |
| `platforms/` places the roots, in one file per system that compiles on that system alone. `cli/` reads the environment variables and passes them in as one `PlatformEnvironment`. | Only `platforms/` asks which system this is, and only `cli/` reads the environment ([../coding_style/rust.md](../../coding_style/rust.md), "Where each effect happens"). |
| An XDG variable that holds a relative path is ignored, and the default under `HOME` is used. | The XDG base directory specification says so. |
| A system with no home directory set (`HOME`, or `USERPROFILE` on Windows) is refused with the code `home_unknown`. | A root made up from a guess is a root nobody finds again. |
| Each root is created when Gluono first writes a file into it. | An empty directory tells nobody anything. |

## The two files

`config.json` and `secrets.json` both lie in the configuration root. What
each holds, the rules of their format, their secrets and how they are
written are in [misc/config.md](../../misc/config.md).

The configuration root also holds `gluono.gitconfig`, Gluono's own git
configuration file ([git_setup.md](git_setup.md)). It holds no key and no
token.

The state root holds `service.lock`, the lock the running service holds for
its life ([lfs.md](../repository/lfs.md), "Starting and stopping"). The file is empty, and
the system releases the lock when the service's process ends. Rust's
`File::try_lock` takes it on the three systems alike, so `platforms/` has no
part of it. Beside it, `service.pid` holds the process id of the lock's
holder, written after the lock is taken and deleted before it is released:
the process `gluono deinit` asks to quit ([window_program.md](../ui/window_program.md),
"Init and deinit"). Windows lets no other process read a locked file, so the
id is in a file of its own. It also holds `window_hidden` while an upgrade runs: the empty
file of a window that was hidden when the install's request to quit
reached it, which the window deletes at its next start
([packaging.md](packaging.md), "A running Gluono at an upgrade and a removal").

The cache root holds `webview/`, the data the window's web view keeps
([window_program.md](../ui/window_program.md)). On macOS the system's WebKit
places that data itself. It also holds `sites/<host>.json`, what each site
answered, and `site_lfs.json`, what each site's LFS answered about a local
clone ([sites.md](../repository/sites.md), "The cache").

The service's registration is outside the roots, where each system's service
manager reads it ([window_program.md](../ui/window_program.md)). `--dev` writes none.

| System | Registration |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/systemd/user/gluono.service`, else `~/.config/systemd/user/gluono.service` |
| macOS | `~/Library/LaunchAgents/com.gluono.service.plist` |
| Windows | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, and its start at log on in the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run` |

An install over an installed Gluono records, outside the roots, the
programs it starts again, and deletes the record when they start or at a
removal:

| System | Record |
| --- | --- |
| Linux, deb and rpm | `/run/gluono/`, root's alone: `service_<uid>` and `window_<uid>` |
| macOS | none: the variables of `install.sh` |
| Windows | the scheduled task `gluono_return_<SID>` of each account |

## The programs

The programs lie where the package of each system puts them
([packaging.md](packaging.md)).

| System | Package | `gluono` | `gluono_gui` |
| --- | --- | --- | --- |
| Linux | deb, rpm | `/usr/bin/gluono` | `/usr/bin/gluono_gui` |
| Linux | tar | `~/.local/bin/gluono` | none |
| macOS | dmg | `/Applications/Gluono.app/Contents/MacOS/gluono`, linked as `/usr/local/bin/gluono` | `/Applications/Gluono.app/Contents/MacOS/gluono_gui` |
| Windows | MSI | `C:\Program Files\Gluono\gluono.exe`, on the system `Path`, and `gluonow.exe` beside it, the service's program | `C:\Program Files\Gluono\gluono_gui.exe` |

## The `--dev` root

`--dev` places every root inside one directory, the `--dev` root. The rest
of what `--dev` changes is in [development.md](development.md).

| Inside the `--dev` root | Is |
| --- | --- |
| `config.json`, `secrets.json` | the configuration root itself |
| `state/` | the state root |
| `cache/` | the cache root |
| `gitconfig` | the file git reads as its global configuration, through `GIT_CONFIG_GLOBAL` |
| `gluono.gitconfig` | Gluono's own git configuration file, which `gitconfig` includes ([git_setup.md](git_setup.md)) |

| Rule | Reason |
| --- | --- |
| The `--dev` root is `GLUONO_DEV_ROOT` when it is set. | A test of the built program then runs it against a scratch directory. |
| Without it, the `--dev` root is `gluono_dev_root/` at the top of the checkout. `cargo run` sets `CARGO_MANIFEST_DIR` to `gluono/core/` of the checkout, and the checkout is two levels above it. A test of the built program removes that variable. | A path compiled into the program puts the build machine's folders into every released program. |
| With neither, `--dev` is refused with the code `dev_root_unknown`. | A `--dev` root guessed from the current directory scatters `gluono_dev_root/` over the working copy. |
