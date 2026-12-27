---
name: core-code-author
description: The Gluono engineering standard. Read before writing or changing
  any code in this repository, Rust or JavaScript. Covers where a file goes,
  naming, the order of a file, comments and doc comments, the one errors.rs
  each crate keeps, the configuration document as the source of truth, the
  render and apply split, the window's page and its rules, tests, the
  dependency table and commits. Use when writing a type, reviewing a diff,
  naming anything, choosing an error kind, adding a crate, or planning a
  change before implementing it.
---

# Gluono engineering standard

The Gluono engineering standard is the set of rules every person and every
coding agent follows when changing this repository. Each rule is written
once, in one page of this folder, with its reason.

Read this file first, then the pages your change touches.

## The pages

The standard has four folders and two pages beside them.

**`coding_style/`**, the surface rules: where a file goes, how a thing is
named, how a file is laid out.

| Page | Settles |
| --- | --- |
| [coding_style/layout.md](coding_style/layout.md) | Where a file goes: `under_score` names, no grab-bag directories, library modules versus `cli/`, the two crates, one `constants.rs` and one `errors.rs` per crate, the embedded files. |
| [coding_style/naming.md](coding_style/naming.md) | Rust's casing, `is_` and `has_` booleans, constant prefixes, the product's fixed names in the code. |
| [coding_style/rust.md](coding_style/rust.md) | The toolchain, `rustfmt` and `clippy`, no panics, no `unsafe` in `gluono`, async and blocking work, where each effect happens, secrets, the order of a file, visibility, doc comments. |
| [coding_style/error.md](coding_style/error.md) | Existing error types first, the crate's own kinds in its one `errors.rs`, a refusal as a code and its parameters, `# Errors` on every public function that returns `Result`. |
| [coding_style/comment.md](coding_style/comment.md) | A comment names the thing and stops. The sentence shapes, no narrated reasoning, UI copy, the smallest change. |
| [coding_style/javascript.md](coding_style/javascript.md) | The page's code under `gluono/frontend/`: no toolchain, the order of a file, how state reaches the page, how a string reaches the screen, its tests. |

**`design/`**, the judgment: how the program is cut and why. Its pages lie
in four folders. `general/` holds what belongs to the whole program,
`repository/` what a site and a repository do, `storage/` what a storage
does, and `ui/` the window and every word a person reads.

`design/general/`:

| Page | Settles |
| --- | --- |
| [product.md](design/general/product.md) | What Gluono is, every settled decision with its reason, the fixed names, what it is not. |
| [repository_tree.md](design/general/repository_tree.md) | The tree, and why each directory is its kind. |
| [architecture.md](design/general/architecture.md) | Library versus `cli/`, the configuration document as the one source of truth, render versus apply. |
| [type_design.md](design/general/type_design.md) | One concept per type, explicit construction, the naming families of Gluono's types. |
| [tests.md](design/general/tests.md) | The four blocks, parallel runs, the mirror rule, what cleaning's tests pin, what a change owes. |
| [development.md](design/general/development.md) | Running from a checkout: `--dev` against `gluono_dev_root/`, port 23246, `GIT_CONFIG_GLOBAL`. |
| [min_support.md](design/general/min_support.md) | The pinned toolchain, Tauri 2, the dependency rule and its table. |
| [files.md](design/general/files.md) | The roots on each system, every path Gluono writes, the `--dev` root. |
| [git_setup.md](design/general/git_setup.md) | The rendered file and its reasons, the include, the helper, init and deinit, the package managers. |
| [export.md](design/general/export.md) | What an export holds, its format, the passphrase's rule, what an import does, the two commands. |
| [packaging.md](design/general/packaging.md) | The files of a release, how each package is built, the install scripts, what an install writes and an uninstall leaves, the workflow's two paths. |
| [limitations.md](design/general/limitations.md) | What Gluono does not guard against and does not do: each limit, what a person sees, what they can do, and the page of its rule. |

`design/repository/`:

| Page | Settles |
| --- | --- |
| [sites.md](design/repository/sites.md) | The interface of a site kind, the sign-in, the token's life and its lock, a repository's LFS state, the local folder, the cache. |
| [configure.md](design/repository/configure.md) | Configuring a repository's LFS and cloning: the suggestion, the plan, the two commits, the push, what a failure leaves. |
| [lfs.md](design/repository/lfs.md) | The service's LFS routes: who can call, what a batch returns for each kind, the checks, the errors git-lfs prints, an action's lifetime, starting and stopping, the log. |

`design/storage/`:

| Page | Settles |
| --- | --- |
| [storage.md](design/storage/storage.md) | The interface, the kinds, the S3 providers, the object layout, the stored moment, timeouts, retries and signed addresses. |
| [cleaning.md](design/storage/cleaning.md) | The in-use and obsolete sets, the rules of a clean, the cases with no clean, the move and what a stop leaves, the purge, the figures. |

`design/ui/`:

| Page | Settles |
| --- | --- |
| [window.md](design/ui/window.md) | The window: the one state document, the frame, the row, the buttons, the dialogs, refresh, and each page and dialog as approved. |
| [window_program.md](design/ui/window_program.md) | The host object, the stream, the tray, start at login on each system, what init and deinit do to the service. |
| [state_document.md](design/ui/state_document.md) | The document's fields, the jobs, the actions with their parameters and codes, the routes, the stream. |
| [visual.md](design/ui/visual.md) | What the accent means, the button tiers, frames, the colour variables. |
| [ui_text.md](design/ui/ui_text.md) | How a name and a hint are worded. |
| [ui_behavior.md](design/ui/ui_behavior.md) | Which idiom a screen reuses, effect timing, the two-press confirmation, asking before inventing an interaction. |

**`misc/`**, the definition of what Gluono stores.

| Page | Settles |
| --- | --- |
| [misc/config.md](misc/config.md) | `config.json` and `secrets.json`: what each holds, the rules of the format, unknown fields and kinds, secrets, writing, the files of 0.1.x, reorganizing a shape, and the field reference. |

**`agent_work_rule/`**, how work enters the repository.

| Page | Settles |
| --- | --- |
| [agent_work_rule/commit.md](agent_work_rule/commit.md) | One answerable author, one line `Section: text`, the sections, the checks before a commit, where a change lands. |

[kill_on_sight.md](kill_on_sight.md) is the check to run before any change
is called done. [../doc-author/SKILL.md](../doc-author/SKILL.md) is how every
`.md` in the repository is written.

A mechanism has its page in `design/` once it is built: a site kind or
what a repository does in `repository/`, a storage kind or what a storage
does in `storage/`, a page or a dialog of the window in `ui/`, anything else
in `general/`. Until then its design is
the draft in the work file of the version in flight, `tmp-docs/0.2.0.md`.

## How the standard reaches every agent

Each rule is written once, in this folder.

- `AGENTS.md` at the top of the repository is the index every agent reads:
  what Gluono is, the commands, the tree, and a table pointing at the page
  that settles each question. It states no rule it does not point to.
- `CLAUDE.md` is one line, `@AGENTS.md`, so Claude Code reads the same index
  and no second copy drifts.

A rule changes here, and `AGENTS.md` only points at it.
