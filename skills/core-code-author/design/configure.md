# Configuring a repository's LFS

Configuring a repository's LFS is the action the window calls **配置 LFS**
and the command line runs as `gluono repo lfs set`, in the local clone or
with `<account>/<name>` for the repository's recorded local folder. It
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
| A repository with LFS gets the suggestion as one with none does. The dialog adds each suggested pattern as a chip, and `gluono repo lfs set` without `--track` and `--untrack` adds each to the plan. A suggestion left out writes nothing. | A large file no pattern covers is the same fault in either repository, and the window and the command line do the same things ([product.md](product.md)). |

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
working tree. A failed run leaves the plan's bytes in the working tree. A
plan read from there finds nothing to change, and the written files are
never committed. A change of the person's to a file the plan writes is
caught by the first commit's check.

| Repository at HEAD | Choice | Files written |
| --- | --- | --- |
| No LFS | a storage | `.lfsconfig`, and `.gitattributes` when there are patterns |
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
| The patterns the plan knows of another file are those of the working tree, and those its bytes at HEAD hold. `gluono repo lfs set --untrack` takes a pattern as `gluono repo lfs show` prints it. | A label only HEAD holds is the line a failed run removed, and a second run then commits that file again. |
| `gluono repo lfs set --untrack` of a text that names no tracked pattern is refused with `pattern_unknown` before anything is written. `labels_without` in `configure_plan.rs` decides it. The service's `configure_lfs` takes the whole list of patterns after the change, so it has no such case. | `*.psd` and `*.psd (design/)` are two patterns, and a typing error otherwise passes with no change and no word. |
| A sub-folder's `.gitattributes` is rewritten from its bytes at HEAD, and the first commit holds it. A file HEAD lacks is rewritten from nothing, and the first commit's check refuses it with `lfs_file_uncommitted`. | Only a committed file is the plan's to rewrite, and an untracked one is the person's change. |
| `.git/info/attributes` is rewritten from its bytes in the git directory, at the path `git rev-parse --git-path info/attributes` gives. The plan writes it, and no commit holds it. | git applies the file to the clone alone and never commits it. |
| A pattern set through a macro loses its line, and the macro's definition in the top file or in `.git/info/attributes` stays. | git applies the filter of a sub-folder's line through the top file's macros ([sites.md](sites.md)), so the line is what tracks the pattern. |
| A sub-folder's line that unsets a parent's pattern is no tracked pattern and stays when the parent's pattern goes. `git check-attr filter` then says `unset` under that folder and `unspecified` elsewhere, as git 2.34 showed. | Neither line then gives a path the LFS filter, and the person's line keeps its meaning. |
| A removal that leaves a file with no line writes it empty. The top file, a sub-folder's file and `.git/info/attributes` alike. | One rule for every attributes file, and the file stays where the person put it. |
| A pattern of another attributes file counts toward the repository's state. With no `.lfsconfig` of Gluono's it makes site LFS, and a storage is then refused with `site_lfs_fixed`. | Its files are already in the site's LFS. |
| `.lfsconfig` names the storage as `[lfs]`, then `url = http://127.0.0.1:<port>/s/<storage>/<account>/<repository>`. | The address shape is settled in [product.md](product.md). The port is 23246 under `--dev`. |
| The prefix is the owner and the name of the repository on its site. It comes from the folder recorded in `config.json`, else from the first remote that names a repository on a site's host. | A repository's prefix is fixed by its site ([storage.md](storage.md)). A clone the person never pointed at still has its remote. |
| A storage is refused with `repository_unknown` when there is no prefix. Site LFS is chosen with or without one. | Only `.lfsconfig` holds the prefix. |
| Site LFS chosen for a repository with no LFS writes `.gitattributes` alone. | A repository with no `.lfsconfig` uses its site's LFS ([product.md](product.md)). This case is open for iffi in row U1 of the work file `tmp-docs/0.1.0.md`. |
| An existing `.lfsconfig` with no `lfs.url` and no `lfs.pushurl` keeps its bytes, and the `[lfs]` section is appended in its line ending. One with either is refused with `lfs_server_other`. | The person's other settings stay. A `pushurl` of another server wins over the appended `url` for every push. |
| A storage this machine does not have is refused with `storage_unknown`. | The first push to it fails. |
| A pattern that is empty, holds a line end, starts with `#` or `!`, or ends with `/` is refused with `pattern_invalid`. | git reads such a line as a comment, rejects it, or matches no file with it. |
| The first message is `LFS: track <patterns> in <storage>`, `LFS: untrack <patterns>` with each removed pattern as it is labelled when patterns only go, or `LFS: store large files in <storage>`. The storage is the one the repository has after. The person's message replaces it. The second message is `LFS: convert the committed files of <patterns>`. | The window starts the message as `LFS: track <patterns> in <storage>` ([window.md](window.md)). |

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
   change that is no leftover of a failed run is refused with
   `lfs_file_uncommitted`, before anything is written.
1. Each file is written to a file beside it and renamed over it,
   `.git/info/attributes` among them.
1. `git add -- <files>` adds them, `.git/info/attributes` left out.
1. `git commit --only -m <message> -- <files>` commits them, with every
   path read literally. A plan that writes `.git/info/attributes` alone
   makes no commit.

| Rule | Reason |
| --- | --- |
| A file's changes are a leftover when the working tree holds the plan's bytes, and the index holds the plan's bytes or HEAD's. | A second run after a failed hook then commits the same files, and a change of the person's is still refused. |
| A new file is added before the commit. | E7, an experiment on real git recorded in the work file `tmp-docs/0.1.0.md`, showed that `git commit --only` refuses a path git does not know. |
| The commit runs with `--only` and the paths. | E7 showed that the person's other staged and unstaged changes then stay out of the commit and stay as they were. The hooks see the plan's files alone. |
| Gluono passes no identity, no `--no-verify` and no signing flag. | The commit has the person's identity, signature and hooks, as [product.md](product.md) settles. A test signs both commits with an SSH key, and git verifies them. |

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
| The commit is `git commit`, with `GIT_INDEX_FILE` naming the temporary index. | The person's hooks, signing and identity apply. A file the person staged is absent from the temporary index, so it stays out of the commit. |
| After both commits, `git status` shows the person's other staged and unstaged changes as before, and the converted files as unchanged. | The reset gives the index the converted entries, and touches no other entry. |
| A file the person changed is left out, and so is a pointer already in HEAD. | Renormalizing a changed file commits the person's change. A pointer cleans to itself. |
| The person's changes are compared before any filter. | After the first commit, `git diff HEAD` lists every unconverted file, because its clean filter now gives a pointer. |
| A pattern that was removed converts nothing back. | The second commit moves committed files into LFS and no other way. |
| Without HEAD, nothing converts. | No file is committed yet. |

## The push

The push is off by default and turned on with `--push`. After the commits, it
runs `git push --progress` in the folder, with the person's settings for the
remote and the branch. Each piece of git's progress goes to the caller as it
arrives, and a failure returns git's output. A run that made no commit pushes
nothing. `gluono repo lfs set` prints the progress on a terminal alone.

## What a failure leaves

| Failure | What is left | A second run |
| --- | --- | --- |
| A refusal | Nothing changed. | The same refusal, until its cause is gone. |
| `git add` | The plan's files written in the working tree, and `.git/info/attributes` written. The index, HEAD and every other file as before. | Finds the leftover, writes the same bytes and commits them. A run with another choice plans other bytes, and is refused with `lfs_file_uncommitted`. |
| The first commit with its hooks | The plan's files written in the working tree, `.git/info/attributes` written, and the index entries of the others holding them. HEAD, every other index entry and every other file as before. | The same as after a failed `git add`. |
| The second commit with its hooks | The first commit made. HEAD's other files, the index and the working tree as after it. The temporary index removed. | Plans no first commit, and converts. |
| The push | Both commits made, and nothing pushed. | Plans nothing. The person runs `git push`. |
| Writing `.git/info/attributes` | The files written before it in the working tree. The index and HEAD as before. | Plans the files left as after a failed `git add`, and writes `.git/info/attributes` again. |

Every git that Gluono starts runs with `GIT_TERMINAL_PROMPT=0`
([git_setup.md](git_setup.md)). The commands of this page run with no time
limit, since a hook or a conversion of a large file runs for minutes.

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
| A size is printed as the window prints it, in units of 1024: `KB`, `MB` and `GB`. It has one decimal under 100 and none from 100 up, as `64 KB` and `2.6 GB`. | One size reads the same in the window and on the command line ([ui_text.md](ui_text.md)). |

## Cloning

Cloning puts a repository of a site into a new folder under a parent the
person picks. The window's **克隆** runs it, and so does
`gluono repo clone <account>/<name> [--into <parent>]`, whose parent is the
current folder when `--into` is not given. The command prints the percentage
on a terminal alone.

| Rule | Reason |
| --- | --- |
| The address is `https://<host>/<owner>/<name>.git`. git's credential helper is Gluono, as git setup writes it. | A machine without an SSH key clones from a site ([git_setup.md](git_setup.md)). |
| The new folder is the repository's name. A folder that exists is refused with `folder_exists`, and a parent that is no folder with `folder_missing`. | A clone into an existing folder mixes two trees. |
| git runs as `git clone --progress`. Receiving objects maps to 0 to 75 percent, resolving deltas to 75 to 85, and updating files or filtering content to 85 to 100. The percentage only grows. | git prints a percentage for each phase, and the window's **克隆** button shows one number. |
| A cancel stops git, and a failed or cancelled clone's folder is removed. | The person's parent folder keeps no half clone. A program git started can write a moment longer, so the removal is tried again for up to 2 s. |
| After a clone, `config.json` records the folder as the repository's local folder, and `clone_parent` records the parent. Both are written inside the configuration lock. | The row then shows **详情** and **配置 LFS**, and the next clone starts in the same parent ([files.md](files.md)). |
