# The product

Gluono is a program for one person's machines that sets up the git already
installed there, so that a repository's large files live in a storage the
person chose and plain `git add`, `git commit` and `git push` keep working.
It runs as a desktop program with a window and a tray, or headless with a
command line, and both are the same service.

## What it does

| Function | What the person gets |
| --- | --- |
| Git setup | git and git-lfs present, sign-in to each site through one credential helper, and a site's SSH addresses carried over HTTPS, so a new machine needs no SSH key. |
| Large files | A repository's LFS objects in an S3-kind storage, a directory, an SFTP server or a folder of Google Drive, through the standard LFS protocol and a service on the machine itself. |
| Cleaning | Obsolete objects listed, moved to a trash and deleted for good after 30 days. A site's own LFS deletes nothing. |
| Public download | Planned for 0.3.0, and no earlier version shows anything of it. A switch of a public repository on an S3-kind storage. The first repository switched on deploys a read-only Worker for its storage in the person's own Cloudflare account, and anyone with git-lfs alone fetches the files. |

## What is settled, and why

The mechanisms behind these rows (the routes, the object layout, the lines
written into git's configuration, the window's pages) are drafted in the work
file `tmp-docs/0.1.0.md` and move into pages of their own beside this one as
each is built.

Each row is settled. A change to a row is a change of
the product and is asked first.

| Rule | Reason |
| --- | --- |
| Gluono configures the system's git and git-lfs and replaces neither. It installs them through the system's package manager when one is missing. | Editors, AI tools and CI all call the system's git. A bundled git would also make git's security releases Gluono's to ship. |
| The daily commands stay git's own. Gluono adds no command a person runs between an edit and a push. | git-annex and DVC were looked at and refused for this: `git annex add` and `dvc add` in place of `git add`, and a second push. |
| The transfer protocol is standard Git LFS. A repository's whole configuration is its committed `.lfsconfig` and `.gitattributes`. | Every site, editor and tool knows an LFS pointer, and a clone carries its own configuration. |
| One service runs for each account of a machine, on `127.0.0.1`. There is no central server, and machines do not synchronize. A new machine is set up again, by hand or from an export. | A central server is a machine that must stay on and reachable, and the local service is neither. Several accounts of one machine each use Gluono, and nothing is shared between them. |
| A storage's key is kept on each machine that uses it. | The cost of the row above, accepted: a lost machine means a new key at the storage's provider and an import on the other machines. |
| `.lfsconfig` names a storage by its name and a prefix, `http://127.0.0.1:23245/s/<storage>/<prefix>`, as `http://127.0.0.1:23245/s/r2-main/acme/atlas` for a GitHub repository and `http://127.0.0.1:23245/s/r2-main/gitlab.com/acme/design/atlas` for a GitLab project, and never an address, a bucket or a key. | The file is committed. A storage's name is the one thing every machine of the person holds equal, and an export carries it. |
| A repository's storage is chosen once. No window and no command changes it. | Moving a repository's objects between storages is a migration nobody asked for, and the address in an old commit stays valid for ever. |
| A repository uses its site's own LFS when it tracks patterns, its `.lfsconfig` names no storage, and the site's LFS holds an object a branch of the site uses. Gluono shows that and manages nothing there. Tracked patterns with nothing on the site are no LFS, and take a storage. | A repository of text and a few pictures stays on its site's LFS, far under the account's 10 GiB. A repository with patterns that was never pushed read as site LFS and could take no storage. |
| A storage kind is anything that puts, gets, stats, lists and deletes an object by name. 0.1.0 has the S3 kind (R2, S3, MinIO, B2, COS, OSS) and the directory kind; 0.2.0 adds the SFTP kind and the Google Drive kind. | The service is local, so a kind with no signed address is carried by the service itself. The SFTP kind connects from inside the program and signs in with a password or a key file the person names ([storage.md](../storage/storage.md), "The SFTP kind"). |
| A Google Drive storage is a folder at the top of My Drive of the person's Google account, with the scope `drive.file` and no other. Each storage has its own sign-in, through Google's device flow with a one-time code. | `drive.file` reaches the files Gluono made alone, and Google grants it to an app without a review. Two storages can be two accounts, since each has a sign-in ([storage.md](../storage/storage.md), "The Google Drive kind"). |
| The Google client's id and secret are compiled into the packages from the build's environment, and are in no file of the repository. | Google refuses a refresh without the client secret, so the program needs it, and a file of the repository reaches every clone. |
| Every transfer of a Google Drive storage goes through the service, and Gluono gives git-lfs no address of Google's. | An upload's session address is a credential for a week, and a download needs the access token, which stays in the service. |
| Public download is a setting of a repository, never of a storage, and exists for the S3 kind alone. Every other kind leaves the switch disabled, with the reason under it. | A Worker signs an address and moves no bytes. A directory or an SFTP server needs a server and bandwidth of the person's own, which Gluono does not run. The function is built in 0.2.0, and 0.1.0 shows nothing of it. |
| A machine without Gluono fetches no LFS object of a repository. | The address in `.lfsconfig` is that machine's own loopback. Accepted with the local service. |
| A site is added by signing in through the browser, with a one-time code the site's own page takes. A site kind that offers no such sign-in takes a token. Gluono is git's credential helper for that site's host, and rewrites the site's SSH addresses to HTTPS, while a switch of the site, on by default, says so. A host that is no site of Gluono's is left as it is. | A site is a sign-in button and never a token field. The token the sign-in returns lists the repositories and signs git in. A repository on a host with SSH alone keeps working as before. |
| Configuring a repository is one commit in the person's local clone, of `.lfsconfig` and the `.gitattributes` files it changes alone, with a message the person can edit. | The commit has the person's signature and hooks, on every site alike, and nothing else of the working tree is in it. Its author and committer are the person's when git has an identity the person configured. With none, they are Gluono's. A new machine has no `git config`. |
| History is never rewritten. Files already committed are converted by a second, separate commit of their current versions when the person asks. | A rewritten history breaks every other clone. |
| The window and the command line do the same things. | A headless machine is a full machine. |
| The program is Rust: one command-line program, `gluono`, that is the service and the command line, and one window program on Tauri 2. The page is plain HTML, CSS and JavaScript, and the Worker is plain JavaScript. | One program file runs on Linux, macOS and Windows with no interpreter to install. Rust is a native language with an official OpenHarmony target, a system kept in view. Tauri draws through the same three system web views (WebKitGTK, WebView2, WKWebView) and provides the tray, the installers and the update. |
| There is no website and no domain. The README and GitHub Releases are the whole distribution. | A small tool. |
| On Linux the window runs on x86_64 desktops with systemd: Ubuntu 22.04 and newer, Debian 12 and newer, the current Fedora. Any other Linux gets the command line and the service from a static archive. On a system with no systemd, the install starts the service once, and after a restart the person runs `gluono serve`. The tiers are in [packaging.md](packaging.md), "The Linux systems". | The window needs WebKitGTK 4.1, which arrives with Ubuntu 22.04 and Debian 12, and the start at login needs systemd. |

## Names that are fixed

One name per thing, in the code, the page, the command line and the
documents. The Chinese column is the page's wording.

| Name | 中文 | Is |
| --- | --- | --- |
| site | 托管平台 | One account on one git hosting service: its kind (`github`, `gitlab`, `gitea`, `cnb`), its host, the account's name and the token its sign-in returned. |
| repository | 仓库 | A repository of a site, with the local clone's folder once the person has pointed at it. |
| storage | 存储 | One configured place for LFS objects: a name, a kind, the kind's address and its key. |
| storage kind | 存储类型 | `s3`, `directory`, `sftp`, `google_drive`. |
| prefix | 前缀 | The path under which one repository's objects lie in a storage, from the site the repository is configured from: `<account>/<repository>` on GitHub, and on any other site its host, then the path, as `gitlab.com/<group>/<subgroup>/<project>`. A prefix of two parts is GitHub's; one of three parts or more starts with a host Gluono knows. No window shows it as a field and nothing edits it. |
| tracked patterns | 跟踪规则 | The lines of `.gitattributes` that hand files to LFS: `*.blend`, `assets/**`. |
| site LFS | 平台 LFS | The LFS a site hosts itself, used by a repository whose objects that LFS holds. |
| in use | 在用 | An object a branch tip, a tag or the commit a worktree has checked out points at. |
| obsolete | 过时 | An object only older commits point at. |
| clean | 清理 | Moving obsolete objects to the trash. |
| trash | 回收站 | Where a cleaned object waits 30 days before it is deleted. |
| public download | 公开下载 | The Worker that lets anyone fetch the objects of a public repository. |
| forget | 忘记 | Dropping a storage's configuration and key from this machine. The storage's objects stay, and other machines are untouched. Gluono never deletes a storage's objects in use. |
| service | 服务 | An account's process on `127.0.0.1`, at the address repositories name, `127.0.0.1:23245`, or at the port the account's `config.json` records. |
| export, import | 导出, 导入 | One passphrase-encrypted text that carries the sites and the storages to another machine. |
| init, deinit | 初始化 | Setting this account's git up to use Gluono and starting this account's service, `gluono init`, and removing both, `gluono deinit`. The package installs the programs once for the machine. |

The product's name is Gluono. A Chinese text calls it 胶子, and keeps Gluono where it is what a screen shows or a person
types: the program's name, a path, an address. The command is `gluono`.

## What Gluono is not

| Not | Use instead |
| --- | --- |
| A version control system, or a second set of commands | git |
| Delta or chunk storage: each version of a file is stored whole, as LFS stores it | none here |
| File locking for a team that edits one binary file at once | Perforce, or a site's LFS locks |
| A dataset or pipeline tool | DVC |
| A way to delete what already lies in a site's own LFS | the site's support |
| Creating or deleting a repository on a site | the site itself |
