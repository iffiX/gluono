# Git setup

Git setup is what Gluono writes into a person's git. It is a git
configuration file of Gluono's own and one `[include]` of it in the person's
global git configuration. git starts Gluono as its credential helper,
`gluono credential`. `git_setup/renderer.rs` renders the file,
`git_setup/applier.rs` writes it and the include, and
`git_setup/credential_helper.rs` is the helper. The split between them is [architecture.md](architecture.md), "Render and apply
are separate layers". E1, E2 and E5 below are experiments run in the lab
on git 2.34 with git-lfs 3.0.2 and on git 2.56 with git-lfs 3.8.1. The work
file `tmp-docs/0.1.0.md` records them.

## The two files

Gluono's file is `gluono.gitconfig` in the configuration root
([files.md](files.md)). The person's global file holds one section that
includes it, as its last section:

```ini
[include]
	path = "/home/sample/.config/gluono/gluono.gitconfig"
```

| Rule | Reason |
| --- | --- |
| The applier writes exactly one thing into the person's file: the include section, at its end. Every other line Gluono needs is in Gluono's file. | The person's file changes twice in the life of a setup, at the init and at the deinit. A site added later rewrites Gluono's file alone. |
| `gluono repo site add`, `gluono repo site remove`, the service's sign-in and `gluono settings import` render Gluono's file again from the sites after they change them, with the helper's command of the init, and write it only when it exists. A failed write is printed, or logged by the service, and the change of the sites stands. | The file names each site's host, and a machine where `gluono init` never ran keeps no file of Gluono's. |
| A service that moves to a spare port at its start renders Gluono's file again the same way, before it accepts a request ([lfs.md](../repository/lfs.md), "Starting and stopping"). | The file names the service's own port. |
| The include is the person's last section. An init finds it elsewhere and moves it to the end. | git reads an included file at the place of its include. E2 showed that a generic `credential.helper` read after Gluono's lines receives every `store`. That includes the machine key, git's password for the service, and each site's token. |
| `gluono settings show` warns of a generic helper read after the include. | `git config --global credential.helper store` writes into the person's `[credential]` section when there is one, before the include. With none, it appends a new section after the include. |
| The person's file is the one git writes as its global configuration: `$GIT_CONFIG_GLOBAL`, else `~/.gitconfig`, else the XDG file `git/config` when only that one exists. | git reads its global settings from that file alone. |
| Gluono reads that file's path from `git var GIT_CONFIG_GLOBAL`. A git older than 2.42 has no such variable, and Gluono then applies git's rule to `GIT_CONFIG_GLOBAL`, `HOME` and `XDG_CONFIG_HOME` itself. | git's own answer covers the home directory git computes on Windows. Ubuntu 22.04 has git 2.34. |
| Under `--dev`, the person's file is `gitconfig` in the `--dev` root and Gluono's file is `gluono.gitconfig` beside it. No file outside the `--dev` root is opened for writing. | A checkout never writes a developer's own git configuration ([development.md](development.md)). |

## The rendered file

The renderer takes the sites of `config.json`, the helper's command, the
port repositories name and the port the account's service listens on. It
returns the whole text of Gluono's file. With one site on `github.com`, an
installed Gluono at `/usr/local/bin/gluono`, and a service on 23245
renders:

```ini
# Gluono's git configuration. Gluono rewrites this file, and `gluono deinit` deletes it.
[filter "lfs"]
	clean = git-lfs clean -- %f
	smudge = git-lfs smudge -- %f
	process = git-lfs filter-process
	required = true
[credential "http://127.0.0.1:23245"]
	helper =
	helper = /usr/local/bin/gluono credential
[credential "https://github.com"]
	helper =
	helper = /usr/local/bin/gluono credential
[lfs "http://127.0.0.1:23245"]
	activitytimeout = 300
[url "https://github.com/"]
	insteadOf = git@github.com:
	insteadOf = ssh://git@github.com/
```

An account whose service moved to 23247, because another account's service
holds 23245, gets the service's own address in all three places:

```ini
[credential "http://127.0.0.1:23247"]
	helper =
	helper = /usr/local/bin/gluono credential
[credential "https://github.com"]
	helper =
	helper = /usr/local/bin/gluono credential
[lfs "http://127.0.0.1:23247"]
	activitytimeout = 300
[url "http://127.0.0.1:23247/"]
	insteadOf = http://127.0.0.1:23245/
[url "https://github.com/"]
	insteadOf = git@github.com:
	insteadOf = ssh://git@github.com/
```

| Lines | Reason |
| --- | --- |
| `[filter "lfs"]` with `required = true` | The lines `git lfs install` writes. E1 showed they are enough: git-lfs adds its hooks to a repository at the first `git add` of a tracked file. |
| One `[credential "<address>"]` for the service, and one for each site's host | git runs the helpers set for an address for that address alone. A host that is no site of Gluono's keeps the person's own helpers. |
| `helper =` before Gluono's helper | An empty value resets the helpers git has read so far. E2 showed that a generic helper written before Gluono's lines is never asked. |
| The service's address is `http://127.0.0.1:<port>`, with the port the account's service listens on | E2 showed that git matches the address of `.lfsconfig` as written. `localhost` gets no helper. With the rewrite below, git asks for the rewritten address. |
| `[lfs "http://127.0.0.1:<port>"]` with `activitytimeout = 300`, the port the account's service listens on | git-lfs drops a request after 30 s with no byte in either direction ([lfs.md](../repository/lfs.md), "The lifetime of an action"). A relayed upload's answer waits for the storage, and a batch waits on a storage's rate limit. A lab experiment ran git 2.34.1 with git-lfs 3.0.2, and git 2.56.1 with git-lfs 3.8.1, against a server whose answer waited 45 s. With this section, a PUT, a batch and a GET each ended in 45 s, with one request. Without it, the PUT was sent again at 30 s, and the batch and the GET were still waiting after 100 s. The section names the address after the rewrite below. On a service moved to 23247, a section of 23245 had no effect, and one of 23247 did. A section of `https://` had no effect. A transfer to any other address keeps 30 s. |
| `[url "http://127.0.0.1:<port>/"]` with `insteadOf = http://127.0.0.1:23245/`, only when the account's port is another than 23245 | Every repository names 23245, on every machine and under every account. An experiment of the work file ran git 2.34.1 with git-lfs 3.0.2, and git 2.56.1 with git-lfs 3.8.1. git-lfs sent the locks query, the locks verify and the batch to the rewritten port, and none to 23245. A machine with one account has no such section, and its file is what it was before. |
| One `[url "https://<host>/"]` for each site, with `git@<host>:` and `ssh://git@<host>/` | E5 showed that both SSH forms then go over HTTPS: a clone, each submodule and git-lfs's endpoint. A machine without an SSH key clones from a site. |

git-lfs takes the value of the address's section before the general
`lfs.activitytimeout`, so the `[lfs]` value of the person's file no
longer reaches the service. Of two sections of the same address, git takes the last value.
`git config --global lfs.http://127.0.0.1:23245.activitytimeout 600`
appends a section after the include, and its value wins until an init
moves the include to the end again.

The text depends on nothing but its inputs. A dry run prints it, and a
test compares it whole for no site, one site and two sites.

## The helper's command

The `helper` value is the program's absolute path, as
`std::env::current_exe` returns it, then the word `credential`. git
runs it through its shell with the operation appended, as
`/usr/local/bin/gluono credential get`.

| Rule | Reason |
| --- | --- |
| A backslash goes before every ASCII character of the path other than letters, digits and `/._-+:,@%`. The configuration file doubles each backslash. | git starts an absolute path through `sh -c`, so a space or a parenthesis splits the command. A value in double quotes does not start with `/`, and git then runs `git credential-"…"`. |
| A path on Windows is written with forward slashes and without the `\\?\` prefix. | Git for Windows runs helpers through its own `sh`, which reads `C:/Program\ Files/…`. |
| Under `--dev`, the value is `!GLUONO_DEV_ROOT=<root> <path> --dev credential`. | git starts the helper from any terminal, where the `--dev` root that `cargo run` found is unknown. |
| A path that is no Unicode text is rejected with the code `path_not_unicode`. | git's configuration file is text, and a path written with lost characters names another file. |

## The include, byte for byte

A deinit returns the person's file to the bytes it had before the
init. The applier edits the file as bytes, and never through
`git config --global`. That command adds `include.path` to the person's own
`[include]` section when there is one. It also puts a newline before a
section it adds to a file with no final newline.

| Rule | Reason |
| --- | --- |
| An init appends a newline, then the section. A missing file is created with the section alone. | The appended newline ends a last line that had none, and a blank line separates the section from a last line that had one. |
| A deinit removes the section with the newline before it. A file that is the section alone from its first byte was created by Gluono, and is deleted. | The file then has the bytes it had before: no final newline where it had none, and no file where there was none. |
| The section is found by its two lines, `[include]` and its `path`, each ending in `\n` or `\r\n`. When they end in `\r\n`, the `\r\n` before them is removed. | An editor that saves the file with Windows line ends rewrites Gluono's lines too. |
| A key the person adds inside the section stays, with the section's header. The deinit removes the `path` line alone, and the header stays. | `git config --global --add include.path` writes into the last `[include]` section, which is Gluono's. |
| A new text goes to a file beside the file's target, takes the old file's permissions, and is renamed over it. A symbolic link is resolved first. | A crash leaves the old file or the new one. A `~/.gitconfig` kept as a link into a dotfiles repository stays a link. |

The unit tests restore hard files byte for byte. Their lines hold comments,
odd spacing, CRLF line ends or no final newline. Others hold the person's own
include or bytes that are no UTF-8, and two are empty or missing. The lab
compares the file with `cmp` after a real init and deinit. An edit the
person makes after the init, a section added after the include among them,
stays after the deinit.

## The credential helper

`gluono credential <operation>` reads git's request from the standard
input: one `key=value` line per attribute, up to an empty line. It reads
`protocol`, `host` and `username` in any order and ignores every other
attribute.

| Request | Output on standard output |
| --- | --- |
| `get`, `protocol=http`, `host=127.0.0.1:<port>` of the account's service, the port `config.json` records or else 23245 | `username=gluono` and `password=<machine key>` |
| `get`, `protocol=https`, `host=<site host>` | `username=<account>` on GitHub and `username=oauth2` on GitLab, and `password=<token>`, of the site whose account or git user is the request's `username`. Without a `username`, of the first site on that host in `secrets.json`. A token that ends within 30 minutes is refreshed first ([sites.md](../repository/sites.md)). |
| `get` for a site whose sign-in expired, or whose refresh failed after its token ended | nothing, and the reason in one line on standard error |
| `get` for any other address, a host with another port among them | nothing |
| `store`, `erase` and any other operation | nothing |

The helper exits 0 whenever it prints nothing, so git goes on to the next
helper, then to its prompt. A secrets file that cannot be read gives the
refusal on standard error and exit code 1.

| Rule | Reason |
| --- | --- |
| With no refresh due, the helper reads `config.json` and `secrets.json`, starts no program, makes no request and starts no async runtime. A refresh runs inside the configuration lock ([sites.md](../repository/sites.md), "The lock"). | git starts it on every operation that needs a credential. Over 50 runs of the static program its start took 0.29 ms on average and 0.49 ms at worst. A site's host took 0.51 ms on average, its token far from its end. |
| It reads the secrets file while the service is stopped. | A clone or a push to a site needs the site's token whether the service runs or not. |
| A token is printed on standard output for git, and nowhere else. `GitCredential` and `GitCredentialHelper` print a mask in `Debug`. | Standard output of a helper goes to git alone, and a log line is what a person pastes into an issue. |
| `store` and `erase` change nothing. | The secrets file is written by Gluono alone. A `store` from git repeats what the helper returned. |

## Init and deinit

`gluono init` sets this account's git up to use Gluono and starts this
account's service. The package installs the programs once for the machine,
and each account runs `gluono init` for itself, answers the question a
`gluono` command asks first, or presses **初始化** in the window
([window.md](../ui/window.md), "Init"). An account that is not set up does not
use Gluono until it is: git reaches no service. `gluono deinit` removes
both for this account, and the programs stay installed.

`gluono init` checks for git and git-lfs, prints its plan, asks one
`[y/N]` question, then applies the plan. The plan of an account that is
not set up opens with `Git of this account does not use Gluono.` `--yes`
applies without asking, and `--dry-run` prints and stops. A plan with
nothing to change prints `This account is set up, and nothing changes.`
with no question. With no terminal on its standard input and no `--yes`,
an init with a question changes nothing. It starts the service of an
account that is set up. For an account that is not, it prints
`Git of this account does not use Gluono.` and exits 1. A missing program
is named on the next line, or in the refusal of a system with none of its
package managers.

1. A program that is missing is named with the one command of the system's
   package manager that installs it, and the command runs first.
1. `config.json` and `secrets.json` are created when missing, with a new
   machine key.
1. Gluono's file is written whole, and the include is appended when it is
   not already the last section.
1. The service is registered with the system's service manager, and its
   start at login is turned on or off as `config.json` says
   ([window_program.md](../ui/window_program.md)). An account with no session of
   its service manager gets no registration.
1. The service is started unless this account's service holds its lock, as
   [window_program.md](../ui/window_program.md), "Init and deinit", says.

### The plan

The plan is a list of places, each with the lines an init removes and the
lines it adds, in the order a diff shows them. `AccountSetup::read_init_plan`
of `git_setup/account_setup.rs` reads what each place holds now and returns
it, and `AccountSetup::apply_init` applies it. The command line and the
service call both, and `setup_plan.rs` composes the diff as a pure function.

```text
/home/sample/.gitconfig
+
+ [include]
+ 	path = "/home/sample/.config/gluono/gluono.gitconfig"
/home/sample/.config/gluono/gluono.gitconfig
+ # Gluono's git configuration. Gluono rewrites this file, and `gluono deinit` deletes it.
+ [filter "lfs"]
...
/home/sample/.config/systemd/user/gluono.service
+ # Gluono's service. `gluono init` writes this file, and `gluono deinit` deletes it.
...
/home/sample/.config/systemd/user/default.target.wants/gluono.service
+ enabled
```

| Place | Its lines |
| --- | --- |
| The person's file | The diff of the file before and after the include is appended or moved to the end. None when the include is the last section. |
| Gluono's file | The diff of the file on disk, or no file, and the rendered text. |
| The registration | The diff of the registration as it is now, or none, and the rendered unit. None under `--dev` and with no session of the service manager. |
| The start at login | `enabled` or `disabled` added for a new registration. For a registered service, the word it has removed and the word of `config.json` added, when the two differ. |

| Rule | Reason |
| --- | --- |
| A line is compared without its line end. The lines the two texts share are left out, and the diff is the shortest one by the longest run of shared lines. Past 4,000,000 cells, the lines removed times the lines added, every line of the part that differs is listed. | A person reads what changes, and a kept line of the person's own file is never shown. |
| The apply writes a place alone when the plan changes it: Gluono's file and the include, then the registration, then the start at login. | Applying writes exactly the lines the person read. On macOS a rewritten registration boots the loaded service out first. |
| The plan holds paths, the program's path and the service's address. It never holds a token or the machine key. A test of `cli_repo_site.rs` prints a plan after a sign-in, and one of `service_routes.rs` reads it from the state document. Neither finds the token or the machine key in it. | The rendered file names no secret ([The rendered file](#the-rendered-file)), and a plan is printed and shown on screen. |
| The command line prints each place, then each line after `- ` or `+ `, red or green when the standard output is a terminal. `gluono deinit` prints its plan the same way, every line a `-` line. | One form in the terminal and in the window. |
| An account is set up when the person's file includes Gluono's file and, on a system with a service manager, the service is registered (`InitPlan::is_set_up`). The window and the command line require an init by this rule alone. | The two steps a package that was installed by hand leaves undone. Without the include, git reaches no service. |
| A set-up account whose Gluono files differ from what this version renders asks nothing. The service writes Gluono's file again at each start, from the sites and its ports, when the file exists. The registration's text stays until the next `gluono init`, which prints and applies it. | The two files are Gluono's own, as their first lines say. The program the registration names keeps its path across an upgrade, so its old text starts the new program. |

### A site's part

A site's part of Gluono's file, the `[credential "https://<host>"]` helper
lines and the `[url "https://<host>/"]` `insteadOf` lines, is rendered only
for a site whose switch `is_used_by_git` is on ([sites.md](../repository/sites.md),
"Whether git uses the sign-in"). `git_hosts` of `git_setup/renderer.rs` is
the one place that picks those sites, and the init's plan and its dialog
show a site's lines by the same rule. The filter, the service's helper and
the rewrite of a moved service's address are rendered whatever the
switches say: they are what an init requires.

| A run of git | With the switch on | With the switch off |
| --- | --- | --- |
| The person's git, an HTTPS address of the site | Gluono's helper, from Gluono's file | the person's helpers, as if Gluono were not there |
| The person's git, an SSH address of the site | rewritten to HTTPS, then Gluono's helper | SSH with the person's keys |
| Gluono's own git (clone, configure's fetch and push, the site LFS check, a clean's fetch), an HTTPS address | Gluono's helper, from Gluono's file and from `GIT_CONFIG_PARAMETERS` | Gluono's helper, from `GIT_CONFIG_PARAMETERS` |
| Gluono's own git, an SSH address | rewritten to HTTPS | SSH with the person's keys, else git's own failure |
| LFS through a storage of Gluono's | the service's helper | the same |

The service writes Gluono's file again, and sets its own git's
`GIT_CONFIG_PARAMETERS` from the sites, at its start, at a sign-in, at an
import and at a change of the switch. The command line sets them for each
run that reaches a site.

### The init a command requires

`gluono repo`, `gluono storage` and `gluono settings`, each subcommand,
require an account that is set up. On an account that is not, on a
terminal, the command prints `Git of this account does not use Gluono.`,
the plan and `Make these changes? [y/N]` to the standard error, and reads
the answer. A `y` applies the plan and starts the service as `gluono init`
does, and the command then runs. Any other answer refuses with
`account_not_set_up`, exit 1, and the command does not run. Under `--dev`
the same holds on the `--dev` root.

| Rule | Reason |
| --- | --- |
| The question is asked only when the standard input and the standard error are both a terminal. With no terminal, or with `--yes`, the command refuses with `account_not_set_up` and asks nothing. | A script, a pipe and the install script have no person to answer. `--yes` answers the command's own question, and `gluono init --yes` is a script's way to set an account up. |
| `init` and `deinit` ask their own question. `serve`, `credential` and `gui` never ask or refuse, nor do `--help` and `--version`. | git and the service manager start `credential` and `serve` with no person to answer, and the window asks in its own dialog. |
| A missing git or git-lfs refuses with `account_not_set_up`. A plan that cannot be read lets the command run. | `gluono init` names the missing program and the command that installs it. The command reports a place it cannot read. |
| The requirement is one function of `cli/init.rs`, `require_init`, called before the command, and it reads the same plan as `gluono init` and the window. | The window and the command line decide nothing alone. |

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Gluono's file of an older Gluono | written again by the service at its start | the same | the same |
| The registration's text of an older Gluono | kept until the next `gluono init` | kept: rewriting a loaded registration boots the running service out | kept |

The program the plan names is this program's console form: `gluono.exe`
beside a `gluonow.exe` that runs the service on Windows
(`Platform::console_program`). git runs the helper with pipes, which a
windowed program does not keep ([window_program.md](../ui/window_program.md)).

| Part of the plan | Linux | macOS | Windows |
| --- | --- | --- | --- |
| The registration's place | `~/.config/systemd/user/gluono.service` | `~/Library/LaunchAgents/com.gluono.service.plist` | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| Its text as it is now | the file | the file | `reg query` of the value |
| The start at login's place | `~/.config/systemd/user/default.target.wants/gluono.service`, the link `systemctl --user enable` makes | `gui/<uid>/com.gluono.service`, the service `launchctl enable` names | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run` |
| No session of the service manager | no registration and no start at login in the plan | the same | never: the `Run` key needs no session |

A Gluono older than 0.1.1 wrote the same places with the command named
`install` in the comments of Gluono's file and of the unit. An init writes
the new text over them. A deinit removes those places as it removes its
own: it finds the include by its two lines and the registration by its
place.

| System | Package manager | Command for git-lfs |
| --- | --- | --- |
| Debian, Ubuntu | apt | `sudo sh -c 'apt-get update && apt-get install -y git-lfs'` |
| Fedora | dnf | `sudo dnf install -y git-lfs` |
| Arch Linux | pacman | `sudo pacman -S --needed --noconfirm git-lfs` |
| openSUSE | zypper | `sudo zypper --non-interactive install git-lfs` |
| macOS | Homebrew | `brew install git-lfs` |
| Windows | winget | `winget install --exact --id GitHub.GitLFS --accept-source-agreements --accept-package-agreements` |

| Rule | Reason |
| --- | --- |
| Both programs go in one command, and one `sudo` covers apt's list update and its install. `sudo` is left out for root. | A person types the administrator password once in a run. A container's apt has no package lists until an update. |
| On Windows a missing git installs `Git.Git`, which includes git-lfs. | Git for Windows installs git-lfs with git, and winget takes one package in a command. |
| A program is missing when it is not on the `PATH`, or when it exits with a failure when asked its version. | macOS with no developer tools has a `/usr/bin/git` that only offers to install them. |
| A system with none of these package managers is refused, and the refusal names the missing programs and what installs them. Gluono installs no package manager. | Installing a package manager changes far more of a machine than git setup. The person reads what to install from the refusal, from a terminal or from an install script. |
| macOS and Windows are refused with `package_manager_missing`, which names their one package manager and the page that installs it: Homebrew from `https://brew.sh`, winget from `https://aka.ms/getwinget`. Linux is refused with `package_manager_unknown`, which names apt, dnf, pacman and zypper and asks for the programs from the system's own package manager. | A Linux system has the package manager of its distribution, and no other can be added to it. |
| `--dev` installs nothing. It names a missing program and goes on. | A checkout changes nothing outside `gluono_dev_root/`. |

`gluono deinit` prints its plan: the include it removes, Gluono's file it
deletes and the service's registration it removes, each line a `-` line.
The rewrite of the named address goes with Gluono's file. It reads a `y`
before it changes anything, or none with `--yes`, and `--dry-run` prints
and stops. It then
stops the service and removes its registration, or stops the service that
runs with none. It leaves `config.json` and `secrets.json` in place, and git
and git-lfs installed.

Every git that Gluono starts runs with `GIT_TERMINAL_PROMPT=0`. A git that
needs a password then fails, and a person sees the failure in the command
they ran.

| Rule | Reason |
| --- | --- |
| Every program Gluono starts, git among them, runs without git's repository-local variables: the list `git rev-parse --local-env-vars` prints, kept as `ENV_GIT_LOCAL_VARIABLES` in `constants.rs`. A variable Gluono sets itself, as the conversion's `GIT_INDEX_FILE`, is set after the removal. | A hook or `git rebase --exec` exports `GIT_DIR` and `GIT_WORK_TREE`. git would then act on that repository, whatever folder Gluono names. A clean would compute its in-use set from the wrong history. |

## What status reads

After the version lines, `gluono settings show` prints git setup:

- Where the include is in the person's file: in place, missing, or not
  the last section.
- For the service's address and each site's address, the helpers git uses:
  `Gluono` when Gluono's helper is the only one, else each helper's command.
- A warning for each generic `credential.helper` git reads after the last
  line of Gluono's file.

It reads them from `git config --global --includes --show-origin --null
--list`. The command lists every setting of the global file and of the files
it includes, in git's order, each with its file. A setting from Gluono's file
has the origin `file:<path of gluono.gitconfig>`. Helpers set for a wider
address pattern, such as `https://*.github.com`, are not in that count.
