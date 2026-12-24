<img src="images/icons/gluono.png" width="96" alt="The Gluono icon">

# Gluono

Gluono sets up the git already installed on your machine, so that a
repository's large files are stored where you choose. The storage is
Cloudflare R2, Amazon S3, MinIO, Backblaze B2 or a directory. The files move
through standard Git LFS, and `git add`, `git commit` and `git push` stay
the commands you run.

![The Repositories page of the Gluono window](images/window.png)

## What it is

Gluono runs on each of your machines as these programs:

- `gluono` is the service on `127.0.0.1`, the command line, and git's credential helper. The service starts when you log in.
- `gluono_gui` is the window and the tray icon. It shows the service's page and does what the command line does.

Configuring a repository commits `.lfsconfig` and `.gitattributes` alone.
git-lfs then sends each large file to the service on the same machine. The
service puts it in the storage you added. A site such as GitHub keeps the
commits, and your storage keeps the large files, outside the site's LFS
quota.

| | Gluono | A site's own LFS | git-annex | DVC |
| --- | --- | --- | --- | --- |
| Commands between an edit and a push | git's own | git's own | `git annex add`, then a sync | `dvc add`, then `dvc push` |
| Where the large files are stored | a storage you add: S3-kind or a directory | the site's storage | the remotes you configure | the remotes you configure |
| Old versions of a large file | moved to a trash on request, deleted after 30 days | deleted only through the site's support | `git annex unused` and `drop` | `dvc gc` |
| A clone with the large files needs | Gluono with the storage | git-lfs | git-annex | DVC |

## Install

Gluono runs on Linux, macOS and Windows. Open a terminal and paste the line
for your system. The script downloads the package that fits the machine and
checks it against the release's `SHA256SUMS`. It then installs the package
and runs `gluono install`, which sets up git and starts the service.

On Linux and macOS:

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
```

What each system gets:

| System | Package | What you get | Administrator password |
| --- | --- | --- | --- |
| Ubuntu 22.04 or newer, Debian 12 or newer, with a desktop | the deb, through `apt-get` | the window, the tray, the service at login | once |
| The current Fedora with a desktop | the rpm, through `dnf` | the window, the tray, the service at login | once |
| Any other Linux on x86_64 or aarch64, or a server | `gluono` alone, in `~/.local/bin` | the command line, the service at login with systemd | once when git or git-lfs is missing, for `apt-get` or `dnf` |
| macOS | `Gluono.app` in `/Applications`, and `gluono` in `/usr/local/bin` | the window, the tray, the service at login | once |
| Windows | Gluono for your account, in the Start menu | the window, the tray, the service at login | none |

The deb, the rpm and the macOS app are installed once per machine. Each
further account on the machine runs `gluono install`, with no administrator
password, and gets its own git setup and its own service. On Windows and
with `gluono` in `~/.local/bin`, each account runs the install command for
itself, and Windows puts Gluono in that account's `%LOCALAPPDATA%\Gluono`.

On a Linux system without systemd, such as Alpine or a container,
`gluono install` starts the service once. After each restart, run
`gluono serve`. With systemd, the service runs while your account has a
session, an SSH login or a tmux left behind it. A job that starts with no
session of yours, such as a cron job, finds no service unless you run
`loginctl enable-linger` once. The window needs WebKitGTK 4.1, which older
desktops and the RHEL family lack.

The script counts a Linux machine as one with a desktop when a graphical
session runs or one can start. To install `gluono` alone on such a machine,
add `--headless`:

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --headless
```

### A package downloaded in a browser

The macOS and Windows packages carry no developer's signature. The
install commands above download them with no browser, and the system asks
none of the questions below. A package downloaded in a browser asks them
when it is opened:

- macOS, the first time Gluono opens: macOS shows **"Gluono" Not Opened**.
  Press **Done**. Open **System Settings**, then **Privacy & Security**,
  scroll down to **"Gluono" was blocked to protect your Mac**, and press
  **Allow Anyway**. Open Gluono again, and press **Open Anyway**.
- Windows, when the setup program starts: SmartScreen shows **Windows
  protected your PC**. Press **More info**, then **Run anyway**.

A package opened by hand puts the programs on the machine, and sets up
neither git nor the start at login. The install command above, run
afterwards, does both.

## The first five minutes

The window and the command line do the same things. Open the window from
the list of programs, or run `gluono gui`. These steps take a repository on
GitHub from no LFS to a clone with its large files on a second machine.

1. Sign in to GitHub. In the window, select **Sign in**. On the command line, run `gluono repo site add github`. Both open GitHub's page, where you enter the one-time code that Gluono shows.
1. Add a storage. In the window, open **Storages** and select **Add storage**. On the command line, run `gluono storage add` with the storage's kind and address. Gluono writes, reads and deletes a test object before it saves the storage.
1. Configure the repository. In the window, select **Configure LFS** on its row. On the command line, run `gluono repo lfs set` in the repository's folder. Gluono commits `.lfsconfig` and `.gitattributes` alone, with a message you can edit.
1. Push with `git push`. git-lfs sends the large files to your storage through the Gluono service on your machine.
1. On a second machine, install Gluono, sign in to GitHub and add the same storage under the same name, with its address and keys. Then select **Clone** in the window, or run `gluono repo clone <account>/<repository>`. A plain `git clone` works too.

A storage's name is what a repository's `.lfsconfig` records, together with
the repository's prefix. Every machine of yours that clones the repository
needs a storage of that name.

An R2 storage on the command line, as an example. Replace `<account-id>`
with the account ID from Cloudflare's dashboard, and `<bucket>` and
`<key-id>` with the bucket and the API token's key ID. The command asks for
the secret key with no echo.

```bash
gluono storage add --kind s3 --provider r2 --account <account-id> --bucket <bucket> --access-key-id <key-id> --name r2-main
```

## A machine without Gluono

Each configured repository's `.lfsconfig` holds an address of the Gluono
service at `127.0.0.1`, the machine that reads it. A machine with git-lfs
and no running Gluono service fetches none of its large files. There,
`git clone` of such a repository fails at the first large file it checks
out. The working tree then holds only the files git checked out before
that one.

To clone such a repository with every large file left as a pointer, set
`GIT_LFS_SKIP_SMUDGE`:

```bash
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/<account>/<repository>.git
```

A repository without `.lfsconfig` uses its site's own LFS, and Gluono
changes nothing in it.

## Uninstall

Run the install command with `--uninstall`. It prints what `gluono
uninstall` removes from git's configuration, asks once, removes Gluono's
lines and the service, and then removes the package.

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
```

Before you remove a package by hand, with `apt-get remove`, `dnf remove`
or the Windows list of programs, run this command or `gluono uninstall`.

The uninstall keeps `config.json` and `secrets.json`, git and git-lfs. An
install later finds the same sites and storages. To remove the tokens and
the keys as well, delete the folder that holds `secrets.json`, listed in
the following section.

## Where the data lies

| What | Linux | macOS | Windows |
| --- | --- | --- | --- |
| `config.json`: sites, storages, local folders | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| `secrets.json`: site tokens, storage keys, and the machine key git signs in to the service with | `~/.config/gluono`, readable by your account alone | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| `gluono.gitconfig`, included from your global git configuration | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| The service's log | `~/.local/state/gluono` | `~/Library/Logs/Gluono` | `%LOCALAPPDATA%\Gluono\state` |
| The cache | `~/.cache/gluono` | `~/Library/Caches/Gluono` | `%LOCALAPPDATA%\Gluono\cache` |

On Linux, `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME` move these
folders when they are set. The large files themselves are in your storage,
under `<account>/<repository>` of each repository.

## Licence

Gluono is released under the MIT licence, in [LICENSE](LICENSE).
