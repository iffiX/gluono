# Configuring a repository's LFS

Configuring a repository's LFS is the action the window calls **配置 LFS**
and the command line runs as `gluono repo lfs set`, in the local clone or
with the repository's path for its recorded local folder. It
writes `.lfsconfig` and the attributes files whose patterns change, and
commits those files alone. A second commit then converts the files already
committed, and a push follows when the person asks. This page also covers
cloning, the second way a repository gets its local folder.

The code is in `gluono/core/src/lfs/`: `lfs_suggestion.rs` the suggestion,
`configure_plan.rs` the plan, `configure_applier.rs` the commits and the
push, and `pattern_matches.rs` what `gluono repo lfs show` counts. Cloning
is `gluono/core/src/sites/repository_clone.rs`. The LFS state and the parsers it
builds on are in [sites.md](sites.md).

## The suggestion

The suggestion lists the files over 10 MB that no tracked pattern matches
yet, grouped into patterns, as the window's **跟踪规则** block shows them.
`scan_suggestions` decides it, and the service and `gluono repo lfs set` both
call it on the folder, configured or not.

| Rule | Reason |
| --- | --- |
| The files are the index's and the untracked ones no ignore rule names, from `git ls-files --cached --others --exclude-standard`. A stat reads each size, and no file's contents are read. | A tree of 100,005 files and 50 large ones takes 0.2 s, measured on the debug program with a warm disk cache. |
| A file over 10 MB, 10 × 1024 × 1024 bytes, counts, unless `git check-attr filter` says `lfs` for it. | A file a pattern already tracks is in LFS or goes there at its next `git add`. A pointer file is never over 10 MB. |
| Files group by extension into `*.<extension>`. A file with no extension is suggested by its path. | One pattern covers every later file of the kind, and a lone file has no kind. |
| A `*`, `?`, `[` or `\` in a name is escaped with `\`, and a path starting with `#` or `!` gets a `\` first. | The pattern then matches the file's name, and git reads no comment or negation. |
| The largest total comes first. | The person reads the patterns that move the most bytes first. |
| A repository with LFS gets the suggestion as one with none does. The dialog adds each suggested pattern as a chip, and `gluono repo lfs set` without `--track` and `--untrack` adds each to the plan. A suggestion left out writes nothing. | A large file no pattern covers is the same fault in either repository, and the window and the command line do the same things ([product.md](../general/product.md)). |

## The plan

The plan is a pure function in `configure_plan.rs`. It takes the two files of
the commit at HEAD and the clone's other attributes files. It also takes what
the person chose, the repository's prefix and this machine's storages. It
returns the files to write with their bytes and the two commit messages. The
dry run, the command and the window's dialog all show one plan, and the
dialog's **文件** list is the plan's files.

The person chooses every tracked pattern after, each as
[sites.md](sites.md) labels it: `*.png` of the top folder's
`.gitattributes`, `*.psd (design/)` of `design/.gitattributes`. A label of
another attributes file left out removes that pattern from its file. Any
other text is a pattern of the top folder's `.gitattributes`.

The plan reads each committed attributes file from HEAD, never from the
working tree. A run the system stopped between its writes and its commit
leaves the plan's bytes in the working tree. A plan read from there finds
nothing to change, and the written files are never committed. A change of
the person's to a file the plan writes is caught by the first commit's
check. The plan names what a stopped run left, and the run puts it back
first ("What a stopped run leaves"). The plan reads `.git/info/attributes`
as it was before that run.

| Repository at HEAD | Choice | Files written |
| --- | --- | --- |
| No LFS | a storage | `.lfsconfig`, and `.gitattributes` when patterns change |
| No LFS | site LFS | `.gitattributes` alone |
| No LFS | neither, with patterns | none: refused with `storage_not_chosen` |
| A storage | that storage, or none | each attributes file whose patterns changed |
| A storage | another storage, or site LFS | none: refused with `storage_fixed` |
| Site LFS | site LFS, or none | each attributes file whose patterns changed |
| Site LFS | a storage | none: refused with `site_lfs_fixed` |
| Any | the patterns and storage it has | none, and no first commit. The conversion still runs. |

| Rule | Reason |
| --- | --- |
| An added pattern goes into the top folder's `.gitattributes`. A removed pattern leaves the file whose line tracks it: the top file, a sub-folder's `.gitattributes`, or `.git/info/attributes`. | A pattern is untracked only where its line is, and the top file is the one place for a new line that covers the whole tree. |
| The patterns the plan knows of another file are those of the working tree, and those its bytes at HEAD hold. `gluono repo lfs set --untrack` takes a pattern as `gluono repo lfs show` prints it. | A label only HEAD holds is the line a stopped run removed, and a second run then commits that file again. |
| `gluono repo lfs set --untrack` of a text that names no tracked pattern is refused with `pattern_unknown` before anything is written. `labels_without` in `configure_plan.rs` decides it. The service's `configure_lfs` takes the whole list of patterns after the change, so it has no such case. | `*.psd` and `*.psd (design/)` are two patterns, and a typing error otherwise passes with no change and no word. |
| A sub-folder's `.gitattributes` is rewritten from its bytes at HEAD, and the first commit holds it. A file HEAD lacks is rewritten from nothing, and the first commit's check refuses it with `lfs_file_uncommitted`. | Only a committed file is the plan's to rewrite, and an untracked one is the person's change. |
| `.git/info/attributes` is rewritten from its bytes in the git directory, at the path `git rev-parse --git-path info/attributes` gives. The plan writes it, and no commit holds it. | git applies the file to the clone alone and never commits it. |
| A pattern set through a macro loses its line, and the macro's definition in the top file or in `.git/info/attributes` stays. | git applies the filter of a sub-folder's line through the top file's macros ([sites.md](sites.md)), so the line is what tracks the pattern. |
| A sub-folder's line that unsets a parent's pattern is no tracked pattern and stays when the parent's pattern goes. `git check-attr filter` then says `unset` under that folder and `unspecified` elsewhere, as git 2.34 showed. | Neither line then gives a path the LFS filter, and the person's line keeps its meaning. |
| A removal that leaves a file with no line writes it empty. The top file, a sub-folder's file and `.git/info/attributes` alike. | One rule for every attributes file, and the file stays where the person put it. |
| A pattern of another attributes file counts toward the repository's state. With no `.lfsconfig` of Gluono's and a site's LFS that holds an object, it makes site LFS, and a storage is then refused with `site_lfs_fixed`. | Its files are already in the site's LFS. |
| A storage for tracked patterns with no `.lfsconfig` of Gluono's checks the site's LFS after a fetch ([sites.md](sites.md), "Whether the site's LFS holds the objects"). A held object refuses it with `site_lfs_fixed`. None held gives the storage, and a failed fetch or request refuses it with `site_unreachable`. `site_objects_of_plan` of `sites/site_lfs.rs` checks for `gluono repo lfs set` and `configure_lfs` alike. | The plan stays a pure function of what it is given, and a guess is never the base of a storage. |
| `.lfsconfig` names the storage as `[lfs]`, then `url = http://127.0.0.1:<port>/s/<storage>/<prefix>`. | The address shape is settled in [product.md](../general/product.md). The port is 23246 under `--dev`. |
| The prefix is the repository's path on its site: `<account>/<name>` on GitHub, and on any other site its host, then the path, as `gitlab.com/<group>/<subgroup>/<project>`. `repository_prefix` of `sites/site.rs` makes it. It comes from the folder recorded in `config.json`, else from the first remote that names a repository on a site's host. | A repository's prefix is fixed by its site ([storage.md](../storage/storage.md)). A GitHub repository and a GitLab project of one path keep two places, and GitHub's prefixes stay as Gluono 0.1 wrote them. A clone the person never pointed at still has its remote. |
| A storage is refused with `repository_unknown` when there is no prefix. Site LFS is chosen with or without one. | Only `.lfsconfig` holds the prefix. |
| Site LFS chosen for a repository with no LFS writes `.gitattributes` alone. | A repository with no `.lfsconfig` uses its site's LFS ([product.md](../general/product.md)). |
| An existing `.lfsconfig` keeps its bytes but the `url` and `pushurl` lines of its `[lfs]` section, and the `[lfs]` section is appended in its line ending. The address of another server it held is named by the plan as the one it replaces. | The person's other settings stay. A `pushurl` of another server wins over a `url` for every push. |
| `lfs.url`, `lfs.pushurl`, `remote.<name>.lfsurl` and `remote.<name>.lfspushurl` of the clone's own git configuration are named by a plan that chooses a storage, with their values and a password masked as `***`. They are removed with `git config --local --unset-all` after the first commit. | git-lfs reads them before `.lfsconfig`, so a dead one sends every push nowhere. After the run, `git lfs env` names Gluono's address. |
| Any of those settings in the global or system git configuration refuses a storage with `lfs_setting_outside`, its key and its scope as parameters. | It is the person's for every repository, and Gluono writes the clone's configuration alone. |
| A storage this machine does not have is refused with `storage_unknown`. | The first push to it fails. |
| A pattern that is empty, holds a line end, starts with `#` or `!`, or ends with `/` is refused with `pattern_invalid`. | git reads such a line as a comment, rejects it, or matches no file with it. |
| A repository of a site whose LFS refuses a push of a pointer its own LFS lacks, GitLab's with the project's LFS on, gets the plan's line that turns that LFS off when it is on a storage after the plan ("Turning off a GitLab project's LFS"). | Every push of a configure to a storage adds such pointers. |
| The first message is `LFS: track <patterns> in <storage>`, `LFS: untrack <patterns>` with each removed pattern as it is labelled when patterns only go, or `LFS: store large files in <storage>`. The storage is the one the repository has after. The person's message replaces it. The second message is `LFS: convert the committed files of <patterns>`. | The window starts the message as `LFS: track <patterns> in <storage>` ([window.md](../ui/window.md)). |

### Turning off a GitLab project's LFS

GitLab refuses a push that adds an LFS pointer whose object the project's
own LFS lacks, while the project's LFS is on. A configure to a storage
pushes exactly such pointers, so the project's LFS goes off first.
`site_lfs_check_of_plan` of `sites/site_lfs.rs` tells whether the plan turns
it off, and `turn_off_site_lfs` turns it off. `gluono repo lfs set` and the
service's `configure_lfs` call both.

| Rule | Reason |
| --- | --- |
| The plan turns the project's LFS off when the repository is on a storage after the plan and the site reads the project's LFS as on, `lfs_enabled` of `GET /projects/:id`. The plan's line is `First turns off the LFS of <path> on <host>.`, and the dialog's amber line is **关闭此项目在 GitLab 上的 LFS**. | The person confirms a change on the site as a change in the clone. |
| It is `PUT /projects/:id` with `lfs_enabled=false`, after the person confirms and before the first commit. The service sends it when it takes `configure_lfs`, before the job starts. | A refusal then leaves no commit, and the push that follows meets no check. |
| A refusal of GitLab, a 403 for an account below the Maintainer role, refuses the configure with `site_lfs_off_refused`, its host and its path as parameters, and nothing is written. Any other failure refuses it with `site_unreachable`. | The person reads who can turn it off. |
| Gluono never turns a project's LFS on. A project whose own LFS holds an object is site LFS, and a storage is refused with `site_lfs_fixed` before the line is reached. | Turning it off leaves the site's objects, and the rule of site LFS keeps them where they are. |
| GitHub has no such check, and its plans have no such line. | GitHub takes a push of a pointer whose object its LFS lacks. |

### Rewriting an attributes file

These rules hold for every attributes file the plan writes. Only the top
folder's `.gitattributes` takes an added pattern.

| Rule | Reason |
| --- | --- |
| A line that tracks no removed pattern stays byte for byte, in its place. Comments, blank lines, macros, other attributes and bytes that are no UTF-8 all stay. | The file is the person's, and a commit of it shows only the lines that changed. |
| A removed pattern loses each line of that pattern that sets the filter to LFS, directly or through a macro. A macro's definition stays. | git applies the last line that names an attribute, so every such line must go to untrack it. |
| An added pattern gets `<pattern> filter=lfs diff=lfs merge=lfs -text` at the end, as `git lfs track` writes it. | A line at the end wins over an earlier `-filter` line of the pattern. |
| New lines take `\r\n` when the file has one, else `\n`. A last line without its end gets one first. | The file keeps one line ending. |
| A pattern with a blank or a leading `"` is written in double quotes, with `\` and `"` escaped. | git reads a quoted pattern, as git 2.34 showed, and the parser reads it back as the same pattern. |

## The first commit

The first commit holds the plan's files alone, `.git/info/attributes`
aside, as the person's own commit.

1. `git status` lists the plan's files with changes HEAD lacks. Any such
   change that is no leftover of a stopped run is refused with
   `lfs_file_uncommitted`, before anything is written.
1. The bytes of each file the plan writes and the index entries of its
   committed files are read, as they are before the run.
1. The run's record is written ("What a stopped run leaves").
1. Each file is written to a file beside it and renamed over it,
   `.git/info/attributes` among them. The record notes the moment of each
   before its rename.
1. The record notes the add, and `git add -- <files>` adds them,
   `.git/info/attributes` left out.
1. `git commit --only -m <message> -- <files>` commits them, with every
   path read literally. A plan that writes `.git/info/attributes` alone
   makes no commit. The record is removed.

| Rule | Reason |
| --- | --- |
| A failed write, `git add` or commit puts back each file and index entry that step 2 read. A file the run created is removed and its entry dropped. `git update-index --index-info` writes the entries. HEAD, every other file and every other entry are untouched. | The next run starts from the state before the failed one, whatever the person chooses in it. A repository with no commit is put back the same way. |
| The failure the run returns is the one that stopped it, with git's and the hooks' output. A failure to put a file or an entry back is reported after it. | The person reads why the commit failed. A file left as the run wrote it is named. |
| Without a record, a file's changes are a leftover when the working tree holds the plan's bytes and the index holds them or HEAD's. A leftover of a run with another choice is refused with `lfs_file_uncommitted`. | `git lfs track` by the person writes the lines a plan of another choice writes. Only a record tells the two apart ("What a stopped run leaves"). |
| A new file is added before the commit, as `git add --force`. No other path of Gluono's is added with `--force`. | E7, an experiment on real git recorded in the work file `tmp-docs/0.1.0.md`, showed that `git commit --only` refuses a path git does not know. A `.gitignore` that names `.gitattributes` or `.lfsconfig` makes `git add` refuse them on git 2.34.1 and 2.56.1. |
| The check of step 1 lists the plan's files an ignore rule names too, as `git status --ignored=matching`. | An ignored `.lfsconfig` of the person's is then refused with `lfs_file_uncommitted`, and the forced add never commits it. |
| The commit runs with `--only` and the paths. | E7 showed that the person's other staged and unstaged changes then stay out of the commit and stay as they were. The hooks see the plan's files alone. |
| The author and the committer are git's own when `git -c user.useConfigOnly=true var GIT_AUTHOR_IDENT` and the same for `GIT_COMMITTER_IDENT` succeed in the folder. `is_gluono_identity` of `configure_applier.rs` decides it. | The person's identity when they set one, Gluono's when they did not. git counts `user.*`, `author.*`, `committer.*` and the `GIT_AUTHOR_*` and `GIT_COMMITTER_*` variables, in any scope. A name or an email git guesses from the host does not count. git 2.34.1 and 2.56.1 answer alike. |
| When either fails, both commits run with Gluono's identity on that git alone. `GIT_AUTHOR_NAME` and `GIT_COMMITTER_NAME` are `Gluono`, and the two emails `gluono@noreply.invalid`, from `LFS_COMMIT_NAME` and `LFS_COMMIT_EMAIL` of `constants.rs`. Gluono writes no `user.name` and no `user.email`. | A new machine has no `git config`, and git then refuses the commit. `.invalid` never resolves, so the address is nobody's. |
| `gluono repo lfs set` prints `git has no name and email set.` and the identity with its plan, and the window shows the line of [window.md](../ui/window.md), "Configure LFS". Both read `is_gluono_identity`. | A line is enough. The commit succeeds with either identity. |
| Gluono passes no `--no-verify` and no signing flag. | The commit has the person's signature and hooks, as [product.md](../general/product.md) settles. A test signs both commits with an SSH key, and git verifies them. |

## The second commit

The second commit converts the committed files a tracked pattern matches into
LFS pointers. It runs by default and is skipped with `--no-convert`. History
is never rewritten: only the current versions change.

1. The candidates are the regular files of HEAD for which
   `git check-attr filter` says `lfs`.
1. A candidate the person changed is left out. Its index entry differs from
   HEAD's, or `git hash-object --no-filters` of its working tree file differs
   from its blob in HEAD.
1. A temporary index in the git directory is filled from HEAD with
   `git read-tree HEAD`.
1. `git add --renormalize` adds the candidates to the temporary index again,
   through git-lfs's clean filter.
1. `git diff --cached --name-only HEAD` on the temporary index lists the
   converted files. With none, no commit is made.
1. `git commit -m <message>` commits the temporary index.
1. `git reset -- <converted files>` gives the repository's index the new
   entries of those files, and the temporary index is removed.

| Rule | Reason |
| --- | --- |
| The conversion runs on a temporary index. | `git add --renormalize .` on the repository's index also stages every unstaged change of a tracked file, as git 2.34 showed with a text file. Limited to the candidates, it leaves the person's staged files for a plain `git commit` to take. |
| The commit is `git commit`, with `GIT_INDEX_FILE` naming the temporary index, and the identity of the first commit. | The person's hooks and signing apply. A file the person staged is absent from the temporary index, so it stays out of the commit. |
| After both commits, `git status` shows the person's other staged and unstaged changes as before, and the converted files as unchanged. | The reset gives the index the converted entries, and touches no other entry. |
| A file the person changed is left out, and so is a pointer already in HEAD. | Renormalizing a changed file commits the person's change. A pointer cleans to itself. |
| The person's changes are compared before any filter. | After the first commit, `git diff HEAD` lists every unconverted file, because its clean filter now gives a pointer. |
| A pattern that was removed converts nothing back. | The second commit moves committed files into LFS and no other way. |
| Without HEAD, nothing converts. | No file is committed yet. |

## The push

The push is off by default and turned on with `--push`. After the commits,
it runs when the branch holds commits its remote branch lacks, whether this
run made them or an earlier one did. `apply` of `configure_applier.rs` runs
the commits and the push for the command line and the service alike, and
reports its progress as the next section gives it.

| Rule | Reason |
| --- | --- |
| A branch with an upstream is pushed as `git push --progress`, with the person's settings. It is due when HEAD holds a commit that the ref `%(push)` of `git for-each-ref` names lacks, or that ref names no commit. | A clone of an empty repository has an upstream and no remote-tracking branch yet. |
| A branch with no upstream is pushed as `git push --progress --set-upstream -- <remote> refs/heads/<branch>`. The remote is the first whose address names the repository on its site, as `git config` lists the remotes. With no such remote, the push is `git push --progress`. | The branch gets its upstream on the site, and a remote named another than `origin` counts. git's own words name a branch it cannot push. |
| A detached HEAD is pushed as `git push --progress`. | git's words name what it cannot push. |
| A run with nothing to commit and nothing to push changes nothing and says so. With commits to push, `gluono repo lfs set` asks and pushes, and `configure_lfs` pushes. The window's **提交** takes that press when the document's `is_push_due` is true ([window.md](../ui/window.md), "Configure LFS"). | The person who reran after a failed push gets the push. |
| A failed push returns git's output, and the commits stay. Gluono never pulls, merges, rebases or forces. A remote ahead of the branch is refused by git, and nothing is fetched. | What the site decides is git's to say, and the person's history is the person's. |
| A push GitHub rejects for a workflow file returns `workflow_scope_missing` in place of git's output ([sites.md](sites.md), "A sign-in without the workflow scope"). | The remedy is a new sign-in, which git's line does not name. |
| Before the push, a storage given to patterns with nothing on the site's LFS uploads every object of the site's branches that the clone holds. It runs `git lfs push --object-id <remote>`, 100 objects per run. Without the push, nothing is uploaded. | git-lfs's pre-push hook uploads the objects of the commits it pushes alone, and the site's branches are already on the site. |
| The run still succeeds when the clone lacks objects of the site's branches. `lfs_objects_missing` names them after the run, with their count and the first three ids, and the window shows it on the row's failure line. | No place holds them, so no run can upload them, and the rest of the configure is done. |

## What a running configure shows

A configure names the step it is in, and a step that moves objects says how
far it is. `apply` passes each step's start and end, each result and each
progress line of a transfer to its caller as an `LfsConfigureEvent`. The
service writes them into the repository's job ([state_document.md](../ui/state_document.md),
"Jobs"), and `gluono repo lfs set` prints them on the standard error.

| Step | `step` | Runs when | Measure |
| --- | --- | --- | --- |
| The first commit, with the writes of the plan's files | `commit` | the plan writes a file | none |
| The removal of the clone's own LFS settings | `remove_settings` | the plan names a setting | none |
| The conversion, the second commit | `convert` | `--no-convert` is not given | none |
| The upload of the objects of the site's branches | `upload` | the push runs and the plan uploads them | git-lfs's progress line, every run of `git lfs push` added together |
| The push | `push` | the push runs and the branch holds commits to send | git-lfs's progress line of its pre-push hook |

| Rule | Reason |
| --- | --- |
| The measure is the objects done, the objects counted, the bytes done and the rate, as git-lfs prints them. `percent` is the objects done of the objects counted. A step with no progress line has none. | git-lfs prints no total of bytes. Its own percentage is the same ratio of objects, in `tq/meter.go` of 3.0.2 and 3.8.1. |
| Every `git push` and `git lfs push` runs with `GIT_LFS_FORCE_PROGRESS=1`, and both of git's outputs are read piece by piece. A piece ends at a `\r` or a `\n`. | git-lfs prints its line only when its standard output is a terminal, or when the variable or `lfs.forceprogress` is set (`tasklog/log.go`, `config.go`). Without it, a pipe gets one last line. git-lfs writes an upload's line to its standard output (`commands/uploader.go`). git 2.34.1 and 2.56.1 leave a pre-push hook's standard output on git's own, as the lab showed. |
| A progress line is `<words>: <percent>% (<done>/<counted>), <size> \| <rate>/s`. Blanks fill it to the terminal's width, 80 columns with none, and a `\r` ends it. Its last copy ends in `, done.` and a `\n`. `parse_progress` of `system/git_lfs.rs` reads it, and any other piece is no measure. | git-lfs 3.0.2 and 3.8.1 print the same line. The words are translated in 3.8.1, so the reader skips them. A line cut in the middle reads as nothing. |
| A size on the line is in units of 1000: `B`, `KB`, `MB`, `GB`, `TB`, `PB`, with at most one decimal. The bytes are read to that precision. The page and the command line write them again in units of 1024 ([ui_text.md](../ui/ui_text.md)). | git-lfs's `humanize.FormatBytes` writes 1000. git's own progress lines write `bytes`, `KiB` and `MiB`, and the reader takes none of them. |
| A rate of `0 B/s` reads as no rate. | git-lfs measures the rate once a second, and prints `0 B/s` before its first measure. |
| The objects counted grow while git-lfs scans, so `percent` can fall. | git-lfs adds each object to the count as it finds it, and starts at `0% (0/1)`. |
| The upload of the site's objects counts the objects of every run. The bytes add up, and the rate is the running run's. | It runs `git lfs push` once per 100 objects, and each run prints a line of its own objects. |
| `git add --renormalize` prints no progress, so the conversion has no measure. The commit's hooks print none Gluono reads. | git has no progress of `add`, and a hook's output is the person's. |
| The output a failed push or upload returns drops each piece a `\r` ends that no `\n` follows, but the last. | A half-hour upload prints 9,000 lines at git-lfs's 200 ms, and a failure names git's last words. |
| On a terminal, `gluono repo lfs set` prints one line on the standard error and writes it over in place: the step, then the measure. A line with a measure stays when its step ends, and one without is blanked. Nothing is printed when the standard error is no terminal. | The person reads what runs. A script's output stays as it was. |

## What a failure leaves

Each row keeps one promise: the commit succeeds, the push depends on the
network alone, and a run after one that committed and did not push finishes
the work.

| Failure | What is left | A second run |
| --- | --- | --- |
| A refusal | Nothing changed. | The same refusal, until its cause is gone. |
| Writing a file, `git add`, or the first commit with its hooks | Nothing changed: each file the plan wrote and each index entry of its committed files put back. | Plans from HEAD again, with any choice, and commits. |
| Putting a file or an entry back | The failure of the run, then the one of putting back. What could not be put back is as the failed step left it, and the run's record stays. | Names what the record explains and puts it back, with any choice. A file the record does not explain is refused with `lfs_file_uncommitted` for another choice, as it was. |
| The system stops the run between its writes and its commit | The plan's files written, the index entries the run had added, its temporary files, and its record. A git the system stopped with the run also leaves its lock of the index, `.git/index.lock`. | Names git's lock and removes it, then the same as after a failure of putting back. |
| The system stops the conversion | The first commit made, and the temporary index in the git directory. | Names the temporary index and removes it, then plans no first commit and converts. |
| Removing a setting of the clone's git configuration | The first commit made, and the setting still there. | Plans no first commit. The person removes the setting with `git config --local --unset-all`, as the error says. |
| The second commit with its hooks | The first commit made. HEAD's other files, the index and the working tree as after it. The temporary index removed. | Plans no first commit, and converts. |
| The push | Both commits made, and nothing pushed. | Pushes them with any choice, as the branch holds commits its remote branch lacks. |

| Rule | Reason |
| --- | --- |
| git's lock of the index is removed in one case alone. The record of a stopped configure is there, no run of Gluono holds its lock, and the file `git rev-parse --git-path index.lock` names exists. The next configure names it in its plan, as it names a setting it removes, and removes it before it restores. Nothing else of Gluono removes a lock of git's. A lock with no such record is left, and git's refusal names it as before. | A kill of the group, a shutdown or a lack of memory stops git with the run, and git leaves its lock. Each later change of the index then fails. The record says the stopped run's git wrote it. Another git of the person can hold the lock at that moment, and the plan names it before the person confirms. |

Every git that Gluono starts runs with `GIT_TERMINAL_PROMPT=0`
([git_setup.md](../general/git_setup.md)). The commands of this page run with no time
limit, since a hook or a conversion of a large file runs for minutes.

## What a stopped run leaves

A run the system stops, by a kill, a shutdown or a stop of the service,
runs none of its later steps. It leaves its record, the files it had
written and added, and its temporary files. The next configure finds them,
names them in its plan, and puts them back before it writes,
whatever choice either run had. `find_leftover` of `configure_applier.rs`
decides it, and `gluono repo lfs set`, the service's `configure_lfs` and
the document's `leftover_files` all read it through `committed_files`.

The record is `gluono-configure.json` in the git directory, at the path
`git rev-parse --git-path` gives. It is written to a file beside it and
renamed over it, so a stop leaves it whole or as it was. For each file the
plan writes, it holds the bytes at HEAD, before the run and as the run
writes them. It holds the moment the file system keeps for the written
file.
It also holds the index entries of the committed files before the run,
and whether the add started.

| Step of the run | What the record holds after it |
| --- | --- |
| Before its first write | Each file before the run and as the run writes it, and the index entries. |
| Each file written beside the file it replaces | The moment of that file, before its rename. |
| Before `git add` | That the add starts. |
| After the commit, or after a failure put everything back | Nothing: the record is removed. |

A file of the record is the stopped run's when each of these holds, and
the person's otherwise:

| Rule | Reason |
| --- | --- |
| Its bytes at HEAD are the record's. A file whose version at HEAD moved is left alone. | A commit since the stop, by the run or by the person, holds the file now. |
| The working tree file holds its bytes from before the run, or the bytes the run wrote with the moment the record noted. | A change of the person's gives the file another moment, even with the same bytes. The record notes the moment before the rename, so no written file lacks it. |
| Its index entries are the ones before the run, or, once the add started, one entry of the blob `git hash-object --path` gives the run's bytes. | `git add` of the run's bytes gives that entry and no other. |
| When a file of the record is the person's, nothing of the record is put back, and the record stays. The first commit's check then refuses the file with `lfs_file_uncommitted` as before. | A change the person made is never taken for Gluono's. |

| Rule | Reason |
| --- | --- |
| A run locks `gluono-configure.lock` in the git directory from its start to its end, and the system releases the lock when it stops the run. A record or a temporary file is a stopped run's only while no run holds the lock. The lock file stays. | A run in flight has the same files, and they are never taken from it. A file removed while another run waits on it gives two runs a lock. |
| A run waits up to 2 s for the lock. It then runs with no record and puts nothing back, as before. | Two configures of one folder at once, from the command line and the window, are rare and short. |
| The temporary files are those of the record's files, `<name>.gluono-<process id>.tmp`, the record's, and the conversion's `gluono-convert-index-<process id>` with git's `.lock` of it. | Gluono alone writes these names, and the lock says no run of Gluono writes them now. |
| Putting back first removes git's lock of the index when the plan names it. It then writes each file's bytes from before the run or removes it, then the index entries, then removes the temporary files and the record. A stop in between leaves the record, and the next run finds the rest. A file already put back holds its bytes from before the run. | Each step is safe to run again. |
| The run puts back only what its plan named, found again under the lock. Anything else it finds it leaves, and it writes no record over another run's. | The person confirmed what the plan named. |
| The plan names git's lock of the index when it removes it. It then names the files put back and the temporary files, as paths from the top folder. `gluono repo lfs set` prints `Removes git's lock <file>, left by the interrupted configure.` and `The last configure was interrupted. This run first restores: <files>.` The window shows the lines of [window.md](../ui/window.md), "Configure LFS". A plan with nothing else to do still runs to put them back. | The plan names what the run removes as it names what it changes. |
| A stop between the conversion's commit and the reset of its files is not recorded. The index then holds those files' entries from before the conversion. | The commit and the reset are one git command apart. |

## What each pattern matches

`gluono repo lfs show` prints the repository, its folder and its LFS state
from the working tree. For each tracked pattern of every attributes file,
it prints the number of files of the index the pattern matches and their
total size.

| Rule | Reason |
| --- | --- |
| A file counts when `git check-attr filter` says `lfs` for it. | git decides what LFS takes, every attributes file and macro included. |
| git names the pattern too: `git check-attr` reads a temporary attributes file in the git directory that sets each pattern's number. Each line is the pattern scoped to its folder, as `assets/**/*.bin` for `*.bin` of `assets/.gitattributes`, in git's order of the files. | git's matching, case rules included, then decides, and the deepest file's last line wins as it does for the filter. |
| A file LFS takes with no tracked pattern of the repository, as one the person's global attributes file names, counts under no pattern. | Only the repository's own files are its tracked patterns. |
| A working tree file that `lfs/pointer.rs` reads as an LFS pointer counts at its object's size. | A clone made without smudging holds pointers, and the cleaning code reads pointers with the same parser. |
| A size is printed as the window prints it, in units of 1024: `KB`, `MB` and `GB`. It has one decimal under 100 and none from 100 up, as `64 KB` and `2.6 GB`. | One size reads the same in the window and on the command line ([ui_text.md](../ui/ui_text.md)). |

## Cloning

Cloning puts a repository of a site into a new folder under a parent the
person picks. The window's **克隆** runs it, and so does
`gluono repo clone <path> [--into <parent>]`, whose parent is the
current folder when `--into` is not given. The command prints the percentage,
then the download's line, on a terminal alone. A clone whose download of
LFS files did not end is continued by the window's **继续下载** and by the
same command. `sites/repository_clone.rs` runs both.

| Rule | Reason |
| --- | --- |
| The address is `https://<host>/<path>.git`. git's credential helper is Gluono, as git setup writes it. | A machine without an SSH key clones from a site ([git_setup.md](../general/git_setup.md)). |
| The new folder is the last part of the repository's path. A folder that exists is refused with `folder_exists`, and a parent that is no folder with `folder_missing`. A folder that is the repository's recorded local folder and whose download has not ended is continued, as below. | A clone into an existing folder mixes two trees. Running the same command again is how a person retries a command that failed. |
| git runs as `git clone --progress` with `GIT_LFS_SKIP_SMUDGE=1`, and writes the pointers of the LFS files. Receiving objects maps to 0 to 75 percent, resolving deltas to 75 to 85, and updating files or filtering content to 85 to 100. The percentage only grows. | git prints a percentage for each phase, and the window's **克隆** button shows one number. Under git 2.34.1, git-lfs 3.0.2 printed no line for the 2,000 files it downloaded inside the clone. The button stayed at 75% to the end. |
| A clone whose attributes files track a pattern then runs `git lfs pull` as a step of its own, with `GIT_LFS_FORCE_PROGRESS=1`. Its progress line is read as an upload's is ("What a running configure shows"). The job's `step` is `clone`, then `download` with its `transfer`, and the row and the command line show them as they show a configure's. | git-lfs prints how far its download is, as it prints an upload's. A clone with no tracked pattern starts no git-lfs. |
| A cancel ends git and every program git started, git-lfs among them. The command line's Ctrl+C and the stop of the service are cancels. On Linux and macOS, git and git-lfs run in a process group of their own, which `SIGKILL` ends. On Windows, `taskkill /T /F` ends them. A clone that fails or is cancelled in git's step has its folder removed, and nothing is recorded. | git-lfs is git's child, and ending git alone left it downloading to its end while Gluono waited on its output. The person's parent folder keeps no half clone. A program git started can write a moment longer, so the removal is tried again for up to 2 s. |
| After git's step, `config.json` records the folder as the repository's local folder, and `clone_parent` records the parent. Both are written inside the configuration lock. A clone that tracks a pattern first writes the empty file `gluono-download` into its `.git`, and the end of the download removes it. | The row then shows **详情**, and the next clone starts in the same parent ([misc/config.md](../../misc/config.md)). The file stays until the download ends. A failure, a cancel, an ended service, a closed window and a restart all leave it. A refresh tests one file per local folder. |
| A download that fails or is cancelled keeps the folder and the file. The folder is a whole clone with the pointers checked out, and git-lfs keeps each object it fetched. The document's `is_download_unfinished` is `true`, and the row shows **LFS 文件未下载完** with **详情**, **继续下载** and **配置 LFS**. The command line prints the folder and the command that continues. | A download of thousands of objects is worth keeping, and a stopped network or service is the usual cause. |
| After each `git lfs pull`, ended or stopped, git's index is refreshed for the paths `git diff-files` names and `git diff` does not. | git-lfs refreshes the index for the files it wrote only when its pull ends. After a cut, `git status` named 1,000 files changed whose contents matched HEAD, and the refresh left it clean. |
| A continue runs `git lfs pull` again with the same progress. It removes the file at its end. git-lfs fetches only the objects the clone lacks. | git-lfs skips each object already in the clone's LFS store. The lab cut a download of 2,000 files at about half, and the continue fetched only the rest. |
| A continue fetches the rest of a cut object with `Range` when git-lfs stopped on its own, and the whole object when git-lfs was killed. | git-lfs keeps a stopped object's bytes as `.git/lfs/incomplete/<oid>.part`, and a killed git-lfs leaves them under a name no later run reads. The lab cut a file of 1 GiB at half under git 2.34.1 and 2.56.1, through the relay and from MinIO's signed address. |
| A download that stops removes the downloads in progress its git-lfs left in `.git/lfs/incomplete`. Such a file's name is an oid followed by digits. It is removed when it is new since the run's start, unwritten since its programs ended, and held open by no running process. | A cancel kills git-lfs, and `SIGINT` and `SIGTERM` leave the same file as `SIGKILL`: half of a 1 GiB object stayed after the continue. A git-lfs the person runs in the same clone holds its own file open while it writes it. No git-lfs reads a file of that name again. |
| A configure of a clone whose download has not ended runs as in any clone. A pointer in HEAD converts to itself, and a removed pattern converts nothing back. The file of a missing object is neither read nor rewritten. The LFS state, the pattern matches and a clean read the pointers and work as in any clone. | A refusal leaves no way out for a clone whose objects no server holds, whose download never ends. A clean reads pointers from git's history, and an object missing from the clone moves nothing. |
| A configure of a clone whose download has not ended keeps every LFS file and object the clone holds. The continue after it fetches the objects the clone lacked before the configure, and no other. | An object is named by the SHA-256 of its bytes, and git-lfs checks it at each download. A configure changes no committed pointer, so what the clone holds stays right, and the files it lacks stay the same set. |
