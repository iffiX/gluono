# Limitations

Gluono's known limits are the cases it does not guard against and the
things it does not do, as a person meets them. Each row gives
the limit as a fact, what the person sees, what the person can do, and the
page that states the rule. The rule and its reason stay on that page, and a
change of a limit changes that page first.

## Several machines and several writers

The machines of one person share a storage and a site, and nothing else.
No machine locks a storage, and no machine tells another what it changed.

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| Machines do not synchronize. A site, a storage or a local folder added on one machine is on no other. Two accounts of one machine count as two machines. | A push or a clone in a repository whose `.lfsconfig` names a storage this machine lacks fails, and git-lfs prints `This machine has no storage named <name>`. | The person adds the storage under the same name, or moves the sites and storages with `gluono settings export` and `gluono settings import`. An import copies the state of the export's moment. | [product.md](product.md), [export.md](export.md) |
| An expiring token of an earlier sign-in, exported to a second machine, stays valid only on the machine that refreshes it first. A token that does not expire, as GitHub's is, works on both. | The other machine's refresh is refused, and its site turns `sign_in_expired`. | `gluono repo site add` on that machine signs in again. | [export.md](export.md), "What an export holds" |
| A push from one machine can reuse an obsolete object while a clean on another machine moves it. The object is then in the trash while a branch uses it. | The clean and the push both succeed. The first download of the object takes it back from the trash. | Each service takes back what its clones' branches and tags use, at its start and every 24 hours. The object is lost only when, for 30 days, no machine downloads it and no such service runs. | [cleaning.md](../storage/cleaning.md), "Taking back" |
| A clean moves an object that only another machine's unpushed branch uses. | The clean succeeds. That machine's service takes the object back, and each later clean moves it into the trash again, with no loss. | A push of the branch puts the object in use for every clone. Until then, the object stays while that machine runs its service at least once every 30 days. | [cleaning.md](../storage/cleaning.md), "Taking back" |
| Two cleans of one storage at once, from two machines or from the window and the command line, plan the same objects. | Both cleans succeed. Each object ends in the trash once, since the later move finds the source gone and the copy in place. | Neither clean needs a repeat. | [cleaning.md](../storage/cleaning.md), "The move" |
| One machine cleans an object, a push puts it back 30 days later, and the machine cleans it again. A purge on another machine at that moment can delete the new copy. | A download of the object fails with `object_missing`. | A clone whose git-lfs still holds the object uploads it again with `git lfs push --object-id <remote> <oid>`, the remote's name and the object's oid. An upload looks at no trash. | [cleaning.md](../storage/cleaning.md), "Taking back" |
| Two pushes of one object at once both write it. An object's key is its SHA-256, so the later write replaces it with the same bytes. | Both pushes succeed on the S3 and directory kinds. On an SFTP server without `posix-rename@openssh.com`, one of the two writes can fail, and its push fails. | The person pushes again. The second push finds the object stored and sends nothing. | [storage.md](../storage/storage.md), "The SFTP kind" |
| Drive holds two files of one name in one folder. Two machines that write one new path of a Google Drive storage at one moment can each make its folder and its file. | Both writes succeed. Every machine reads the one made first, and the next write of the path deletes the others. | Nothing: an object's key is its SHA-256, so both files hold the same bytes. | [storage.md](../storage/storage.md), "The Google Drive kind" |

## Sites and CI

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| A machine without Gluono's service fetches no object of a repository on a storage, public or private. `.lfsconfig` names `127.0.0.1` of the machine that reads it. | `git clone` prints a `Smudge error` with `connection refused` and exits 128. The working tree stops at the first large file. | `GIT_LFS_SKIP_SMUDGE=1 git clone` checks out each large file as its pointer. | [product.md](product.md), [lfs.md](../repository/lfs.md), "Starting and stopping" |
| A CI job of a site that fetches LFS objects runs on such a machine, so its fetch connects to `127.0.0.1` and fails. No CI job gets the large files. | The job fails at the step that fetches LFS objects, a checkout with LFS or `git lfs pull`. | A job that fetches no LFS object, with `GIT_LFS_SKIP_SMUDGE=1` and no `git lfs pull`, runs with the pointers. | [lfs.md](../repository/lfs.md), "Starting and stopping" |
| A repository on its site's own LFS stays there. Gluono gives it no storage and deletes nothing in the site's LFS. | A storage for it is refused with `site_lfs_fixed`. | Deleting objects from a site's LFS is the site's support's work. | [product.md](product.md), "What Gluono is not" |
| A repository's storage is chosen once, and no step moves its objects to another storage. | Another storage, or site LFS, is refused with `storage_fixed`. | None in Gluono: moving a repository's objects between storages is a migration Gluono does not run. | [product.md](product.md), [configure.md](../repository/configure.md), "The plan" |
| History is never rewritten. Files committed before the configure stay whole in the older commits, and the second commit converts the current versions alone. | A clone still downloads those older files from the site with the rest of the history. | A rewrite of history is the person's own step, outside Gluono. | [configure.md](../repository/configure.md), "The second commit" |
| A machine has one site per host, so a second sign-in on `github.com` replaces the first account. | The first account's repositories leave the list. | Another user account of the machine, with its own service, signs in to the second GitHub account. | [sites.md](../repository/sites.md), "The interface" |
| GitHub is the one site kind. A repository whose remotes name no site of this machine has no prefix, and so takes no storage. | A storage for it is refused with `repository_unknown`. | Site LFS, or no LFS, is still chosen for it. | [configure.md](../repository/configure.md), "The plan" |
| A repository with no local folder on this machine shows the LFS state of its default branch alone. | A repository that uses LFS on another branch alone shows the default branch's state. | A clone with that branch checked out shows its state. | [sites.md](../repository/sites.md), "The LFS state" |

## Storages and cleaning

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| A storage's key is kept in `secrets.json` on every machine that uses it, in no system keychain. | Any program that runs under the account can read the file. | After a lost machine, the person makes a new key at the storage's provider and imports it on the other machines. | [product.md](product.md), [misc/config.md](../../misc/config.md), "Secrets" |
| Each version of a file is stored whole. Gluono has no delta or chunk storage. | A storage grows by the whole size of a file at each edit of it. | A clean moves the obsolete versions to the trash. | [product.md](product.md), "What Gluono is not" |
| A clean runs on a machine with the repository's local clone, after a fetch of every branch and tag. A storage's clean leaves out each repository with no local folder here. | A shallow, partial or single-branch clone, or a failed fetch, stops that repository's clean with its code, as `clean_shallow`. | The person cleans from a full clone that fetches every branch. | [cleaning.md](../storage/cleaning.md), "When there is no clean" |
| A stash, a note or the reflog keeps no object in use, and a clean moves an object only a stash holds. | Within 30 days of the clean, the download that `git stash apply` makes takes the object back. After them, `git stash apply` fails at that object with `object_missing`. | A commit on a branch keeps its objects in use. | [cleaning.md](../storage/cleaning.md), "The sets" |
| The purge deletes an object for good 30 days after it entered the trash. | A machine that needs the object after that gets `object_missing`. A machine whose branches or tags use it takes it back when its service runs within those 30 days. | `gluono repo lfs restore` moves an object back while it is in the trash. | [cleaning.md](../storage/cleaning.md), "Taking back" |
| The lab tests the S3 kind against MinIO alone. Whether B2 and COS accept `UNSIGNED-PAYLOAD` is in neither provider's documentation. | A provider that refuses a request fails the check of `storage add` with the provider's S3 code. | `storage add` saves a storage only after its put, stat, get and delete passed. | [storage.md](../storage/storage.md), "The providers" |
| The SFTP kind reads no SSH agent and no `~/.ssh/config`, so it knows no alias and no jump host. | A host reached through an alias or a jump host alone does not connect. | The host and the user are typed as the server knows them, with a password or a key file. | [storage.md](../storage/storage.md), "The SFTP kind" |
| A Google Drive storage's sign-in ends when Google refuses its refresh token. While Google's app for Gluono is in Testing, Google ends every sign-in 7 days after it was made. | The storage's row shows `drive_sign_in_expired` with **登录**, and git-lfs gets status 502 with the same code. | **登录** on the row, or `gluono storage sign-in <name>`, signs in again with the storage's Google account. | [storage.md](../storage/storage.md), "The Google Drive kind" |
| Google limits the requests of one account in each minute. Each object of a Google Drive storage costs several requests, and a request that meets the limit waits up to a minute before its next attempt. | Many small objects move slowly. The lab measured 1,000 objects of 4 KiB on one account: a push in 621 s and a fresh clone in 120 s. | Nothing: the transfer goes on after the wait. | [storage.md](../storage/storage.md), "Requests, timeouts and retries" |
| git-lfs prints a refused signed address whole, and anyone with the address sends its one request for 3,600 seconds. | git-lfs's output shows the address with its signature. | The address expires after its hour. The service's log holds no signed address. | [lfs.md](../repository/lfs.md), "The lifetime of an action" |

## The service, the window and the command line

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| Each LFS transfer of a repository on a storage goes through this account's service. While it is stopped, a clone, a checkout or a push of a large file fails. | git-lfs prints `connection refused`, and `git clone` exits 128. | `gluono serve`, the window or a login starts the service. | [lfs.md](../repository/lfs.md), "Starting and stopping" |
| On Linux the service runs while the account has a session. Gluono never runs `loginctl enable-linger`, so a job with no session, as a cron job, finds no service. | The job's git-lfs prints `connection refused`. | The person runs `loginctl enable-linger` once. | [packaging.md](packaging.md), "The Linux systems" |
| On a Linux system with no systemd, or an account with no session of its service manager, nothing starts the service after a restart. | The first LFS transfer after the restart fails. | `gluono serve` starts it. | [window_program.md](../ui/window_program.md), "The service's registration" |
| While an account's service is stopped, a program of another account that binds its port receives the machine key from this account's git. | No message appears. | The person runs git only while the service runs, and git then sends the key to the service alone. | [lfs.md](../repository/lfs.md), "Who can call" |
| The service has no route of LFS locks, so Gluono offers no file locking for a team that edits one binary file. | `git lfs lock` gets the service's 404. | The person uses Perforce, or a site's own LFS locks. | [product.md](product.md), "What Gluono is not" |
| git-lfs drops a request after 30 s with no byte in either direction. Through the relay, an upload's last bytes reach a slow storage after git-lfs sent them, and a download batch that waits on a storage's rate limit returns nothing in the meantime. | git-lfs sends the request again, and the push or the clone ends right. A push of four objects of 50 MiB to Google Drive sent 262 MB for 210 MB. | `git config --global lfs.activitytimeout 300` gives git-lfs 300 s. | [lfs.md](../repository/lfs.md), "The lifetime of an action" |

## Packages and systems

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| The packages have no developer's signature. The macOS programs are signed ad hoc with no certificate, and the MSI is not signed. | A package downloaded in a browser shows macOS's **"Gluono" Not Opened** or Windows' **Windows protected your PC**. | The install commands download with no browser and check each package against `SHA256SUMS` of the same release. | [packaging.md](packaging.md), "How each package is built" |
| The window runs on x86_64 Ubuntu 22.04 and newer, Debian 12 and newer, the current Fedora, macOS, and x86_64 Windows. | `install.sh` installs the tar, with no window, on any other Linux. `install.ps1` stops on Windows of another architecture. | On Linux, the command line and the service do what the window does. | [packaging.md](packaging.md), "The Linux systems" |
| An upgrade or a removal ends every account's window and service with no request to quit, and opens no window again. | The window closes during the install. | The person opens the window again. `gluono init` or the next login starts the service. | [packaging.md](packaging.md), "A running Gluono at an upgrade and a removal" |
| An uninstall leaves `config.json`, `secrets.json` with every token and key, the log, git and git-lfs. Every other account's git setup stays and names a program that no longer exists. | A later install finds the same sites and storages. | The person deletes the configuration root by hand, and each other account runs `gluono deinit` before the removal. | [packaging.md](packaging.md), "What an uninstall leaves"; the roots in [files.md](files.md) |

## Older versions

| Limit | What the person sees | What the person can do | Rule in |
| --- | --- | --- | --- |
| A sign-in made with Gluono 0.1.0 holds no `workflow` scope. | A push of a file under `.github/workflows/` fails with GitHub's line `refusing to allow an OAuth App to create or update workflow`. | `gluono repo site add github` signs in again and replaces the token. | [sites.md](../repository/sites.md), "A sign-in without the workflow scope" |
