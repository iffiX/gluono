# The state document

The state document is the one JSON object the window's page draws from,
`ControlState` of `gluono/core/src/service/state.rs`. The service composes it,
sends it whole on every change, and takes the page's actions on the routes
of this page. What the page draws from each field is in
[window.md](window.md), and the page's code is in
[javascript.md](../../coding_style/javascript.md).

## Where it comes from

| Rule | Reason |
| --- | --- |
| `compose_state` in `state.rs` is a pure function of `config.json`, `secrets.json`, each local clone's LFS state and the model of `state_model.rs`. | A test composes a document from files and a model with no service running. |
| The model holds what no file holds: what a site and a storage last returned, each running job, and each row's last code. | A file holds settings, and the model holds what the service saw since it started. |
| `state_store.rs` composes the document again after each change of the model, and after `config.json` or `secrets.json` changes on disk, read once a second. | A `gluono` command in a terminal changes the files, and the window shows the change. |
| A document equal to the last one sent is not sent again. | The page draws once per change. |
| Each document sent has a `revision` one greater than the last, and documents are sent in the order they were composed. The page drops a document whose `revision` is lower than the one it drew. | An action's answer can arrive after a later document of the stream. |
| The first request of the page starts the first refresh: git and git-lfs and the credential helper, every site and every storage. The service starts no network request before that. | A service with no window open fetches nothing. |
| A site's repositories are read from the site cache until its first refresh. | The page shows the last list at once ([sites.md](../repository/sites.md), "The cache"). |
| A storage's key, a site's token, its refresh token, the machine key and a signed address are in no field. | Anyone at the screen reads the page, and a screenshot of it is shared. |

## The fields

Sizes are bytes, moments are seconds since the Unix epoch, and a field with
nothing to show is `null`.

| Part | Fields |
| --- | --- |
| the document | `revision`, `machine`, `sites[]`, `storages[]`, `sign_in` |
| `machine` | `version`, `git`, `git_lfs` (each a version, or `null` when absent), `credential_helper` (`gluono` when the one helper git runs for the service is Gluono's own, `other`, `unset`, or `null` before git was read), `port`, `config_dir`, `clone_parent` (the folder the last clone went into), `is_start_at_login` (what the service manager's registration reads back, `false` under `--dev`), `language` (`system`, `en`, `zh-CN`), `theme` (`system`, `light`, `dark`), `update`, `failure`, `commit_name` and `commit_email` (the identity a configure's commits carry when git has none the person configured), `init` |
| `machine.init` | `null` before the first probe; else `is_done` (the account is set up, by the rule of [git_setup.md](../general/git_setup.md), "The plan"), `changes[]`, `missing` (`git`, `git-lfs`: the programs that do not run), `job`, `failure` |
| `machine.init.changes[]` | `place`, `lines[]` of `kind` (`removed`, `added`) and `text`: the plan of an init, as `gluono init` prints it |
| `machine.update` | `checked_at`, `latest`, `address` (the release's page), `is_newer`, `job`, `failure` |
| `sites[]` | `kind`, `label`, `host`, `account`, `state` (`ok`, `sign_in_expired`), `is_workflow_scope_missing`, `is_used_by_git`, `fetched_at`, `repositories[]`, `job`, `failure` |
| `sites[].repositories[]` | `name` (the path without the account's own namespace: `atlas` of `acme/atlas`, a group's path whole), `full_name` (the path on the site: `owner/name`, `group/subgroup/project`), `is_public`, `is_site_lfs_check_on` (whether the site refuses a push of a pointer its own LFS lacks, a GitLab project's LFS on), `lfs` (`none`, `site`, `storage`, `unknown`), `storage`, `prefix`, `folder`, `patterns` (every attributes file's, the top folder's `.gitattributes` first, each labelled as [sites.md](../repository/sites.md) shows it: `*.png`, `*.bin (assets/)`), `pattern_files` (the file of each label of `patterns` that is not the top folder's, as `{"*.bin (assets/)": "assets/.gitattributes"}`), `matches[]`, `usage`, `suggestions[]`, `is_gluono_identity`, `is_push_due`, `is_download_unfinished`, `lfs_settings[]`, `lfs_server`, `leftover_files[]`, `leftover_index_lock`, `job`, `failure` |
| `lfs_settings[]` | `key`, `value`: each setting of the local folder's git configuration that gives git-lfs an address, its password masked as `***` ([configure.md](../repository/configure.md), "The plan") |
| `matches[]` | `pattern` (labelled as `patterns` labels it), `files`, `size`: the files of the current version each tracked pattern matches |
| `usage` | `in_use`, `obsolete`, `trash`: the repository's prefix in its storage, after the storage's last listing |
| `suggestions[]` | `pattern`, `count`, `size`: the extensions of files over 10 MB no tracked pattern matches ([configure.md](../repository/configure.md), "The suggestion") |
| `storages[]` | `name`, `kind` (`s3`, `directory`, `sftp`, `google_drive`), `provider` (an S3 provider's key), `state` (`ok`, `unreachable`, or `null` before the first check), `address`, `size`, `objects`, `trash`, `obsolete`, `prefixes[]`, `clean`, `purge`, `job`, `failure` |
| `storages[].prefixes[]` | `prefix`, `size`, `objects`, `trash`, `in_use`, `obsolete`, `files[]` (`path`, `pattern`, `in_use`, `obsolete_count`, `obsolete`), as [cleaning.md](../storage/cleaning.md), "The figures", gives them |
| `storages[].clean` | the plan of a clean, until it moves or the storage is listed again: `repositories[]` (`prefix`, `size`, `objects`, `files[]` of `path`, `count`, `size`, `versions[]`), `refused[]` (`prefix`, `failure`), `size`, `objects` |
| `storages[].purge` | the trash read to empty it, until it deletes: `repositories[]` as the clean's, `files` `null` for a repository with no local folder here, `size`, `objects` |
| `versions[]` | a file's versions, newest commit first, as [cleaning.md](../storage/cleaning.md), "The commands", gives them: `commit` (the commit's id, or `null`), `committed_at`, `size` |
| `sign_in` | the sign-in in progress or its end: `kind` (a site kind, or `google_drive`), `label`, `host`, `user_code`, `address`, `is_running`, `account` (the account a new Google Drive storage's sign-in named once it ended with a token, else `null`), `storage` (the Google Drive storage signed in again, else `null`), `failure` |

| Rule | Reason |
| --- | --- |
| A repository with a local folder takes its LFS state from the folder. One without takes it from its site's files at the default branch. | The folder holds what the next push sends. |
| `matches` and `suggestions` are read from the local folder alone, and a repository with no folder has neither. | A site returns no working tree. |
| `is_gluono_identity` is `true` when a configure's commits in the local folder carry Gluono's identity ([configure.md](../repository/configure.md), "The first commit"). It is read with `matches`, and it is `false` with no folder. | **配置 LFS** shows its line from the document. Two `git var` runs per folder take 2.2 ms, 0.22 s for 100 folders on a refresh. |
| `is_push_due` is `true` when a push of the local folder's branch has commits to send, as `is_push_due` of `configure_applier.rs` answers for the run ([configure.md](../repository/configure.md), "The push"). It is read for one repository at a time. **配置 LFS** asks `read_push_due` when it opens, and the service reads it at the end of a clone or a configure of the repository. A refresh reads it for no repository. It is `false` with no folder and before its first read. | **配置 LFS** enables **提交** for a push alone from the document. Its own read also counts the commits made with git while the window was open. Read at every refresh, its six git runs per folder would take about 11 ms, 1.1 s for 100 folders. |
| `is_download_unfinished` is `true` when the local folder's `.git` holds `gluono-download`: a clone whose download of LFS files has not ended ([configure.md](../repository/configure.md), "Cloning"). It is read at each document, and it is `false` with no folder. | The row offers **继续下载** from the document. A test of one file per folder costs a refresh nothing. |
| A storage's `address` is composed by `bucket_address` of `s3_provider.rs`, or is the directory's path. | The row and `gluono storage` show one address. |
| `lfs` is `unknown` while neither the folder nor the site's files were read. It is also `unknown` when the site's files could not be read whole. A folder with tracked patterns and no answer of the site's LFS that applies is `unknown` too ([sites.md](../repository/sites.md), "The LFS state"). | The page shows no state it did not read. |
| `lfs_settings` and `lfs_server`, the address of another LFS server in the folder's `.lfsconfig` with a password masked, are read with `matches`. A repository with no folder, or on a storage, has neither. | **配置 LFS** names from the document what a storage removes and replaces. |
| `leftover_files` names what a configure the system stopped left in the local folder, as the plan names it ([configure.md](../repository/configure.md), "What a stopped run leaves"). `leftover_index_lock` is git's lock of the index that the next configure removes with it, or `null`. Both are read with `matches`, and they are empty with no folder. | **配置 LFS** names from the document what its commit puts back first. |
| `patterns` holds every pattern **配置 LFS** shows and can remove. A label with no entry in `pattern_files` is the top folder's `.gitattributes`'s. The action's `patterns` names every pattern after, as `patterns` labels them. | The page names the file a removal writes from `pattern_files` alone, and the plan reads the labels back ([configure.md](../repository/configure.md), "The plan"). |
| A recorded folder gone from disk keeps `folder`, takes the site's state, has no `matches` and no `usage`, and has `failure` `folder_missing`. `configure_lfs` on it is refused with `folder_missing`. | The record comes back with its drive ([sites.md](../repository/sites.md), "The local folder"). |
| A site's `state` is `sign_in_expired` while `secrets.json` stores no token for it ([sites.md](../repository/sites.md), "A sign-in that ended"). Its `repositories[]` and `fetched_at` stay what the machine last read, and its `failure` is `null`. | The state is the reason, and the card draws it once. |
| A site's `is_workflow_scope_missing` is true while its `state` is `ok` and its scopes lack `workflow` ([sites.md](../repository/sites.md), "A sign-in without the workflow scope"). A GitLab site's is always false. | The token works for every other request, and the card names the one push it cannot make. GitLab has no such scope. |
| The `repository` of an action is a repository's `full_name`, and `host` names its site. | Two sites can each hold a repository of one path. |
| `machine.init` is read with git's and git-lfs's versions, at the first request and at the end of an init. | **初始化** applies the plan the person read, and a plan read again before the apply tells a change since. |

## Jobs

A job is an owned task of the service. Its kind and its progress are a
field of the thing it belongs to, as
`{"kind": ..., "percent": ..., "step": ..., "transfer": ...}`, with
`percent` `null` for a job with no measure. `step` and `transfer` are a
configure's and a clone's, and `null` on every other job.

| Kind | On | Started by |
| --- | --- | --- |
| `refresh` | each signed-in site and each storage | the first request, `refresh_repositories`, `refresh_storages`, and the end of a sign-in, a configure, a clean or a purge |
| `clone` | a repository, with `step` and `percent`, and `transfer` while the step moves objects | `clone_repository`, `continue_clone` |
| `configure` | a repository, with `step`, and `percent` and `transfer` while the step moves objects | `configure_lfs` |
| `plan_clean` | a storage | `plan_clean` |
| `clean` | a storage | `clean_storage` |
| `plan_purge` | a storage | `plan_purge` |
| `purge` | a storage | `purge_storage` |
| `check_update` | `machine.update` | `check_update` |
| `init` | `machine.init` | `init` |

| Rule | Reason |
| --- | --- |
| An action that starts a job writes the job into the model and sends the document before the action returns. | The page shows the job in the frame of the press ([window.md](window.md), "One state, pushed"). |
| A request for a job of a kind that runs on the same thing is dropped: the action returns the current document. | A second press is never a fault the person reads. |
| A job that ends in a refusal writes its code into `failure` of the thing it belongs to. A new action on that thing sets it to `null`. | The row shows what failed where the person pressed. |
| A running sign-in is `sign_in.is_running`. `cancel_sign_in` stops it and sets `sign_in` to `null`. A sign-in that ends in a code keeps `sign_in` with its `failure` until the next sign-in or a cancel. | The dialog shows the end of the sign-in. |
| A new Google Drive storage's sign-in that ends with a token keeps `sign_in` with its `account`, and the service holds its tokens in memory, until `add_storage` adds the storage, a new sign-in starts or `cancel_sign_in`. | The add dialog shows the account, and the storage's key reaches no document. |
| A stop of the service aborts every job's task, and cancels a clone. The cancel ends git and every program git started ([configure.md](../repository/configure.md), "Cloning"). | Each job is a task of the service's one set, and the stop waits for each. |
| A configure's `step` is `commit`, `remove_settings`, `convert`, `upload` or `push` ([configure.md](../repository/configure.md), "What a running configure shows"). A clone's is `clone` or `download` ([configure.md](../repository/configure.md), "Cloning"). Its `transfer` is `objects`, `objects_total`, `bytes` and `rate`, the rate `null` before git-lfs measured one. | The row names the step, and the measure of an upload or a download of thousands of objects. |
| A step's start and end send the document at once. A transfer's progress sends it at most once a second, `CONTROL_PROGRESS_INTERVAL` of `constants.rs`. | Each document is composed whole, every local clone's LFS state read with git. git-lfs prints its line every 200 ms and measures its rate once a second, so one document a second loses no rate. |

## Actions

An action is `POST /api/actions/<action>` with a JSON object of its
parameters. Every parameter is required unless marked optional, and an
unknown parameter is refused.

| Action | Parameters | Does | Codes |
| --- | --- | --- | --- |
| `refresh_repositories` | none | starts the refresh of every site whose `state` is `ok`, and reads each local clone again; a site whose sign-in expired gets no job and no request | none |
| `refresh_storages` | none | starts the refresh of every storage | none |
| `choose_local_folder` | `host`, `repository`, `folder` | records a local clone of a repository ([sites.md](../repository/sites.md), "The local folder") | `folder_missing`, `folder_not_repository`, `folder_remote_mismatch`, on the row as well |
| `clone_repository` | `host`, `repository`, `parent` | starts a clone into `parent` ([configure.md](../repository/configure.md), "Cloning") | `site_unknown`, `sign_in_expired`; its job ends in `folder_exists` and the clone's codes |
| `continue_clone` | `host`, `repository` | starts the download of the LFS files the repository's local folder lacks, as a `clone` job at its step `download` | `site_unknown`, `repository_unknown`, `folder_missing`, `sign_in_expired`; its job ends in git-lfs's code |
| `configure_lfs` | `host`, `repository`, `storage` or `null`, `is_site_lfs`, `patterns` (every tracked pattern after, labelled), `is_convert`, `is_push`, `message` or `null` | plans the configure, then starts its commits, its conversion and its push | `repository_unknown`, `folder_missing`, `sign_in_expired` with `is_push`, and the plan's codes; its job ends in the commit's, conversion's and push's codes; on GitLab `site_lfs_off_refused` when the plan turns the project's LFS off ([configure.md](../repository/configure.md), "Turning off a GitLab project's LFS") |
| `read_push_due` | `host`, `repository` | reads again whether a push of the local folder's branch has commits to send, into the repository's `is_push_due` | `repository_unknown`, `folder_missing` |
| `sign_in` | `kind`; optional `storage` with `kind` `google_drive` | starts a sign-in on the kind's host; one to a host already listed replaces that site's token and scopes, and adds no second site. With `google_drive`, the sign-in of a new Google Drive storage, or of the storage `storage` names again, whose new key is written when the sign-in names the storage's account | `site_kind_unknown`, `action_invalid` for `storage` with a site kind; for `google_drive` `drive_client_missing`, `storage_unknown`, `storage_field_invalid` for a storage of another kind; its job ends in `sign_in_denied`, `sign_in_code_expired`, `site_unreachable`, and for a storage again `drive_account_mismatch` |
| `cancel_sign_in` | none | stops the sign-in | none |
| `plan_clean` | `storage` | starts the plan of a clean | `storage_unknown` |
| `clean_storage` | `storage` | starts moving the plan's objects to the trash | `storage_unknown`; its job ends in `clean_incomplete` |
| `plan_purge` | `storage` | starts reading the trash to empty it | `storage_unknown` |
| `purge_storage` | `storage` | starts deleting for good the objects the reading listed | `storage_unknown`; its job ends in `purge_incomplete` |
| `forget_storage` | `storage` | removes a storage and its key from this machine | `storage_unknown`, `storage_in_use`, on the row as well |
| `add_storage` | `provider`; optional `account`, `region`, `endpoint`, `bucket`, `is_path_style`, `path`, `access_key_id`, `secret`, `name`; for SFTP `host`, `user`, `port`, `sign_in` (`password`, `key`), `password`, or `key_file` and `passphrase`, and `host_key`, the fingerprint the person trusted; for `google_drive` `folder` alone, with the tokens of the sign-in that ended | for SFTP, checks the host's key against `~/.ssh/known_hosts` or `host_key` ([storage.md](../storage/storage.md), "The SFTP kind"); writes, reads and deletes a test object in the storage, then adds it | `storage_field_missing`, `storage_field_invalid`, `storage_name_taken`, `storage_unreachable`, `storage_refused`; for SFTP `ssh_host_key_unknown` with `host`, `key_type` and `fingerprint`, which the dialog asks the person to trust, and the other `ssh_*` codes and `sftp_permission_denied`; for Google Drive `drive_sign_in_missing`, `drive_client_missing`, `drive_quota_exceeded` |
| `trust_host_key` | `storage`, `fingerprint` | reads the SFTP host's key, and when its fingerprint is `fingerprint`, writes it into the storage's address, clears the row's `failure` and starts the refresh of the storage | `storage_unknown`, `storage_field_invalid` for a storage of another kind, `ssh_host_key_changed` when the host shows another key, and the codes of a failed connection |
| `set_language` | `language` | writes the language into `config.json` | none |
| `set_theme` | `theme` | writes the theme into `config.json` | none |
| `set_start_at_login` | `is_on` | writes `is_start_at_login` into `config.json`, then turns the registered service's start at login on or off ([window_program.md](window_program.md), "The service's registration"); a manager that fails puts `config.json` back | `service_not_registered` under `--dev` or with no registration, `service_manager_missing`, `program_unavailable`, on `machine.failure` as well |
| `check_update` | none | starts the check of the latest release | its job ends in `site_unreachable` |
| `init` | none | starts the init of this account: reads the plan again, applies it when it equals the plan of the document, and reads the machine again; a plan that changed is put in the document, and nothing is applied | `program_unavailable` when git or git-lfs does not run, on `machine.init.failure` as well; `action_invalid` for a service with no setup; its job ends in the codes of the registration and `config_file_failed` |
| `export` | `passphrase` | encrypts this machine's sites and storages with their tokens, keys and passwords ([export.md](../general/export.md)), and answers the text | `export_empty`, `passphrase_too_short`, `passphrase_lowercase_missing`, `passphrase_uppercase_missing`, `passphrase_digit_missing`, and `service_config_unreadable` when the encryption fails |
| `import` | `text`, `passphrase`, `is_replace` | imports the export as `gluono settings import` does with no question, checks each storage it wrote, then starts the refresh of the sites and of those storages | `export_passphrase_wrong`, `export_damaged`, `export_invalid` |

Every action also returns `action_unknown` for a name of no action and
`action_invalid` for parameters of another shape. It returns the
configuration's codes when `config.json` or `secrets.json` cannot be read or
written.

### An action's own answer

`export` and `import` answer with an object of their own in place of the
document, and the document reaches the page on the stream. Each runs inside
its request and is no job: the dialog's button shows the wait.

| Action | Answer |
| --- | --- |
| `export` | `text`, the armored text; `sites` and `storages`, how many it holds |
| `import` | `added_sites[]`, `replaced_sites[]`, `skipped_sites[]`, each `kind`, `host`, `account`; `added_storages[]`, `replaced_storages[]`, `skipped_storages[]`, each `name`; `unreachable[]`, the names of the storages that failed their check |

| Rule | Reason |
| --- | --- |
| An export's text is in its answer alone: never in the document, the stream, a job, a refusal or the log. | The text with its passphrase opens every token and key of the machine. |
| An action's parameters are read from the request's body into their types once, and a passphrase or a secret key is a `Secret` from that read. | No copy of a secret is kept in a value that prints it. |

## Routes

| Method and path | Returns |
| --- | --- |
| `GET /` | the page, with both catalogs in its `#words` slot |
| `GET /app.js`, `/bridge.js`, `/style.css` | the page's files, compiled into the program |
| `GET /api/state` | the document |
| `GET /api/events` | the stream of documents |
| `POST /api/actions/<action>` | 200 and the new document or the action's own answer, or a refusal |

| Rule | Reason |
| --- | --- |
| The page's files take no machine key, and every route under `/api` but `/api/version` takes it ([lfs.md](../repository/lfs.md), "Who can call"). The `Host` check holds on every route. | A browser loads the page before it holds the key, and the page alone tells nothing about the machine. |
| A page's file is sent with `Cache-Control: no-store`, `X-Content-Type-Options: nosniff` and the policy `PAGE_CONTENT_SECURITY_POLICY` of `constants.rs`. | A page from an older program is never drawn over a newer service, and the page loads no script from elsewhere. |
| A refusal returns `{"code": ..., "parameters": {...}}`. Its status is 404 for a thing that does not exist, 502 for a failed storage or site, 500 for a failed file or program, else 422. | The page words the code, and the status tells a test the kind of fault. |
| An action's body is at most 64 KiB, and an empty body is `{}`. | Every action's parameters are a few short fields. |
| The log line of an action names its method and path, and the code a job ends in. Its body is never written. | `add_storage` holds a secret key or a password, and `export` and `import` a passphrase. |

## The stream

`GET /api/events` returns `text/event-stream`. Each event is
`event: state`, then the whole document on one `data:` line, then an empty
line.

| Rule | Reason |
| --- | --- |
| The first event is the current document, sent at once. | The page draws without a second request. |
| Each change sends one event. A change that comes while an event is written replaces it, and the next event holds the newest document. | The page draws the newest state and never a queue of old ones. |
| A comment line `: keep-alive` is sent at least every 15 s. | A connection with no traffic is closed by the web view. |
| The stream ends when the service stops. | A stop waits for no open stream. |
