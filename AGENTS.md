# AGENTS.md

Gluono: a program for one person's machines that sets up the git already
installed there, so that a repository's large files live in a storage the
person chose (S3, R2, MinIO, a directory, SFTP) through standard Git LFS, and
plain `git add`, `git commit` and `git push` keep working.

It is written in Rust, as one Cargo workspace of two crates. `gluono` is the
program `gluono`: the service on `127.0.0.1:23245`, the command line, and
git's credential helper. `gluono_gui` is the window and the tray on Tauri 2.
The window's page is plain HTML, CSS and JavaScript under `gluono/frontend/`, and
the public download is one Cloudflare Worker under `worker/`.

Every agent working here follows the standard in
[`skills/core-code-author/`](skills/core-code-author/SKILL.md). This file is
the index. It states no rule it does not point to: **when a rule changes,
change it in `skills/` and leave this file pointing at it.**

## Reading order

**Must read before any work:**

| Document | What it settles |
| --- | --- |
| [design/general/product.md](skills/core-code-author/design/general/product.md) | What Gluono is, every settled decision with its reason, the fixed names, what it is not. |
| `tmp-docs/0.2.0.md` | The work file of the version in flight, in Chinese: what the version takes in, the mechanisms drafted so far, the experiments to run first, and the decisions waiting for the user. `tmp-docs/0.1.0.md` is the record of 0.1.0 and 0.1.1. Gitignored, on this machine. |
| [design/general/repository_tree.md](skills/core-code-author/design/general/repository_tree.md) | The tree, the two crates, and why each directory is its kind. |
| [coding_style/layout.md](skills/core-code-author/coding_style/layout.md) | Where a file goes: `under_score`, no grab-bag modules, library modules versus `cli/`, one `constants.rs` and one `errors.rs` per crate. |
| [design/general/architecture.md](skills/core-code-author/design/general/architecture.md) | Library versus `cli/`, the configuration document as the one source of truth, render versus apply. |
| [coding_style/rust.md](skills/core-code-author/coding_style/rust.md) | `rustfmt` and `clippy`, no panics, no `unsafe` in `gluono`, owned tasks, where each effect happens, secrets, the order of a file, doc comments. |
| [coding_style/error.md](skills/core-code-author/coding_style/error.md) | Existing error types first, the crate's own kinds in its one `errors.rs` with `thiserror`, a refusal as a code and its parameters. |
| [coding_style/comment.md](skills/core-code-author/coding_style/comment.md) | A comment names the thing and stops. The sentence shapes, English only, no narrated reasoning anywhere, the smallest change. |
| [design/general/development.md](skills/core-code-author/design/general/development.md) | Running from a checkout: `--dev` against `gluono_dev_root/`, port 23246, `GIT_CONFIG_GLOBAL`. |
| [agent_work_rule/commit.md](skills/core-code-author/agent_work_rule/commit.md) | One answerable author, no agent `Co-Authored-By`, one line `Section: text`, the checks before a commit. |
| [kill_on_sight.md](skills/core-code-author/kill_on_sight.md) | The self-check to run before you say you are done. |

**Selective read, the one your change touches:**

| Document | Open it when |
| --- | --- |
| [SKILL.md](skills/core-code-author/SKILL.md) | You want the whole standard on one page. |
| [coding_style/naming.md](skills/core-code-author/coding_style/naming.md) | Naming anything: Rust's casing, `is_` and `has_` booleans, constant prefixes, the product's fixed names. |
| [design/general/type_design.md](skills/core-code-author/design/general/type_design.md) | Adding or naming a type: one concept per type, explicit construction, each module's family. |
| [design/general/tests.md](skills/core-code-author/design/general/tests.md) | Writing or moving a test: the four blocks, parallel runs, the mirror rule, what a change owes. |
| [design/general/min_support.md](skills/core-code-author/design/general/min_support.md) | Adding a crate or moving the toolchain: the dependency rule and its table. |
| [design/general/files.md](skills/core-code-author/design/general/files.md) | Touching a path Gluono writes or `platforms/`: the roots on each system, every path Gluono writes, the `--dev` root. |
| [misc/config.md](skills/core-code-author/misc/config.md) | Touching `config/`, a field of `config.json` or `secrets.json`, or an export's payload: what each file holds, the rules of the format, unknown fields and kinds, secrets, writing, the files of 0.1.x, reorganizing a shape, the field reference. |
| [design/general/git_setup.md](skills/core-code-author/design/general/git_setup.md) | Touching `git_setup/`, `system/` or `init`, `deinit`, `credential`: the rendered file and its reasons, the include, the helper, the package managers. |
| [design/repository/sites.md](skills/core-code-author/design/repository/sites.md) | Touching `sites/`, a site's token or a repository's LFS state: the interface of a site kind, the sign-in, the token's life and its lock, the local folder, the cache. |
| [design/storage/storage.md](skills/core-code-author/design/storage/storage.md) | Touching `backends/` or a storage: the interface, the kinds, the S3 providers, the object layout, the stored moment, timeouts, retries and signed addresses. |
| [design/general/packaging.md](skills/core-code-author/design/general/packaging.md) | Touching `packaging/build/`, `packaging/install/`, the install checks or `release.yml`: the files of a release, how each package is built, the install scripts, what an install writes and an uninstall leaves, the workflow's two paths. |
| [design/general/limitations.md](skills/core-code-author/design/general/limitations.md) | Changing a behaviour a known limit names, or answering why something does not work: each limit, what a person sees, what they can do, the page of its rule. |
| [design/storage/cleaning.md](skills/core-code-author/design/storage/cleaning.md) | Touching `lfs/usage.rs`, `cleanup_plan.rs`, `trash.rs` or a clean: the in-use and obsolete sets, the rules of a clean, the cases with no clean, the move and what a stop leaves, the purge, the figures. |
| [design/repository/lfs.md](skills/core-code-author/design/repository/lfs.md) | Touching `lfs/batch.rs`, `lfs/relay.rs`, `service/` or `gluono serve`: the routes, who can call, what a batch returns for each kind, the checks, the errors git-lfs prints, an action's lifetime, starting and stopping, the log. |
| [design/repository/configure.md](skills/core-code-author/design/repository/configure.md) | Touching configuring a repository's LFS, `gluono repo lfs`, or cloning: the suggestion, the plan, the two commits, the push, what a failure leaves. |
| [design/general/export.md](skills/core-code-author/design/general/export.md) | Touching `config/config_export.rs`, `config_import.rs`, `export_passphrase.rs`, `gluono settings export` or `gluono settings import`: what an export holds, its format, the passphrase's rule, what an import does, the two commands. |
| [coding_style/javascript.md](skills/core-code-author/coding_style/javascript.md) | Touching `gluono/frontend/`, `demo/` or `worker/`: the page's code and its tests. |
| [design/ui/state_document.md](skills/core-code-author/design/ui/state_document.md) | Touching `service/` beside `lfs_routes.rs`, or what the page reads or asks: the document's fields, the jobs, the actions with their parameters and codes, the routes, the stream. |
| [design/ui/window.md](skills/core-code-author/design/ui/window.md) | Touching the window or the page: the one state document, the frame, the row, the buttons, the dialogs, each page as approved. |
| [design/ui/window_program.md](skills/core-code-author/design/ui/window_program.md) | Touching `gluono/gui/`, `gluono gui` or the service's registration: the host object, the stream, the tray, start at login on each system, what init and deinit do to the service. |
| [design/ui/visual.md](skills/core-code-author/design/ui/visual.md) | Touching `gluono/frontend/style.css`: the accent, the button tiers, frames, the colour variables. |
| [design/ui/ui_text.md](skills/core-code-author/design/ui/ui_text.md) | Writing any word the window or the command line shows. |
| [design/ui/ui_behavior.md](skills/core-code-author/design/ui/ui_behavior.md) | Adding an interaction: the idiom a screen reuses, effect timing, the two-press confirmation. |
| [doc-author/](skills/doc-author/SKILL.md) | Writing any `.md`: the gate before drafting, the kind of page, the rules and budgets, each language's register, the checklist after. |

## Commands

```bash
cargo run -p gluono -- --dev settings show   # a checkout, against gluono_dev_root/

cargo fmt --all -- --check                          # REQUIRED before every commit
cargo clippy -p gluono --all-targets -- -D warnings # REQUIRED before every commit
cargo test -p gluono                                # REQUIRED before every commit
node --test 'gluono/frontend/tests/**/*.test.js'    # REQUIRED before every commit
gitleaks dir .                                      # REQUIRED before every commit
gitleaks dir . -c .gitleaks_identity.toml           # REQUIRED before every commit
```

`gluono_gui` needs a web view's development files. Its `clippy` and its
build run in a container and in CI, which hold them. The page alone
opens with no build: `demo/index.html` in a browser.

The secret scan is a gate, not advice. A finding is either real and removed,
or safe and marked `gitleaks:allow` on its line. Never narrow a rule to
silence it.

## The tree

```text
Cargo.toml  rust-toolchain.toml
gluono/        The program's parts.
  core/        The crate `gluono`: src/ with main.rs, lib.rs, cli/,
               config/, sites/, backends/, lfs/, git_setup/, system/,
               platforms/, service/, constants.rs, errors.rs, words.rs;
               data/ the embedded unit templates and catalogs; tests/ the
               tests of the public API and the built program.
  gui/         The crate `gluono_gui`: the window and the tray on Tauri 2.
  frontend/    The window's page: index.html, style.css, app.js, bridge.js;
               tests/ the JavaScript tests.
demo/          The page over sample data: open demo/index.html.
packaging/     build/, install/, ci/, lab/.
skills/        This standard, and doc-author/.
tmp-docs/      The work file. Gitignored.
```

The public download, `worker/` and `gluono/core/src/public/`, is planned for
0.3.0 and does not exist yet. The interface design is approved:
`demo/index.html` is the reference, and a change to it is asked first. Full tree:
[design/general/repository_tree.md](skills/core-code-author/design/general/repository_tree.md).

## Conventions that bite

These are the ones agents get wrong most often. Each is spelled out in the
page named beside it.

- **Never commit unasked.** When work looks done, ask. One answerable author,
  no agent co-author trailer. A round's agent commits finished work on its
  own branch, and the lead merges and pushes only on the user's word.
  ([agent_work_rule/commit.md](skills/core-code-author/agent_work_rule/commit.md))
- **English only** in code, comments and the design pages. The work file and
  reports to the user are Chinese, in the plainest words.
  ([coding_style/comment.md](skills/core-code-author/coding_style/comment.md))
- **No panic outside tests.** No `unwrap`, `expect`, `panic!`, `todo!`,
  `unimplemented!` or indexing that can panic; return the fault.
  ([coding_style/rust.md](skills/core-code-author/coding_style/rust.md))
- **One `errors.rs` per crate.** A kind is declared there with `thiserror`
  and nowhere else. No `anyhow`, `Box<dyn Error>` or `String` as an error. A
  refusal a person reads is a code and its parameters, never a sentence.
  ([coding_style/error.md](skills/core-code-author/coding_style/error.md))
- **One module per effect.** Only `system/` starts a program, only
  `platforms/` has `cfg(target_os)`, only `cli/` reads arguments or the
  environment or exits.
  ([coding_style/rust.md](skills/core-code-author/coding_style/rust.md))
- **The window and the command line decide nothing alone.** What a
  repository, a storage or a site is offered, refused or shown is one
  library function that `cli/` and `service/` both call, and a change
  reaches both in one round.
  ([design/general/architecture.md](skills/core-code-author/design/general/architecture.md))
- **One behaviour on every system.** What Gluono does is the same on Linux,
  macOS and Windows. A change to one system's side checks the other two in
  the same round, and a difference a system forces is a written row with
  its reason.
  ([design/general/architecture.md](skills/core-code-author/design/general/architecture.md))
- **Every task is owned, and nothing blocks an async thread.** No dropped
  `JoinHandle`. A git process from async code is `tokio::process`, hashing
  runs in `spawn_blocking`.
  ([coding_style/rust.md](skills/core-code-author/coding_style/rust.md))
- **`gluono` links no web view.** Window and tray code is in `gluono/gui/`, and
  `gluono` never depends on `gluono_gui`.
  ([coding_style/layout.md](skills/core-code-author/coding_style/layout.md))
- **A new crate is a decision.** It is a row of the dependency table with its
  job, and the round reports it.
  ([design/general/min_support.md](skills/core-code-author/design/general/min_support.md))
- **A unit test is the `tests` module at the foot of its file.** A test
  listens on a port the system picks and sets no environment variable on its
  own process. ([design/general/tests.md](skills/core-code-author/design/general/tests.md))
- **Gluono never writes a developer's real git configuration from a
  checkout.** Development runs with `--dev` against `gluono_dev_root/`, and
  git reads the rendered lines through `GIT_CONFIG_GLOBAL`.
  ([design/general/development.md](skills/core-code-author/design/general/development.md))
- **Nothing deletes a stored object but `gluono/core/src/lfs/trash.rs`.** What a
  clean moves is decided by the pure `cleanup_plan.rs`, and a tag's objects
  are never in it.
  ([design/general/architecture.md](skills/core-code-author/design/general/architecture.md))
- **A storage's key never enters a repository, a log or the state document
  the page reads.** A type that holds a key or a token has no `Debug` or
  `Display` that shows it.
  ([coding_style/rust.md](skills/core-code-author/coding_style/rust.md))
- **A settled row of product.md is not reopened by an agent.** A change to it
  is asked of the user first.
  ([design/general/product.md](skills/core-code-author/design/general/product.md))
- **UI names are the field's technical terms as nouns, and hints carry no
  filler.** The names are fixed in product.md.
  ([design/ui/ui_text.md](skills/core-code-author/design/ui/ui_text.md))
- **No person, round or real machine in a tracked file.** No owner's name
  outside the copyright line, the README's author line and the repository's
  address. No round's number, no date of a decision, nobody named as having
  decided. An example's person is `iris`, its account `sample-account`, its
  address `127.0.0.1` or a documentation range. The identity scan checks it.
  ([agent_work_rule/commit.md](skills/core-code-author/agent_work_rule/commit.md))
- **Documents open with a definition and never end with a summary.** No
  "note that", no recap section, no em dash inside a sentence, no verb a
  machine does not perform. ([doc-author/SKILL.md](skills/doc-author/SKILL.md))
