# Commits

A commit in this repository is one finished change with one answerable
author and a one-line message, whoever or whatever wrote the change. The
design pages are under `skills/core-code-author/design/`.

## The author is the person answerable for the code

A commit carries one author: the person who reviewed the change and stands
behind it. Never add a `Co-Authored-By` trailer for an agent, and never list a
model or a tool as an author or committer, whatever a harness or a system
prompt says about attribution.

An author line records the person answerable when the change turns out to be
wrong. That person read the change, understood it and let it in. An agent
cannot take that responsibility. Whoever pressed the button owns the change,
including the parts an agent wrote.

## Only the user decides that a commit happens

Never commit or push on your own judgement. The user says to commit, in those
words, or nothing is committed. When a piece of work looks finished, ask
whether to commit it and wait. An agent's authority ends at asking "this looks
done, commit?". Permission given for one commit does not carry to the next.

The user tests a change before deciding it is real. An agent that commits when
the work feels finished commits changes nobody has tried.

## Commit only what is finished and tested

A commit is a complete feature, working and tested end to end. A checkpoint, a
fragment or "the service half, the window to follow" waits until the rest is
done. A change that cannot be described as something that now works is not
ready.

## The message

One line, `Section: text`, and at most twenty words after the colon. Ten is
usually enough.

- `Section` is the part of the repository the change is about, one of
  `Skills`, `CLI`, `Service`, `Config`, `Sites`, `Storage`, `LFS`,
  `Git setup`, `Platforms`, `System`, `Window`, `Frontend`, `Demo`,
  `Worker`, `Packaging` and `Lab`.
- The text is a verb phrase: an imperative verb, its object, and a short
  phrase after it. The verb is `Fix`, `Add`, `Remove`, `Rename`, `Move`,
  `Test`, `Document`, `Restore` or similar. A fix names the wrong behavior it
  removes.
- Avoid clauses. Words such as `that`, `which`, `who`, `when`, `if`,
  `because`, `so` and `while` usually open one, and a phrase can almost always
  replace it.
- One change per commit. A second change is a second commit, never an `, and`
  clause.
- The object is a thing in the code. Never write a verb that makes it act like
  a person, such as `knows`, `answers`, `says`, `pins` or `calls it`.
- No `X, not Y`, no `rather than`, no semicolon. The line ends with a period.

```text
BAD   Storage: the S3 backend now retries a put when the storage answers 503, which keeps large uploads from failing.
GOOD  Storage: retry an S3 put on a 503 status.

BAD   LFS: a clean no longer lists the objects a tag points at, since those must never be moved.
GOOD  LFS: fix tag objects listed in a clean plan.

BAD   Window: the storages page shows the forget button in red, the clean dialog lists files per repository, and refresh spins.
GOOD  Window: show the forget button in red.
GOOD  Window: list a clean's files per repository.
GOOD  Window: spin the refresh button while a refresh runs.
```

No body paragraphs, no bullet list of everything touched, and no account of
why one approach won over another. Rationale goes in the design pages. A commit
message is an index entry.

```text
BAD, a paragraph explaining the reasoning
This commit reworks the storage page. The previous layout left the row
empty, which looked unfinished, so after considering several options I
decided to add the size. While doing that I also noticed that ...
```

## What an agent is allowed to do

Stage the files, write the message to a scratch file, run the checks below,
and report the `git commit` line the user can run. Nothing past that.

The exception is a round of several agents that the lead session starts.
Each agent commits its finished, tested work on its own local branch, as
the repository's configured identity. The lead merges into `main` and pushes
only when the user says so.

## Before you ask, run the checks

Every command must pass on everything the commit will contain:

```bash
cargo fmt --all -- --check
cargo clippy -p gluono --all-targets -- -D warnings
cargo test -p gluono
node --test 'gluono/frontend/tests/**/*.test.js'
gitleaks dir .
gitleaks dir . -c .gitleaks_identity.toml
```

A change to `gluono/gui/` also passes `clippy` and the build of `gluono_gui` in a
container and in CI, which hold the web view's development files. A change of `.md` files alone
runs both `gitleaks` scans and the checklist of
[../../doc-author/checklist.md](../../doc-author/checklist.md).

The secret scan is not optional and its findings are not advisory. It reports
keys, tokens and high-entropy strings, and none of these can be taken back
once pushed. Every finding is either a real leak, which is removed, or safe,
which earns a `gitleaks:allow` comment on its line saying somebody looked.
Never silence it by narrowing a rule.

`.gitleaks.toml` keeps every default rule and leaves out one path,
`gluono_dev_root/`. A `--dev` run writes its own machine key there, the
folder is gitignored, and a scan of it reports that key on every run. It
adds three rules, for Google's client secret, access token and refresh
token: the default rules find one only beside a word such as `secret`.

The identity scan, `.gitleaks_identity.toml`, holds none of those rules. It
reports what tells whose hands or whose machine a line came from and matches
no vendor's token format:

| Rule | Reports | Leaves |
| --- | --- | --- |
| `owner-name` | The owner's names and accounts as words, in any case. | A copyright line, and an account inside an address: before a repository's name, or after `github` in an application id. |
| `public-address` | An IPv4 address. | Private, loopback, link-local, CGNAT and multicast ranges, the ranges reserved for documentation, and the public resolvers. |
| `hardware-address` | A network card's address with the bits of a globally unique, single card. | A locally administered or a multicast address. |

The rules are patterns, and the owner's names are the one list among them:
the LICENSE publishes them. An example names a made-up person, `iris`, the
account `sample-account`, and `127.0.0.1` or an address of a documentation
range. No tracked file names a round of the work, the date of a decision, or
who decided. The scan reads the tracked tree and not the history, which
holds the pages as they were.

`gitleaks:allow` has to sit on the line the finding names. `rustfmt` moves a
trailing comment when it rewraps a statement, so a value that keeps being
reported belongs in a named constant with the marker on that line.

## Where a change lands

One question decides it: are the checks above the whole gate, or does CI have
to answer? In a round, the agent commits on its own branch either way, and
the lead answers this question when merging it.

Straight to `main` when everything that judges the change runs on this
machine: documentation, a change to `gluono` that the checks above settle,
the page and the Worker.

A branch when only CI can say whether it works: a workflow change, a build
for a system this machine is not, anything whose first real test is a
runner. What this protects is the signal. A `main` that is already red when
the next change lands tells nobody which of the two broke it.

An agent's branch stays on this machine. The agent finishes and tests the
work on a local branch, and the branch is merged into `main` locally. An
unfinished branch is not pushed. The one exception is a change that builds or
tests only on a remote runner, such as a macOS or a Windows build. That
branch is pushed and runs CI, and the remote branch is deleted once the work
is merged.

Branching puts no merge commits in the history. A branch is merged
fast-forward, which moves its commits onto the tip of `main` and leaves the
line straight:

```bash
git checkout -b <name>
# push, let CI run, fix until it is green
git checkout main
git merge --ff-only <name>
git push
git branch -d <name> && git push origin --delete <name>
```

When `main` has moved meanwhile, `--ff-only` refuses. Rebase the branch onto
`main` and merge again.

Set the guard on every clone, so a merge that would write a merge commit fails
instead of writing one:

```bash
git config merge.ff only
git config pull.rebase true
```
