# Cleaning

Cleaning is moving the obsolete LFS objects of a repository from its storage
into the storage's trash. The trash deletes each one for good 30 days after it
entered. `gluono/core/src/lfs/usage.rs` computes which objects are in use and which
are obsolete. `cleanup_plan.rs` decides what a clean moves, and `trash.rs` is
the only code that moves or deletes a stored object. The words in use,
obsolete, clean and trash are those of [product.md](../general/product.md). The object
layout and the trash key are in [storage.md](storage.md).

## The sets

A ref reaches an object when the tree of the commit it names holds a pointer
file of the object. A tag reaches the same way, and a tag that names a blob
reaches that blob's object. An object is in use when a branch tip, a
remote-tracking branch, the commit a worktree has checked out, or a tag reaches
it. It is obsolete when an older commit of the history holds it and no ref
reaches it. An object of the storage that the local clone's history does not
hold is in neither set.

git computes the sets on the local clone with three walks. The in-use set is
the first walk's objects and the second's:

| Walk | The objects of | Command |
| --- | --- | --- |
| Tips | the trees of the branches, the remote-tracking branches and each worktree's checked-out commit | `git rev-list --objects --no-walk --branches --remotes` with the commits of `git worktree list` |
| Tags | the trees and the blobs the tags name, kept as the tag-reached set | `git rev-list --objects --no-walk --tags` |
| History | every commit of every ref's history, less the objects in use, kept as the obsolete set | `git rev-list --objects --all` |

Each walk leaves out blobs of 1024 bytes or more with
`--filter=blob:limit=1024`. `git cat-file --batch-check` then keeps the small
blobs, and `git cat-file --batch` reads them. A blob is a pointer file when its
first line is a git-lfs spec version and one line is `oid sha256:` with 64 hex
digits. The size an object has in the sets is its pointer's.

| Rule | Reason |
| --- | --- |
| git alone reads the sets, never `git lfs ls-files`. | E8 measured 32 to 45 ms on 2,000 commits with git, and 0.5 to 0.9 s with git-lfs. |
| A worktree's checked-out commit counts as a branch tip. | A detached commit is the person's working state, and its objects stay in the storage. |
| Stashes, notes and the reflog make no object in use. A stash's objects count as obsolete, and an object only the reflog holds is in neither set. | [product.md](../general/product.md) names branch tips and tags alone. `git rev-list --all` walks `refs/stash` and leaves the reflog out. |
| A pointer file with `\r\n` line ends or with no size line counts as a pointer. | Two pointer files of one object can differ in their line ends. A tip's pointer that the parser skipped leaves the object obsolete through the other one. |
| Each object keeps the paths git listed it at. The plan prints it, and the figures count it, under the first of them in byte order. | The window's storage details group by file and by pattern. |

## What a clean moves

`cleanup_plan.rs` is a pure function. The storage's listing under each prefix
and the sets of each local clone go in. For each repository, the objects
to move with the bytes each frees come out. The bytes are the listing's sizes.

An object moves only when every rule below lets it:

| Rule | Reason |
| --- | --- |
| The storage holds it at its key under the repository's prefix. | A key of another prefix, of the trash or outside the layout is no object of this repository. |
| It is obsolete. | An object in use is one a checkout of a tip needs. |
| No tag reaches it. The plan checks the tag-reached set besides the in-use set. | A tag marks a version a person checks out at any time. |
| An object in neither set stays. | Another machine can have pushed it on a branch this clone has not fetched yet. |
| Two local clones of one prefix are joined, and an object moves only when each of them lets it move. | A mirror of the repository on a second site, a hosting account of product.md, can have a branch the first clone does not know. |

The moment an object was stored counts for none of the rules: an obsolete
object moves the day it was pushed. A machine whose unpushed branch uses an
object takes it back from the trash ("Taking back").

## When there is no clean

A clean runs on a machine with the repository's local clone, after
`git fetch --all --tags`. Each case below stops the clean of that repository
with its refusal code, before any object moves. The checks run before the fetch
and again after it. A linked worktree is checked like its repository, since it
shares the repository's refs.

| Case | Code | Reason |
| --- | --- | --- |
| The fetch failed, or ran past 30 minutes. | `clean_fetch_failed` | The branches other machines pushed are unknown. |
| The clone is shallow. | `clean_shallow` | Its older commits are missing, so the obsolete set is a guess. |
| The clone is partial: `extensions.partialClone`, or a remote with `promisor` or `partialclonefilter`. | `clean_partial_clone` | A pointer of a tip can be missing, and its object then looks obsolete through an older pointer. |
| The git directory has `info/grafts`, or a ref is under `refs/replace/`. | `clean_history_replaced` | Both change what git walks, and the sets then differ from those of every other clone. |
| No remote's address names the prefix's path, the prefix without a host at its start, whatever its host. | `clean_remote_missing` | A fork or a copy that names another repository's prefix does not know that repository's branches. |
| A remote of the prefix's repository leaves branches out of `git fetch --all`. Its refspec names one branch, as `git clone --single-branch` writes it, or is negative, or has a destination outside `refs/remotes/` and `refs/heads/`. Or the remote has `skipFetchAll`. | `clean_remote_incomplete` | A branch that is never fetched is a branch the sets do not know. |

`gluono storage clean` and the window's clean plan every repository of a
storage with a local folder on this machine. A repository with a refusal is
left out of the plan, and the others are cleaned.

## The move

A move into the trash is these requests to the storage, in order:

1. Stat the object at its key.
1. Copy it to its trash key, `_gluono/trash/<prefix>/<oid>`.
1. Stat the copy, and compare its size with the object's.
1. Delete the object at its key.

A restore takes the same steps from the trash key back to the object's key.
When the source is gone and the target is in place, an earlier run finished the
move, and the move counts as done. A stop at any step leaves the object in at
least one place:

| Stop | Leaves | The next run |
| --- | --- | --- |
| Before the copy ends | the object at its key, and no copy | plans the object again and moves it |
| After the copy, before the check ends | the object at its key and its copy | writes the copy again, checks it, deletes the object |
| After the check, before the delete ends | the object at its key and its copy | the same |
| A copy of another size | the object at its key and the wrong copy | writes the copy again |
| After the delete | the copy alone | plans nothing, since the listing lacks the object |

No machine locks a storage. Two cleans of one object at once end with the
object in the trash once: the later move finds the source gone and the copy
in place.

An SFTP storage's copy writes a temporary file beside the trash key and
renames it there. A connection that drops during the copy leaves the object
at its key and that temporary file. No list returns the file, and the
storage's next connection removes it. The lab cut a 1 GiB move by stopping
the server's session, and again by taking the server off the network. Each
time, a second move ended with the copy alone.

| Rule | Reason |
| --- | --- |
| Only `trash.rs` calls a storage's delete or copy, and a unit test of it fails on such a call in any other file. The one exception is `backends/backend.rs`, which deletes the objects `storage add` checks a storage with. | The decision to delete data has one place, and it is tested hardest. |
| The trash moves only the objects of a plan into it. Its move takes a plan's part of a repository, never an oid. | An object no plan named never reaches the trash. |
| The copy's `stored_at` is the moment it entered the trash. A restore sets the object's `stored_at` to the moment of the restore. | The 30 days of the trash count from the moment an object entered it, and an object that enters again starts them again. |

## The trash and the purge

An object stays in the trash 30 days from the moment it entered, then the purge
deletes it for good. The purge lists `_gluono/trash/` of the storage, takes back
what this machine uses ("Taking back"), and deletes each other
key of the layout whose `stored_at` is 30 days or more before its clock. It
stats each such key again before the delete, and keeps one that entered the
trash again after the list.
A key under `_gluono/trash/` outside the layout stays, and the purge never
lists `_gluono/check/` or any other key.

| Rule | Reason |
| --- | --- |
| The purge's clock is a parameter. | A test runs it at 29 and at 30 days. |
| The service runs the purge of each storage at its start and every 24 hours. | A late purge keeps an object longer, never shorter, and each machine then lists a storage's trash once a day. |
| The purge acts on the whole trash, every prefix's. | The 30 days hold for every object alike, and each machine of the person runs it. |

Emptying the trash deletes every object of a storage's trash at once,
whatever its age, on the person's word: **清空回收站** in the window, or
`gluono storage purge`. `LfsTrash::listing` lists `_gluono/trash/` and keeps the keys
of the layout, and the person reads that listing. `LfsTrash::empty` then takes
back what this machine uses and deletes the other objects of the listing, each
stated again before its delete, on the purge's own path of deletion.

| Rule | Reason |
| --- | --- |
| Only `LfsTrash::listing` builds a listing, and the emptying deletes the objects of a listing and no other. A key under `_gluono/trash/` outside the layout stays. | The person confirmed the list they read, and nothing else reaches the delete. |
| An object whose `stored_at` differs from the listing's in whole seconds stays. | It entered the trash again after the list. An S3 list gives `LastModified` to the millisecond and a stat gives `Last-Modified` to the second. |
| An emptying that fails on some objects ends in `purge_incomplete`, and the others are gone. | The person runs it again for the rest. |

## Taking back

Taking back moves an object of the trash back to its key when a machine still
needs it. It uses the trash's own restore, and it runs at two moments:

| Moment | What goes back | Reason |
| --- | --- | --- |
| A batch download of an object missing at its key | That object, when its trash key holds it, 16 objects of the batch at once. The batch then answers as for a stored object. | A checkout of a commit whose object a clean moved gets the object with no command. A push that reused an object while a clean moved it leaves the object in the trash, and the first download brings it back. |
| The service's start and every 24 hours, before the purge of each storage, and the start of an emptying | Each object of a prefix's trash that a local clone of the prefix uses: the objects of its tips and of its tags, read from its own refs with no fetch. | A branch this machine has not pushed uses objects no other machine knows of. The machine that needs them takes them back before its trash deletes anything. |

| Rule | Reason |
| --- | --- |
| A download looks at the trash only for an object missing at its key. A batch of stored objects makes no request more. | A download pays nothing for a case that is rare. |
| An upload batch looks at no trash. An object missing at its key is uploaded again. | git-lfs then sends the bytes, and the object is whole at its key. |
| Every local clone counts, also one a clean refuses: shallow, partial, or of replaced history. | Taking back can only keep more. |
| A prefix with a local clone git fails to read keeps its whole trash on this machine: the purge and the emptying delete none of its objects. | What that clone uses is unknown. |
| The step reads the trash's list once, the list the purge then deletes from. | Each machine lists a storage's trash once a day, as before. |
| `LfsTrash::purge` and `LfsTrash::empty` take the objects in use and take them back first. Only `trash.rs` copies and deletes. | Nothing is deleted from a trash before this machine took back what it uses. |
| An object the emptying takes back is no longer in the trash, and the count of deleted objects lacks it. | The person's list named it, and this machine uses it. |
| A `--dry-run` and a plan take nothing back. | They move nothing. |
| Two take-backs of one object at once end with the object at its key and no copy in the trash. A move whose copy fails while its source is gone and its target holds the source's size counts as done. A delete of the source that fails is tried again, up to 4 times 100 ms apart, and counts as done once the source is gone. | Two downloads, or a download and the step, can restore one object at the same moment. The second then finds the source taken from under its copy, and Windows refuses to delete a file another copy still reads. Without it a download answered 502, on CI runs 51900981239 and 51916239519. |
| The service log has one line `take back <storage> <prefix> <oid>` for each object taken back. The window and the command line say nothing of it. | Nothing is left for the person to do. The log tells where an object went. |

Three limits remain:

- An object 30 days in the trash is deleted. A machine that needs it after
  that finds it gone, unless that machine ran its service in those 30 days.
- While one machine keeps a branch it has not pushed and another machine
  cleans again, an object moves into the trash and back once per clean. It
  is never lost.
- An object cleaned 30 days ago, pushed again, and cleaned again on one
  machine while another machine purges: the purge's second stat can come
  before the new copy and its delete after it. The purge then deletes the new
  copy, and the object is gone.

## The figures

`storage_figures.rs` computes what the window and `gluono storage show`
show of a storage, from its listing and from the sets of each local clone
that uses it. `read_storage_figures` in `storage_clean.rs` reads those sets
for the service and for the command line alike:

| Figure | Is |
| --- | --- |
| A storage's size and objects | the bytes and the number of every object at a key of the layout, the trash's among them; a key outside the layout counts in no figure ([storage.md](storage.md), "The object layout") |
| A storage's trash | the bytes of the trash keys of the layout |
| A prefix's size and objects | the bytes and the number of its objects at their keys |
| A prefix's trash | the bytes of its trash keys |
| A prefix's in use and obsolete | the bytes of its objects at their keys in each set, or none without a local clone |
| A file's in use, obsolete count and obsolete | the bytes of its objects in use, the number and the bytes of its obsolete ones |

| Rule | Reason |
| --- | --- |
| An object counts under the first path git listed it at. | The bars of the files then add up to the prefix's figures. |
| A path's tracked pattern is the one `git check-attr` names in the clone, with its folder for a sub-folder's file. `gluono repo lfs show` counts the same way ([configure.md](../repository/configure.md), "What each pattern matches"). A path git gives no LFS filter now counts under no pattern. | The figures and `gluono repo lfs show` then group one file under one pattern, a sub-folder's pattern among them. A path of an older commit has no file, and git matches its name alone. |
| An object in neither set counts in its prefix's size and objects and in its storage's, and in no other figure. | Neither name fits an object this history does not hold. |
| Two local clones of one prefix are joined. An object in use in either is in use, and one obsolete in either and in use in neither is obsolete. | The in-use figure follows the same side as the plan. |

## The commands

The clean dialog, the dialog that empties the trash and the commands below
show one list, built by `version_list.rs`: by repository, by file, by
version. A version is named by the commit `gluono repo lfs versions` gives
it, the oldest commit of every ref's history whose file at the path holds
its pointer (`file_versions.rs`). A commit's time is in the local time zone,
`2026-12-23 14:05`.

| Rule | Reason |
| --- | --- |
| Files go largest first, then by path, and each file's versions newest commit first. A version of no known commit goes last. | The window and the command line show one plan in one order. |
| An object goes under the first path in byte order its clone's history lists it at, or under its oid when the history has none. | The figures count it there ("The figures"). |
| A trash's repository with no local folder here has the count and the bytes of its objects alone. | Its history is on no disk of this machine. |
| The versions of a repository's files come from one walk of every ref's history: one `git log` gives the files each commit changes, and two `git cat-file` read their pointers, however many files the list has. Up to 16 files are named on git's command line, and more walk every file. | One `git log` per file took 112 s for a plan of 2,000 files over 8,000 commits, and one walk takes 0.6 s. Git matches each named file against each commit's changes, so many named files walk slower than every file. |
| The output of that `git log` is read as it arrives, and only the changes of the listed files are kept. | A walk of every file lists each commit's every change. Read whole, 20,200 commits of 31 changes each took 150 MB, and read as they arrive 21 MB. |

| Command | Does |
| --- | --- |
| `gluono repo lfs clean [<path>]` | In a local clone, or in the local folder recorded for the repository named: fetches, prints the plan by file and by version with sizes and the total, asks `[y/N]`, moves. `--yes` moves without asking, `--dry-run` moves nothing. |
| `gluono repo lfs versions <path>` | In a local clone: each version of a file with its commit, the commit's time and size. Each is in use, obsolete, in the trash or not in the storage. |
| `gluono repo lfs restore <oid>` | In a local clone: asks `[y/N]`, then moves an object out of the trash. A path and a commit in place of the oid name the version of that file in that commit. `--yes` moves without asking. |
| `gluono storage clean <name>` | Plans every repository of the storage with a local folder here, asks once, moves. It takes `--yes` and `--dry-run` too. |
| `gluono storage purge <name>` | Lists the storage's trash by repository, by file and by version with the total, asks `[y/N]`, deletes the listed objects for good. `--yes` deletes without asking, `--dry-run` deletes nothing. |
| `gluono storage show <name>` | The window's storage details: the kind, the address, the state and the objects, then per repository in use, obsolete and trash, or the total and the trash without a local folder here. The files follow, by pattern or with `--by file` by file, largest first. |
| `gluono repo lfs show [<path>]` | In a local clone, or in the local folder recorded for the repository named, after its LFS state: the repository's in use, obsolete and trash in its storage, as the window's repository details. A repository on its site's LFS prints none. |
