<div align="center">

<img src="images/icons/gluono.svg" width="128" alt="Gluono" />

# Gluono

**Powerful and flexible Git LFS, with any storage you choose**

Large files go to your own S3 storage, such as Cloudflare R2, Amazon S3 or Backblaze B2, to your NAS or a server you reach over SSH, or to your Google Drive. Wherever you choose. You keep using plain git.

**English** · [简体中文](README.zh-CN.md)

[![Licence MIT](https://img.shields.io/badge/licence-MIT-0a0e14?labelColor=0a0e14&color=22d3ee)](LICENSE)
[![Version](https://img.shields.io/github/v/release/iffiX/gluono?label=version&labelColor=0a0e14&color=22d3ee)](https://github.com/iffiX/gluono/releases)
[![Systems](https://img.shields.io/badge/systems-Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-0a0e14?labelColor=0a0e14&color=a78bfa)](https://github.com/iffiX/gluono/releases/latest)
[![LINUX DO](https://img.shields.io/badge/LINUX%20DO-discussion-0a0e14?labelColor=0a0e14&color=ffb003&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB3aWR0aD0iMTIwIiBoZWlnaHQ9IjEyMCIgdmlld0JveD0iMCAwIDEyMCAxMjAiIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyI%2BPGNsaXBQYXRoIGlkPSJhIj48Y2lyY2xlIGN4PSI2MCIgY3k9IjYwIiByPSI0NyIvPjwvY2xpcFBhdGg%2BPGNpcmNsZSBmaWxsPSIjZjBmMGYwIiBjeD0iNjAiIGN5PSI2MCIgcj0iNTAiLz48cmVjdCBmaWxsPSIjMWMxYzFlIiBjbGlwLXBhdGg9InVybCgjYSkiIHg9IjEwIiB5PSIxMCIgd2lkdGg9IjEwMCIgaGVpZ2h0PSIzMCIvPjxyZWN0IGZpbGw9IiNmMGYwZjAiIGNsaXAtcGF0aD0idXJsKCNhKSIgeD0iMTAiIHk9IjQwIiB3aWR0aD0iMTAwIiBoZWlnaHQ9IjQwIi8%2BPHJlY3QgZmlsbD0iI2ZmYjAwMyIgY2xpcC1wYXRoPSJ1cmwoI2EpIiB4PSIxMCIgeT0iODAiIHdpZHRoPSIxMDAiIGhlaWdodD0iMzAiLz48L3N2Zz4%3D)](https://linux.do)
[![CI](https://img.shields.io/github/actions/workflow/status/iffiX/gluono/ci.yml?branch=main&label=CI&labelColor=0a0e14)](https://github.com/iffiX/gluono/actions/workflows/ci.yml)

**[Download](https://github.com/iffiX/gluono/releases/latest)**

</div>

## What Gluono is

Gluono is Git LFS with the storage of your choice, for anyone who keeps large files in git: 3D scenes, textures, video, model weights.

- **Plain git**: you run `git add`, `git commit` and `git push`, as before. Gluono adds no command to your day.
- **Your storage**: a cloud S3 storage such as Cloudflare R2, Amazon S3 or Backblaze B2, your NAS, a server you reach over SSH, or a folder of your Google Drive. You pay the storage's own price, which is a few cents per gigabyte each month on a cloud S3 storage. Gluono itself is free.

**One command installs it, and it runs on your own machine. You rent no server, and Gluono has no account to register.**

A repository of Blender scenes passes GitHub's 10 GiB of free LFS in a few commits, and GitHub keeps every old version. With Gluono the same files go to your storage, and you clean the old versions when you choose.

<img src="images/readme/app_screens.webp" width="100%" alt="Gluono, the red and white wolf, beside three windows of the program: repositories, storages and a storage's details" />

## Git setup

The install command installs git and git-lfs through your system's package manager when one of them is missing. You sign in to GitHub or GitLab in the browser with a one-time code, and git then uses that sign-in for every repository of that account. The switch **git uses this sign-in** on the site's card, or `gluono repo site git github.com off`, leaves that site to your own SSH keys and credential helper.

Gluono also rewrites the site's SSH addresses to HTTPS. A `git@github.com:` or `git@gitlab.com:` address then works on a machine that has no SSH key.

## Large files

In the window, **Configure LFS** on a repository's row takes a storage and the tracked patterns, such as `*.blend` or `assets/**`. Gluono commits `.lfsconfig` and `.gitattributes` in your local clone, with a message you can edit. After that commit, `git push` sends each large file to your storage, and `git clone` on another machine of yours fetches it from there.

Files already committed are converted by a second commit of their current versions. Every earlier commit stays as it is.

A storage is one of these kinds:

| Kind | Storages |
| --- | --- |
| S3 | Cloudflare R2, Amazon S3, Backblaze B2, Tencent COS, Alibaba OSS, MinIO, and any other service with an S3 API |
| Directory | a folder on a disk or on a mounted NAS |
| SFTP | a folder on a server or a NAS, signed in with a password or a key |
| Google Drive | a folder of your Google Drive, signed in with a one-time code |

<img src="images/readme/warehouse_hall.webp" width="100%" alt="Gluono juggles large files in his red warehouse; tracks run from two git repositories through him to S3, R2, B2, NAS, SSH and shared-folder storage" />

## Cleaning

Git LFS stores each version of a file whole, so a storage grows with every edit. **Clean** lists the obsolete objects, the ones only older commits point at, with their total size. It then moves them to the storage's trash.

The trash keeps an object for 30 days before it is deleted, and `gluono repo lfs restore` moves one back. An object that a branch tip or a tag points at is in use and stays where it is.

## Other functions

- **Export and import**: **Export** encrypts your sites and storages, with their tokens and keys, into one text under a passphrase. **Import** adds them on another machine.
- **Several accounts on one machine**: each account runs its own service, with its own sites, storages and keys.
- **Machines with no desktop**: `gluono` alone is the service and the whole command line. The sign-in prints a code, and you enter it in a browser on any device.
- **Site LFS**: a repository whose objects are already in its site's own LFS keeps it. Gluono shows its state and changes nothing in it.
- **A plan before a change**: a command that changes the machine or a storage prints its plan and reads a `y` before it acts. `--dry-run` prints the plan alone.

## Comparison

- **Plain git**: the commands between an edit and a push are git's own. Editors and AI coding tools run the same git commands as before.
- **Your storage**: you choose it for each repository, and you pay the storage's own price.
- **Standard format**: the large files are Git LFS objects, and each one is a pointer file in the repository, as with any LFS.
- **Cleaning**: old versions go to a trash and are deleted after 30 days.

| | Gluono | git with GitHub's own LFS | git-annex | DVC |
| --- | --- | --- | --- | --- |
| Commands | ✅ git's own | ✅ git's own | ❌ another way of working: `git annex add`, a sync, and files as links into `.git/annex` | ❌ a second layer over git: `dvc add`, `dvc push`, and a `.dvc` file for each data file |
| Storage and its price | ✅ any storage of yours: a cloud S3 storage, a NAS, a folder, a server over SSH or Google Drive, at that storage's price. You add it one time, and each repository picks it from a list. Another machine gets it from one text that **Export** encrypts with your passphrase | ❌ GitHub's alone: 10 GiB free, then $0.07 per GiB each month | ❌ a storage of yours, set up by hand: a special remote that each clone enables by command | ❌ a storage of yours, set up by hand: a remote written by command into each repository, and its keys again on each machine |
| Upload and download | ✅ your storage's limits | ❌ a file of 2 GB at most on Free and Pro, and 10 GiB of downloads each month, then $0.0875 per GiB | ✅ your storage's limits | ✅ your storage's limits |
| Sites and editors | ✅ standard LFS pointers, which GitHub, GitLab and editors already read | ✅ standard LFS pointers | ❌ GitHub and GitLab host no annexed file, every tool needs git-annex, and its Windows port has known problems | ❌ a site shows the `.dvc` files alone, and every tool installs DVC and runs `dvc pull` |
| Old versions | ✅ **Clean**, with a trash of 30 days | ❌ they stay until the repository is deleted and created again | ❌ `git annex dropunused` deletes at once, with no trash | ❌ `dvc gc` deletes at once, with no trash |

GitHub's prices and limits were read on 2026-12-23 from [GitHub's pricing calculator](https://github.com/pricing/calculator) and from GitHub's page [About Git Large File Storage](https://docs.github.com/en/repositories/working-with-files/managing-large-files/about-git-large-file-storage).

## Install

Open a terminal and paste the line for your system. The script downloads the package that fits the machine and checks it against the release's `SHA256SUMS`. It then installs the package. The first time you open the window or run a `gluono` command, Gluono shows the changes that set this account's git up to use Gluono and start this account's service, and asks to apply them. Gluono does nothing else until they are applied. With `sh -s -- --yes`, the script applies them during the install.

On Linux and macOS:

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
```

After the install, open the window from the list of programs, or run `gluono gui`:

1. Sign in to GitHub or GitLab. Select **Sign in**, or run `gluono repo site add github` or `gluono repo site add gitlab`, and enter the one-time code on the site's page.
1. Add a storage. On **Storages**, select **Add**, or run `gluono storage add`. Gluono writes, reads and deletes a test object before it saves the storage.
1. Configure a repository. Select **Configure LFS** on its row, or run `gluono repo lfs set` in its folder. Then push with `git push`.

<details>
<summary><b>The same steps on the command line</b></summary>

An R2 storage as the example. Replace `<account-id>` with the account ID from Cloudflare's dashboard, and `<bucket>` and `<key-id>` with the bucket and the API token's key ID. `gluono storage add` reads the secret key with no echo.

```bash
gluono repo site add github
gluono storage add --kind s3 --provider r2 --account <account-id> --bucket <bucket> --access-key-id <key-id> --name r2-main
```

Then, in the repository's folder, choose the storage and the tracked patterns:

```bash
gluono repo lfs set --storage r2-main --track '*.blend' --push
```

`gluono storage add --help` lists the options of the other storages.

</details>

<details>
<summary><b>What the command installs on each system</b></summary>

| System | Package | What you get | Administrator password |
| --- | --- | --- | --- |
| Ubuntu 22.04 or newer, Debian 12 or newer, with a desktop | the deb, through `apt-get` | the window, the tray, the service at login | one time |
| The current Fedora with a desktop | the rpm, through `dnf` | the window, the tray, the service at login | one time |
| Any other Linux on x86_64 or aarch64, or a server | `gluono` alone, in `~/.local/bin` | the command line, the service at login with systemd | one time when git or git-lfs is missing |
| macOS | `Gluono.app` in `/Applications`, and `gluono` in `/usr/local/bin` | the window, the tray, the service at login | one time |
| Windows | the MSI, for the machine: Gluono in `C:\Program Files\Gluono`, in the Start menu and on the system `Path` | the window, the tray, the service at login | one time |

The deb, the rpm, the macOS app and the Windows MSI are installed one time for the machine. Each further account of that machine runs `gluono init` to set itself up, with no administrator password.

</details>

<details>
<summary><b>A machine with no desktop</b></summary>

The script counts a Linux machine as one with a desktop when a graphical session runs or one can start. To install `gluono` alone on a machine that has a desktop, add `--headless`:

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --headless
```

With systemd, the service runs while your account has a session: an SSH login, or a tmux session that stays after it. A job that starts with no session of yours, such as a cron job, finds the service only after you run `loginctl enable-linger` one time.

On a Linux system without systemd, such as Alpine or a container, the install starts the service one time. After a restart, run `gluono serve`.

</details>

<details>
<summary><b>A package downloaded in a browser</b></summary>

The macOS and Windows packages have no developer's signature. The install commands download them with no browser, and the system shows none of these prompts. A package downloaded in a browser shows them when you open it:

- macOS, the first time Gluono opens: macOS shows **"Gluono" Not Opened**. Select **Done**. Open **System Settings** > **Privacy & Security**, scroll to **"Gluono" was blocked to protect your Mac**, and select **Allow Anyway**. Open Gluono again, and select **Open Anyway**.
- Windows, when you open the MSI: SmartScreen shows **Windows protected your PC**. Select **More info**, then **Run anyway**. The MSI's setup pages follow, then Windows' administrator confirmation, one time.

A package opened by hand installs the programs and does not set up git or the start at login. The first time you open the window, it shows the changes that set up this account and applies them when you select **Initialize**. In a terminal, `gluono init` does the same.

</details>

<details>
<summary><b>Uninstall</b></summary>

Run the install command with `--uninstall`. It prints what `gluono deinit` removes from git's configuration and reads a `y`. It then removes Gluono's lines, the service and the package.

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
```

The uninstall keeps `config.json` and `secrets.json`, git and git-lfs, and a later install finds the same sites and storages. Run the uninstall before you remove the package by hand, so that git's configuration names no missing program.

The deb, the rpm, the macOS app and the Windows MSI are removed for the whole machine. If other accounts of the machine use Gluono, each of them runs `gluono deinit` first.

</details>

## Questions

<details>
<summary><b>A machine without Gluono</b></summary>

A configured repository's `.lfsconfig` names the Gluono service at `127.0.0.1` of the machine that reads it. A machine with git-lfs and no Gluono service clones the commits, and `git clone` fails at the first large file it checks out.

To clone such a repository there with every large file left as a pointer, set `GIT_LFS_SKIP_SMUDGE`:

```bash
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/<account>/<repository>.git
```

`<account>` and `<repository>` are the repository's account and name on GitHub. On GitLab, use the project's path, as `<group>/<project>`.

</details>

<details>
<summary><b>A second machine of yours</b></summary>

Install Gluono, sign in to the site, and add the same storage under the same name. Then select **Clone** on the repository's row, or run `gluono repo clone` with the repository as `<account>/<repository>`. A plain `git clone` works too.

A storage's name is what a repository's `.lfsconfig` records, so every machine that clones the repository needs a storage of that name. **Export** on the first machine and **Import** on the second add the sites and the storages with their names and keys.

</details>

<details>
<summary><b>Where the tokens and keys are kept</b></summary>

| What | Linux | macOS | Windows |
| --- | --- | --- | --- |
| `config.json`: sites, storages, local folders | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| `secrets.json`: site tokens, storage keys, and the machine key that git authenticates to the service with. Your account alone reads it | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| The service's log | `~/.local/state/gluono` | `~/Library/Logs/Gluono` | `%LOCALAPPDATA%\Gluono\state` |

The large files themselves are in your storage, under `<account>/<repository>` of each repository.

</details>

<details>
<summary><b>A repository already on its site's LFS</b></summary>

It stays there. When its site's own LFS holds its objects, the window shows it as **Site LFS**, and Gluono changes nothing in it. Tracked patterns whose objects never reached the site's LFS show as **No LFS**, and such a repository takes a storage.

</details>

<details>
<summary><b>Why did Gluono turn off LFS in my GitLab project?</b></summary>

While a project's LFS is on, GitLab refuses a push of an LFS pointer whose file its own LFS does not hold. When a project takes a storage, the plan shows **Turns off this project's LFS on GitLab**, and Gluono turns it off after you confirm. Gluono never turns it on.

</details>

<details>
<summary><b>Workflow files after an upgrade from 0.1.0</b></summary>

GitHub rejects a push that adds or changes a file under `.github/workflows/` when the token lacks the `workflow` scope. A sign-in made with Gluono 0.1.0 holds the `repo` scope alone, so such a push fails with GitHub's line `refusing to allow an OAuth App to create or update workflow`. A sign-in made with 0.1.1 or later holds both scopes.

After the upgrade, sign in to GitHub once more: select **Sign in** on the **Add a site** card of **Repositories**, or run `gluono repo site add github`. The new token replaces the old one. Until you sign in again, the GitHub card shows **Workflow files need a new sign-in**, `gluono repo site list` prints the same, and pushes of other files work.

</details>

<details>
<summary><b>The difference from git-annex and DVC</b></summary>

git-annex is another way of working: its own commands, and files that are links into `.git/annex`. DVC adds a second set of commands and a `.dvc` file for each data file beside git's. Gluono is standard Git LFS with the storage changed. The commands are git's, and the pointer files are the ones git-lfs already writes.

</details>

## Acknowledgements

Gluono is built on these projects:

- [Git LFS](https://git-lfs.com): the protocol, and the client that git runs
- [Tauri](https://tauri.app): the window and the tray
- [age](https://age-encryption.org): the format of an export's encryption

## Reporting problems and wishes

Gluono holds your storage keys and your site sign-ins, and one person cannot find every problem in it. Scan this repository as hard as you like with any AI tool.

- Security problems: [report privately](https://github.com/iffiX/gluono/security/advisories/new), not in a public issue; [SECURITY.md](SECURITY.md) has the process. Thank you to everyone who reports privately.
- Other problems: [bug report](https://github.com/iffiX/gluono/issues/new?template=bug_report.yml)
- Wishes: [something you want Gluono to do](https://github.com/iffiX/gluono/issues/new?template=feature_request.yml)

## Particle series ｜ Infrastructure management

<table>
<tr>
<td width="50%"><img src="images/readme/series_neutrino.webp" width="100%" alt="The mascot leans on a neon globe, pulling down its sunglasses with a wink" /><br /><img src="images/readme/series_neutrino_icon.svg" width="40" align="left" hspace="10" alt="" /><a href="https://github.com/iffiX/neutrino"><b>Neutrino</b></a><br />Network access and app deployment</td>
<td width="50%"><img src="images/readme/series_gluono.webp" width="100%" alt="A red wolf beside a storage dial of git, S3, R2, B2, NAS, SSH and sharing" /><br /><img src="images/icons/gluono.svg" width="40" align="left" hspace="10" alt="" /><a href="https://github.com/iffiX/gluono"><b>Gluono</b></a><br />Large file storage and version control</td>
</tr>
</table>

<div align="center">

**Let creation be fun again.**

Spend less time maintaining the environment.<br/>
Spend more of it on whatever made you build one in the first place.

</div>

## Licence

Gluono is distributed under the [MIT](LICENSE) licence. Author: Muhan Li / iffiX. <!-- gitleaks:allow -->
