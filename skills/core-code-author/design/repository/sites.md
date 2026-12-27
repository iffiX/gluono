# Sites

A site is one account on one git hosting service, signed in through the
browser with a one-time code. This page gives the interface of a site kind,
the sign-in, the life of the token it returns with the lock around a
refresh, a sign-in that ended and a sign-in without the scope of workflow
files. It then gives where a repository's LFS state is read, and the
request that checks whether the site's LFS holds a repository's objects.
The check of a local folder and the cache of what a site answered come
last. The files that store
a site and its token are in [misc/config.md](../../misc/config.md).

## The interface

A site kind is one file of `gluono/core/src/sites/` that implements the trait
`Site` of `site.rs`. The kinds are `github`, in `github.rs`, and `gitlab`,
in `gitlab.rs`, for gitlab.com alone. `site_http.rs` holds what both send
alike: the question to a site's LFS, the next page of a listing, the
scopes and the rate headers.

| Method | Returns |
| --- | --- |
| `host` | The host, `github.com` or `gitlab.com`. |
| `revoke_address` | The site's page where the person revokes Gluono's access. |
| `start_sign_in` | The one-time code and the page where the person enters it. |
| `finish_sign_in` | The token, after polling until the person enters the code. |
| `refresh` | A new token for a refresh token. |
| `account` | The account's name, and the scopes the site names for the token. |
| `repositories` | The account's repositories, each with its path, whether it is public, its revision, and whether the site refuses a push of a pointer its own LFS lacks. |
| `tree` | The files of a repository's default branch, every folder's, each with its blob's id, its size or whether the site names it an LFS pointer, and whether the site cut the listing short. |
| `blob` | The text of one blob of a repository, by its id. |
| `lfs_holds_any` | Whether the site's LFS holds at least one of a list of LFS objects of a repository. |
| `is_lfs_check_on` | Whether the site refuses a push that adds a pointer whose object its own LFS lacks: a GitLab project's `lfs_enabled`, and `false` on GitHub. |
| `turn_off_lfs` | Turns that check off: `PUT /projects/:id` with `lfs_enabled=false` on GitLab, nothing on GitHub. |

| Rule | Reason |
| --- | --- |
| `site.rs` holds the one table from a kind's name to its host and its implementation. No other file names a kind. | A kind is added by adding a file ([repository_tree.md](../general/repository_tree.md)). |
| A machine has one site per host. A second sign-in on a host replaces the first. | git's credential protocol names a host, and Gluono returns one token for it. |
| Signing out is `gluono repo site remove`. It drops the site and its token on this machine, then prints the site's page that revokes Gluono's access. | Revoking an OAuth app's grant needs its client secret, and Gluono has none. |
| A kind's API and web addresses are constants of `constants.rs`. Under `--dev`, `GLUONO_DEV_GITHUB_API_ADDRESS` and `GLUONO_DEV_GITHUB_WEB_ADDRESS` replace GitHub's, and `GLUONO_DEV_GITLAB_API_ADDRESS` and `GLUONO_DEV_GITLAB_WEB_ADDRESS` GitLab's. | A test of the built program runs against the fake GitHub and the fake GitLab of `gluono/core/tests/fakes/`, and an installed Gluono reads none of the variables. |
| A repository's path on GitHub is `<account>/<name>`, two parts. On GitLab it is the project's full path, its groups then its name, of two parts up to 21: a group nests 20 deep. `site_kind_takes_path` of `site.rs` tells the counts each kind takes, and every command, route, row and file takes such a path. | GitLab's subgroups put a project any number of groups deep. |
| A command that names a repository takes its path, or its host then its path, as `gitlab.com/acme/atlas`. The host names the site. Without it, the site is one whose kind takes that many parts, the one whose account is the path's first part, else the first. `site_of_repository` of `site_registry.rs` decides it. | `acme/atlas` can be a repository of each of two sites, and the host tells them apart. |

## Signing in

GitHub's sign-in is its device flow, through the OAuth app Gluono. The app's
client id is `GITHUB_CLIENT_ID` of `constants.rs`. It is no secret, and the
app has no client secret.

1. Gluono posts the client id and the scopes `repo workflow` to
   `/login/device/code`.
1. `gluono repo site add` prints the code and the address for the person.
1. Gluono polls `/login/oauth/access_token` at the interval GitHub names.
1. After `slow_down`, the wait is the interval the answer names, else the
   last interval plus five seconds.
1. `access_denied` ends the sign-in with the code `sign_in_denied`.
   `expired_token`, or the code's lifetime running out, ends it with
   `sign_in_code_expired`.
1. A token answer is followed by `GET /user`, which names the account.
1. The site enters `config.json` with its scopes, and its token enters
   `secrets.json`.

GitLab's sign-in is its device flow, through the OAuth application Gluono
of gitlab.com, a public application with no secret. Its id is
`GITLAB_CLIENT_ID` of `constants.rs`. Gluono posts the id and the scopes
`api read_user read_repository write_repository` to
`/oauth/authorize_device`, polls `/oauth/token` as above, and names the
account with `GET /api/v4/user`. The scope `api` lets the plan turn a
project's LFS off, and the other three let git clone and push.

The scope `repo` is the narrowest one with which an OAuth app clones and
pushes a private repository. GitHub rejects a push of a commit that adds or
changes a file under `.github/workflows/` from an OAuth token without the
scope `workflow`. Gluono posts that scope as well, and a repository's
workflow files are then pushed like any other file.

| Rule | Reason |
| --- | --- |
| A site's scopes are the token answer's `scope`, else the `X-OAuth-Scopes` header of `GET /user`. GitHub separates them with commas. | They are what GitHub granted. The person can grant fewer than Gluono posts. |
| A sign-in that stores no scopes leaves `scopes` out of the site in `config.json`. | Gluono 0.1.0 stored none. |
| GitLab's scopes are the token answer's `scope`, separated by blanks. | That answer is the one place GitLab names them. |

## The token's life

GitHub answers a sign-in in one of two shapes, and Gluono stores what the
answer holds. With expiring tokens, an earlier setting of the app,
the access token lasts 8 hours and comes with a refresh token of about 182
days. With tokens that do not expire, the app's setting now, the answer
has no refresh token and no lifetime. Such a token is used until the site
rejects it.

| Field of `secrets.json` | Holds |
| --- | --- |
| `token` | The access token git and the API sign in with. |
| `refresh_token` | The token that renews `token`. Absent for a token that does not expire. |
| `expires_at` | When `token` ends, in seconds since the Unix epoch. Absent for a token that does not expire. |

GitLab's access token lasts 2 hours and always comes with a refresh token.
A refresh sends no secret, returns a new pair, and revokes the old pair at
once. A refused refresh, `invalid_grant`, ends the sign-in as GitHub's
`bad_refresh_token` does. git and GitLab's LFS sign in with the user
`oauth2` and the token as the password.

| Rule | Reason |
| --- | --- |
| A token is refreshed when it ends within 30 minutes, before Gluono returns it. A git operation that fails is never the trigger. | A refresh ends the old token at once. A token renewed mid-push breaks the push. |
| A refresh replaces both tokens. | GitHub and GitLab end the old access token and the old refresh token at the refresh. A sign-in against each showed it. |
| A refused refresh drops the token and keeps the site in `config.json`. Its state becomes `sign_in_expired`, and nothing retries until `gluono repo site add` signs in again. | `bad_refresh_token` and `invalid_grant` are final: the refresh token is past its life, was used once already, or the person revoked the app. |
| A refresh that fails to reach GitHub drops nothing. It returns the current token while that token has not ended, and the request's error after. | A network fault says nothing about the token. |
| When the API rejects a token, Gluono reads the secrets again in the lock. A different stored token is used. Else a stored refresh token renews it, and without one the token is dropped. | Another process can refresh between the read and the request. |
| When git finds a site's token rejected, it runs `gluono credential erase` with it. Gluono sends `GET /user` with that token, and a rejection there follows the row above. A token that is no longer the stored one sends no request. | A revoked token fails first at a clone or a push, and the erase is the one call git makes to the helper then. |

## The lock

A refresh runs inside a lock that works between processes. The service, the
command line and git's credential helper can each need a token at one
moment. Two refreshes with one refresh token leave the site with no valid
token. GitHub and GitLab refuse the second, and the first one's answer can
still be unwritten. GitLab's refresh comes due every 2 hours and revokes
the old pair at once, so its refresh runs under this same lock.

The lock is the file `config.lock` in the configuration root, held through
`File::lock` of Rust's standard library. It takes `flock` on Linux and
macOS and `LockFileEx` on Windows, and the system releases it when its
process ends. A second process waits for it. The holder does this:

1. It takes the lock.
1. It reads `secrets.json` again.
1. It returns the stored token when that token no longer ends within the
   margin, since another process refreshed it.
1. It refreshes, and replaces `secrets.json` whole before it lets go.

| Rule | Reason |
| --- | --- |
| Every change to the sites in `config.json` or to the tokens in `secrets.json` takes the lock: a sign-in, a removal, a refresh, a dropped token. | A writer outside the lock can replace the file with a copy read before a refresh, and the refreshed token is lost. |
| `site_token_for_host` returns the token git uses for a host. With no refresh due it reads `config.json` and `secrets.json`, takes no lock, sends no request and starts no async runtime. | git starts its credential helper on every operation. A read with no lock sees a whole file, since each write replaces the file whole ([misc/config.md](../../misc/config.md), "Writing"). |

## A sign-in that ended

A site's state is `sign_in_expired` while `secrets.json` stores no token for
it, and `ok` otherwise. The token is gone when the site refused a refresh,
when the API rejected a token that no refresh renews, or when the file
lacks it. A site that cannot be reached, with no network or a 5xx answer,
keeps its token and stays `ok`, and its failure is `site_unreachable`.

| Rule | Reason |
| --- | --- |
| A site whose sign-in ended gets no request until `gluono repo site add` or the window's **添加托管平台** signs in again. Its list is the one the machine last read. | The site refused the token, and every request with it fails the same way. |
| A clone of its repository, and a configure that pushes in its local folder, are refused with `sign_in_expired` before anything changes. | Each needs the site, and a refusal at the start leaves no half-made folder or commit. |
| On the command line, every command of its repositories is refused with `sign_in_expired` before anything is read or written: `gluono repo clone`, `gluono repo folder`, and each of `gluono repo lfs show`, `set`, `clean`, `versions` and `restore`, with or without `--push` or `--dry-run`. A command run in a folder takes the site of the folder's recorded repository, else of its first remote on a site's host. | The window greys the site's rows and leaves nothing of them to press, and the command line matches it. |
| `gluono repo list`, `gluono repo site list`, `add` and `remove`, and every command under `gluono storage` and `gluono settings` still run. A folder whose remotes name no site of this machine is no signed-out site's. | They name no repository of the site, and `gluono repo site add` is the way back in. |

## Whether git uses the sign-in

A site has the switch `is_used_by_git` in `config.json`, on unless the file
says `false`.
While it is on, Gluono's git configuration file gives git Gluono's
credential helper for the site's HTTPS address and the HTTPS address in
place of the site's SSH ones ([git_setup.md](../general/git_setup.md)). While it is
off, the file names the site nowhere, and the person's own SSH keys and
credential helper serve the host. `set_site_used_by_git` of
`sites/site_registry.rs` sets it, and the service and the command line
both call it, then render Gluono's file again.

| Rule | Reason |
| --- | --- |
| The switch is on for a new site and for a configuration written before it. A file writes the field only when it is off. | The two required parts of an init stay, and a site that says nothing keeps 0.1.0's behaviour. |
| A new sign-in of the site keeps the switch. | The person set it for the host, and a sign-in replaces the token alone. |
| LFS through Gluono's storages is the same either way. | It goes through the service's address, whose helper is required. |
| Gluono's own git runs, a clone, a configure's fetch and push, the check of the site's LFS and the fetch of a clean, get Gluono's helper for every site's HTTPS address with the switch on or off, through `GIT_CONFIG_PARAMETERS` (`site_helper_settings` of `git_setup/renderer.rs`). An SSH address is not rewritten for them while the switch is off: it uses the person's SSH keys, and a machine with none fails with git's own words. | Gluono's own runs keep working with the switch off, and otherwise go where the person's git would go. |
| The window's card has the slider **git 使用此登录** at the right end of its title row. `gluono repo site git <host> on|off` sets it after one question, and `gluono repo site list` ends the site's line with `git does not use this sign-in` while it is off. | One switch in both places. |
| The line **推送工作流文件要重新登录** shows with the switch off too. | A configure's push is Gluono's own run, which uses the sign-in whether git does or not. |

## A sign-in without the workflow scope

A signed-in GitHub site lacks the workflow scope when its stored scopes
lack `workflow`, or when it stored none, as a sign-in of Gluono 0.1.0 did.
A kind with no such scope, GitLab, never lacks it: `site_kind_workflow_scope`
of `site.rs` names the scope of each kind. The
one function that tells is `is_workflow_scope_missing` of
`sites/site_registry.rs`. The service and the command line both call it.

| Rule | Reason |
| --- | --- |
| The site's state stays `ok`. Its repositories, its clones and every push of other files work as before. | The token works for everything but a workflow file. A token of 0.1.0 does not expire. |
| The window's card shows the amber line **推送工作流文件要重新登录** under its title row, and the person signs in again with the window's **添加托管平台**. `gluono repo site list` and `gluono repo list` print the site's line ending `workflow files need a new sign-in`. | The person sees the cause on the site's card and on the site's line. |
| A site whose sign-in ended shows its expired sign-in alone. | One reason per site, said once. |
| A second sign-in, the window's **添加托管平台** or `gluono repo site add`, replaces the token and the scopes, and adds no second site. | A machine has one site per host. |
| GitHub rejects a push of a workflow file with its line `refusing to allow an OAuth App to create or update workflow`. A configure's push it rejects so ends in `workflow_scope_missing` with the host, the kind and the file, and the commits stay. | The person reads the cause and the remedy in place of git's last line. |
| A push the person runs in a terminal prints git's own line. | Gluono runs no part of that push. |

## The LFS state

A repository's LFS state follows from its `.lfsconfig` and the tracked
patterns of its attributes files, as [product.md](../general/product.md) settles. The
parsers are in `gluono/core/src/lfs/`. `lfs_config.rs` reads git's configuration
format and `git_attributes.rs` the lines of one attributes file.
`attribute_files.rs` joins the tracked patterns of every file.

| State | When |
| --- | --- |
| no LFS | No `.lfsconfig` address of Gluono's service on `127.0.0.1`, and either no tracked pattern or a site's LFS that holds no object of the site's branches. An address of any other LFS server counts as none. |
| site LFS | Tracked patterns, no `.lfsconfig` address of Gluono's service, and a site's LFS that holds at least one object a branch of the site uses. |
| a storage | `lfs.pushurl`, else `lfs.url`, is `http://127.0.0.1:23245/s/<storage>/<prefix>`. The storage's name and the prefix come from it. |
| unknown | The site's files could not be read whole, and no local folder gives the state. A local folder gives it while it has tracked patterns and branches of the site, and no stored answer of the site's LFS applies. |

| Rule | Reason |
| --- | --- |
| A repository with a local folder on this machine takes its state from the folder. Its working tree gives `.lfsconfig`, and git names the attributes files. Any other repository's state is read from the site, at its default branch. | The local clone is what the person changes, and the site is the only copy of a repository with no clone. |
| A local folder's attributes files are each `.gitattributes` that `git ls-files --cached --others --exclude-standard` lists, read from the working tree, and `.git/info/attributes`. | git applies each of them. An untracked `.gitattributes` acts on the next `git add`. The listing takes 0.05 s on 100,000 files. |
| A site's attributes files are each `.gitattributes` of one listing of the default branch's whole tree. Each is read by its blob's id. `.lfsconfig` is the top folder's. | One request lists every folder. A read by blob id gets the version the listing named, and git-lfs reads `.lfsconfig` of the top folder alone. |
| A repository with no local folder is read at its default branch, never at another branch. A clone's state is its checked-out branch's. | Reading every branch of every repository has no bound on its requests. A person who uses LFS on another branch alone sees the state once the clone has that branch checked out. |
| A site that cuts the tree's listing short, or a tree with more than 20 `.gitattributes`, `SITES_ATTRIBUTE_FILES_MAX`, gives the state unknown, never no LFS. | The state of a tree read in part is a guess. The bound caps one repository at 22 requests. |
| A tracked pattern is a line of an attributes file whose last filter is `filter=lfs`, set directly or through a macro. A later line of the same file and pattern that unsets the filter drops it. | git applies the last line that names an attribute. |
| A macro counts when the top folder's `.gitattributes` or `.git/info/attributes` defines it. A definition in a sub-folder's file counts for nothing. | git takes macro definitions from those files alone, and warns of any other. |
| A pattern of a sub-folder's file applies under that folder. A file then counts under the deepest file's last line that names its filter, and a line of `.git/info/attributes` wins over all. | git's order of precedence. A line that unsets a parent's pattern under a sub-folder takes that folder's files out of the parent's pattern, and the parent's pattern stays tracked. |
| A pattern of the top folder's `.gitattributes` is shown as it is. Any other is shown with its folder, as `*.bin (assets/)`, or with `.git/info/attributes`. | Two files' `*.bin` are two lines the person tells apart. |
| `lfs/attribute_files.rs` is the one reader of a clone's tracked patterns. The state, the window's patterns, `gluono repo lfs show`, `gluono repo lfs set`, the plan and the figures all take them from it. | One reader keeps the window and the command line in agreement. |
| The port in the address is the port repositories name, 23245, and 23246 under `--dev`. The account's own port, when its service moved, makes no address Gluono's. An installed Gluono reads a repository configured from a checkout as site LFS or no LFS. | Every repository names 23245 under every account, and Gluono's git file rewrites it to the account's port ([git_setup.md](../general/git_setup.md)). A repository configured from a checkout names the checkout's port, and is a draft. |

### Whether the site's LFS holds the objects

Tracked patterns with no address of Gluono's service say only that git-lfs
sends the objects to the site's LFS. They are site LFS once that LFS holds an object
the site's branches use. A repository whose patterns were never pushed, or
were pushed while a dead `lfs.url` sent the objects nowhere, has no LFS,
keeps its patterns, and takes a storage. `sites/site_lfs.rs` holds the one
reading, and the window, `gluono repo list`, `gluono repo lfs show` and the
plan all call it.

| Rule | Reason |
| --- | --- |
| The site's branches of a local clone are the remote-tracking branches of each remote whose address names the repository. A clone with none has no LFS, with no request. | A clone with no branch of the site has put nothing in the site's LFS. |
| The question is git-lfs's batch request, a `download` of the objects to `https://<host>/<path>.git/info/lfs/objects/batch`, with the token as the password of the user `x-access-token` on GitHub and `oauth2` on GitLab. An object the answer gives an action and no error is held. | It is the request git-lfs itself sends before a download. |
| A 404 of GitLab's endpoint, a project whose LFS is off, holds none. | GitLab answers that page for no project LFS, and the objects of a project with its LFS off are not served. |
| A request names at most 100 objects, `SITES_LFS_OBJECTS_PER_REQUEST`, and the requests stop at the first object held. The answer's addresses are read for their presence alone, and never printed, logged or stored. | One held object settles the state. An action's address is signed and lets anyone download the object. |
| A 401 of the LFS endpoint is a failed request, and no token is renewed or dropped for it. | Only the API tells that the site rejected a token ("The token's life"), and a token that does not expire is gone once dropped. |
| A refresh sends one request per local clone, about the first 100 objects of its branch tips, when no stored answer applies. Tips whose trees hold no LFS pointer store that the site holds none, with no request. `site_lfs.json` of the cache root stores the answer with the tips and the object held. | A refresh has a bound per repository, and the tips are what a clone checks out. |
| A stored answer that the site holds an object names that object, and the listing applies it at any tips of that folder and repository. A refresh whose tips moved lists the pointers of the tips' trees. With the object among them it stores the answer again with the new tips and sends no request. Without it, it asks as with no answer. One that it holds none applies at its own tips alone. | A push of the person's own keeps site LFS with no request, and a push can add the first object. Once every branch that used LFS objects is deleted, the site holds objects no branch uses, and the repository takes a storage. |
| The listing of the state sends no request. Without a stored answer that applies, the state is unknown, and `gluono repo lfs show` prints `LFS state unknown`. | The window draws the state many times a refresh, and `gluono repo lfs show` stays offline. |
| A plan that gives such a repository a storage checks exactly: it fetches each remote of the site, then sends every object the site's branches reach. A fetch or a request that fails refuses the plan with `site_unreachable` and the host, before anything is written ([configure.md](configure.md), "The plan"). | A storage chosen on a guess leaves the site's objects behind for good. |
| A repository with no local folder and tracked patterns reads one file of its default branch. It is the first of 126 to 145 bytes, the sizes of an LFS pointer, or the first GitLab names a pointer, that is no attributes file and no `.lfsconfig`. No such file gives no LFS. A file that is no pointer, or a request that fails, gives site LFS, and a pointer is checked with one request. | A pointer in the tree is the one sign of an upload that one request checks. Reading every pointer of a tree has no bound. |

### What a refresh costs

On GitHub, a refresh of a site costs one request per 100 repositories for
the listing. A repository with no local folder that changed since the last
read costs one request for its tree and one per `.gitattributes`. A top
`.lfsconfig` costs one more, and a tree with tracked patterns and a file of
a pointer's size costs two more. A local clone whose tips moved costs one
request when its stored answer is that the site holds none. It also costs
one when the object the site held is one no tip's tree points at any more.
Otherwise it costs none. GitHub answers a cut listing when the tree passes
100,000 entries or 7 MB.

| 100 repositories with no folder, each with a top `.gitattributes`, 10 with `.lfsconfig`, 90 with a pointer-sized file | Requests |
| --- | --- |
| The first refresh | 391 |
| A refresh with no repository changed | 1 |

GitHub allows a signed-in account 5,000 requests an hour, and 900 points a
minute, one point a `GET`.

On GitLab, the listing costs two requests per 100 projects: the REST page
of `GET /projects` with `membership=true` and `min_access_level=30`, and
one GraphQL query of the head commit of each project's default branch. A
project's revision is its default branch and that commit, never
`last_activity_at`, which GitLab updates at most once an hour. A project
with no local folder that changed costs one GraphQL request per 100 files
of its tree, with each file's size left out and each pointer named, and
the same requests as on GitHub after it. A tree of more than 20 pages,
2,000 files, is read as cut short.

| 100 projects with no folder, each with a top `.gitattributes`, 10 with `.lfsconfig`, 90 with a pointer | Requests |
| --- | --- |
| The first refresh | 392 |
| A refresh with no project changed | 2 |

A run of the fake GitLab with 20 such projects counted 80 and 2. GitLab
allows an account 100 API requests a minute. One process sends at most
90 a minute, `GITLAB_REQUESTS_PER_MINUTE`, and waits for the minute's
reset while the answers' `ratelimit-remaining` is 10 or less. The first
refresh above, with 302 of its requests to the API, takes three to four
minutes. A 429 refuses the refresh with `site_rate_limited`.

## The local folder

A repository's local folder is a folder the person points at, with the
window's **选择本地仓库** or `gluono repo folder <path> <folder>`.
Gluono checks it with git and records it in `config.json` under
`repositories`. The command line takes the site as "The interface" gives
it.

| Check | Refusal code |
| --- | --- |
| The folder exists. | `folder_missing` |
| It is the top folder of a git working tree. | `folder_not_repository` |
| A remote's address is the repository: the HTTPS, `ssh://` or `git@host:` form, with or without `.git`, compared without case. A GitLab address names a path of two parts or more. | `folder_remote_mismatch` |

A recorded folder that is gone from disk keeps its record in `config.json`.

| Rule | Reason |
| --- | --- |
| While the folder is missing, the repository's state is read from the site, as for a repository with no folder. `gluono repo list` prints `folder_missing` in place of the folder, and the window's row shows it on the row's failure line. | A folder on a drive that is not mounted comes back with its record. |
| An action that needs the folder, as **配置 LFS**, is refused with `folder_missing` before anything changes. | Nothing of the person's is written to a path that is not there. |

## The cache

The cache stores what each site answered, in `sites/<host>.json` under the
cache root. It holds the repositories and the LFS state read from the site,
and no token.

| Rule | Reason |
| --- | --- |
| `gluono repo list` and the window's refresh fetch every site again, and a fetch that succeeds replaces the file. A site whose sign-in ended is skipped. | Refresh fetches what lies outside this machine ([window.md](../ui/window.md), "Refresh"). |
| `gluono repo list` prints a site whose sign-in ended on the line of `gluono repo site list`, then its cached list with its age, and exits 1. Its error line names `gluono repo site add`. | The person sees the last list and the command that brings the site back, and a script sees the state. |
| A fetch that fails prints its error and the cached list with its age, or a line that nothing is cached. `gluono repo list` then exits 1. | A start with no network still shows the last list, and a script still sees the failure. |
| A local folder's state is read again on every listing, cache or not. | It costs one git process and the attributes files, and no request. |
| A repository's revision is the moment of its last push and its default branch on GitHub, and its default branch and the branch's head commit on GitLab, all from the listing. A revision equal to the one its cached state was read at keeps that state, unknown among them, at no request. A repository read from its local folder has no revision in the cache. | A push to any branch moves the moment, so an equal pair means the default branch did not change. |
| A cache file holds `gluono`, the version of the Gluono that wrote it, as `config.json` does ([config.md](../../misc/config.md)). A file another version wrote is fetched again. | Another version may need a field the file lacks. A cache costs only requests to fetch again, so no older shape is read. |
| The answers of the sites' LFS are `site_lfs.json` of the cache root, one per local folder with its host, repository, tips and object held. It holds `gluono` as the site cache does, and a file another version wrote holds no answer. | A lost answer costs one request at the next refresh. |
| A folder is stored in its canonical form, through every symbolic link and with the long names of Windows. An answer is found under that form or under the path as written, and a path that cannot be made canonical is kept as written. `canonical_folder` of `sites/local_folder.rs` makes the form, and the lookup of a repository from its folder uses it too. | A refresh names a clone by the path `config.json` records, and a command run inside the clone names it by the folder it runs in. On macOS `/var` is `/private/var`, and on Windows a temporary folder has a short name. |
